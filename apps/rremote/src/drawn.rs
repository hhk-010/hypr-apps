//! What a note writes as code and Obsidian draws: Mermaid diagrams as SVG,
//! LaTeX as MathML, and the colours of a program's text. All of it is done here,
//! so the page needs no library of its own. What cannot be read is `None`, and
//! the note then shows it as it is written.

use std::panic;
use std::sync::LazyLock;

use mermaid_rs_renderer::{RenderOptions, Theme};
use pulldown_latex::config::{DisplayMode, RenderConfig};
use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};

use crate::markdown::{Element, Node};

/// Bat's languages: syntect's own lack PowerShell, Dart and TOML.
static LANGUAGES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// What a part of a program is, by how its scope starts; the first that fits.
/// `style.css` has a colour for each.
const PARTS: [(&str, &str); 11] = [
    ("comment", "comment"),
    ("constant.numeric", "value"),
    ("constant.language", "value"),
    ("constant.character", "value"),
    ("string", "string"),
    ("punctuation.definition.string", "string"),
    ("keyword", "keyword"),
    ("storage", "keyword"),
    ("entity.name", "name"),
    ("support", "name"),
    ("variable.function", "name"),
];

/// A Mermaid diagram as SVG, in the page's colours (crates/viewer's palette).
pub fn diagram(text: &str) -> Option<String> {
    let mut theme = Theme::dark();
    let own = |colour: &str| colour.to_owned();
    theme.font_family = own("system-ui, sans-serif");
    theme.background = own("transparent");
    theme.primary_color = own("#292e42");
    theme.primary_border_color = own("#7aa2f7");
    theme.primary_text_color = own("#c0caf5");
    theme.text_color = own("#c0caf5");
    theme.line_color = own("#8890b5");
    theme.edge_label_background = own("#1a1b26");
    theme.cluster_background = own("#16161e");
    theme.cluster_border = own("#292e42");
    theme.sequence_actor_fill = own("#292e42");
    theme.sequence_actor_border = own("#7aa2f7");
    theme.sequence_actor_line = own("#8890b5");
    let options = RenderOptions { theme, ..RenderOptions::default() };
    // A diagram it was not written for must cost its picture, not the thread that answers.
    let drawn = panic::catch_unwind(|| mermaid_rs_renderer::render_with_options(text, options).ok());
    drawn.ok().flatten().filter(|svg| svg.starts_with("<svg"))
}

/// A bar chart of one series (`xychart-beta`), as each bar's name and value.
/// The page draws these itself: the values of the vault's money charts are
/// below one, and the picture's axis would round them all to 0 and 1.
pub fn bars(text: &str) -> Option<Vec<(String, f64)>> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    if !lines.next()?.starts_with("xychart") {
        return None;
    }
    let inside = |line: &str| Some(line.split_once('[')?.1.rsplit_once(']')?.0.to_owned());
    let (mut names, mut values) = (None, None);
    for line in lines {
        match line.split_whitespace().next()? {
            "x-axis" => names = Some(inside(line)?),
            "bar" if values.is_none() => values = Some(inside(line)?),
            "y-axis" | "title" => {}
            _ => return None,
        }
    }
    let names: Vec<String> = names?.split(',').map(|name| name.trim().trim_matches('"').to_owned()).collect();
    let values: Vec<f64> = values?.split(',').map(|value| value.trim().parse().ok()).collect::<Option<_>>()?;
    (names.len() == values.len()).then(|| names.into_iter().zip(values).collect())
}

/// What a chart's values are in: the words on its `y-axis`.
pub fn unit(text: &str) -> Option<&str> {
    text.lines().find_map(|line| line.trim().strip_prefix("y-axis")?.split('"').nth(1))
}

/// LaTeX as MathML, which browsers draw themselves.
pub fn maths(text: &str, block: bool) -> Option<String> {
    let storage = pulldown_latex::Storage::new();
    let events: Vec<_> = pulldown_latex::Parser::new(text, &storage).collect();
    if events.is_empty() || events.iter().any(Result::is_err) {
        return None;
    }
    let display_mode = if block { DisplayMode::Block } else { DisplayMode::Inline };
    let mut drawn = String::new();
    let config = RenderConfig { display_mode, xml: true, ..RenderConfig::default() };
    pulldown_latex::push_mathml(&mut drawn, events.into_iter(), config).ok()?;
    Some(drawn)
}

/// A program's text in parts, each with what it is; plain text stays as it is.
pub fn colours(language: &str, text: &str) -> Option<Vec<Node>> {
    let language = language.to_lowercase();
    if matches!(language.as_str(), "" | "text" | "txt" | "plain") {
        return None;
    }
    let syntax = LANGUAGES.find_syntax_by_token(&language)?;
    let mut state = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut parts: Vec<(Option<&'static str>, String)> = Vec::new();
    let mut add = |part: Option<&'static str>, text: &str| match parts.last_mut() {
        _ if text.is_empty() => {}
        Some((last, before)) if *last == part => before.push_str(text),
        _ => parts.push((part, text.to_owned())),
    };
    for line in text.split_inclusive('\n') {
        let mut from = 0;
        for (at, change) in state.parse_line(line, &LANGUAGES).ok()? {
            add(part_of(&scopes), &line[from..at]);
            scopes.apply(&change).ok()?;
            from = at;
        }
        add(part_of(&scopes), &line[from..]);
    }
    let node = |(part, text): (Option<&str>, String)| match part {
        Some(part) => Element::of("c", text).kind(part).into(),
        None => Node::Text(text),
    };
    Some(parts.into_iter().map(node).collect())
}

/// The innermost scope that says something, except that a comment or a string
/// is one throughout.
fn part_of(scopes: &ScopeStack) -> Option<&'static str> {
    let named = |scope: &syntect::parsing::Scope| {
        let scope = scope.build_string();
        PARTS.iter().find(|(start, _)| scope.starts_with(start)).map(|(_, part)| *part)
    };
    let parts: Vec<&str> = scopes.as_slice().iter().filter_map(named).collect();
    parts.iter().find(|part| **part == "comment").or(parts.last()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_read_is_left_as_it_is() {
        assert_eq!(maths(r"\nonsense{", true), None);
        assert_eq!(colours("no such language", "a"), None);
        assert_eq!(colours("text", "a"), None);
    }

    #[test]
    fn the_notes_languages_are_known() {
        for language in [
            "powershell",
            "dart",
            "lua",
            "python",
            "bash",
            "r",
            "c",
            "fish",
            "yaml",
            "xml",
            "sh",
            "json",
            "js",
            "rust",
            "toml",
        ] {
            assert!(colours(language, "a = 1\n").is_some(), "{language}");
        }
    }

    #[test]
    fn a_chart_of_one_series_gives_its_bars() {
        let chart =
            "xychart-beta\n    x-axis [\"Jan\", \"Feb\"]\n    y-axis \"Million IQD\" 0 --> 0.5\n    bar [0.468, 0]\n";
        assert_eq!(bars(chart), Some(vec![("Jan".to_owned(), 0.468), ("Feb".to_owned(), 0.0)]));
        assert_eq!(unit(chart), Some("Million IQD"));
        assert_eq!(bars(&chart.replace("0.468, 0", "0.468")), None, "a bar with no name");
        assert_eq!(bars(&format!("{chart}    line [1, 2]\n")), None, "one that is more than bars");
        assert_eq!(bars("flowchart LR\n"), None);
    }

    #[test]
    fn colours_lose_nothing_of_the_text() {
        let text = "def f(x):\n    return \"é\" # سلام\n";
        let parts = serde_json::to_value(colours("python", text).unwrap()).unwrap();
        let whole: String = (parts.as_array().unwrap().iter())
            .map(|part| part.as_str().or(part["children"][0].as_str()).unwrap())
            .collect();
        assert_eq!(whole, text);
    }
}

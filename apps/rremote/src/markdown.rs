//! A note as pieces the page can build: a tree of plain tags and texts, which
//! `app.js` makes elements of. Nothing in a note reaches the page as HTML, so
//! whatever a note quotes from the web is only ever read, never run. Pure: who
//! asks says where a `[[link]]` leads and what an embed holds. Diagrams, maths
//! and the colours of code are worked out in `drawn`.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd, TextMergeStream};
use serde::Serialize;

use crate::drawn;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Node {
    Text(String),
    Element(Element),
}

/// One piece. `tag` is one of the names `app.js` knows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Element {
    tag: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<Node>,
    /// An address on the web.
    #[serde(skip_serializing_if = "Option::is_none")]
    href: Option<String>,
    /// The note a link leads to.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    /// A callout's kind, a cell's side, a ticked box, a list's first number.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

impl Element {
    pub fn new(tag: &'static str) -> Self {
        Self { tag, ..Self::default() }
    }

    pub fn of(tag: &'static str, text: impl Into<String>) -> Self {
        Self { children: vec![Node::Text(text.into())], ..Self::new(tag) }
    }

    /// One that holds these pieces.
    pub fn with(tag: &'static str, children: Vec<Node>) -> Self {
        Self { children, ..Self::new(tag) }
    }

    pub fn kind(self, kind: impl Into<String>) -> Self {
        Self { kind: Some(kind.into()), ..self }
    }

    /// One that leads to the note or Base at `path`.
    pub fn to(self, path: impl Into<String>) -> Self {
        Self { note: Some(path.into()), ..self }
    }
}

impl From<Element> for Node {
    fn from(element: Element) -> Self {
        Node::Element(element)
    }
}

/// What a note needs to know of the others.
pub trait Notes {
    /// The path of the note or Base a link names.
    fn find(&self, target: &str) -> Option<String>;

    /// What `![[target]]` shows in its place; `None` leaves a link there.
    fn embed(&self, _target: &str) -> Option<Vec<Node>> {
        None
    }

    /// What a Base written in the note itself shows.
    fn base(&self, _text: &str) -> Option<Vec<Node>> {
        None
    }
}

impl<F: Fn(&str) -> Option<String>> Notes for F {
    fn find(&self, target: &str) -> Option<String> {
        self(target)
    }
}

pub type Find<'a> = &'a dyn Notes;

/// A note's text, without its frontmatter.
pub fn read(text: &str, find: Find) -> Vec<Node> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS;
    let mut reader =
        Reader { find, open: vec![Element::new("note")], embeds: Vec::new(), sides: Vec::new(), cell: 0, head: false };
    for event in TextMergeStream::new(Parser::new_ext(text, options)) {
        reader.take(event);
    }
    while reader.open.len() > 1 {
        reader.close();
    }
    reader.open.pop().map(|note| note.children).unwrap_or_default()
}

/// One line, such as a property or an entry in a list: only what stands within a paragraph.
pub fn read_line(text: &str, find: Find) -> Vec<Node> {
    let mut nodes = read(text, find);
    match nodes.as_mut_slice() {
        [Node::Element(Element { tag: "p", children, .. })] => std::mem::take(children),
        // Read as a list, a heading or the like: the line as it stands.
        _ => vec![Node::Text(text.to_owned())],
    }
}

struct Reader<'a> {
    find: Find<'a>,
    /// The pieces not closed yet, the note itself first.
    open: Vec<Element>,
    /// What the embeds not closed yet name.
    embeds: Vec<String>,
    /// The sides the open table's columns keep to, and the cell being read.
    sides: Vec<Alignment>,
    cell: usize,
    head: bool,
}

impl Reader<'_> {
    fn take(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(end) => self.end(end),
            Event::Text(text) => match self.top().tag {
                "pre" | "html" | "embed" => self.put(Node::Text(text.into_string())),
                _ => self.highlighted(&text),
            },
            Event::Code(code) => self.put(Node::Element(Element::of("code", code.into_string()))),
            Event::InlineMath(math) => self.put(maths(&math, false)),
            Event::DisplayMath(math) => self.put(maths(&math, true)),
            Event::Html(html) => self.put(Node::Text(html.into_string())),
            Event::InlineHtml(html) => {
                let name = html.trim_matches(['<', '>', '/', ' ']);
                if name.eq_ignore_ascii_case("br") {
                    self.put(Node::Element(Element::new("br")));
                } else if !html.starts_with("<!--") {
                    self.put(Node::Text(html.into_string()));
                }
            }
            Event::SoftBreak | Event::HardBreak => self.put(Node::Element(Element::new("br"))),
            Event::Rule => self.put(Node::Element(Element::new("hr"))),
            Event::TaskListMarker(done) => {
                self.put(Node::Element(Element::new("check").kind(if done { "done" } else { "open" })));
            }
            Event::FootnoteReference(name) => self.put(Node::Text(format!("[^{name}]"))),
        }
    }

    fn start(&mut self, tag: Tag) {
        let element = match tag {
            Tag::Paragraph => Element::new("p"),
            // The note's name is the page's own heading, so its headings start one lower.
            Tag::Heading { level, .. } => {
                Element::new(["h2", "h3", "h4", "h5", "h6", "h6"][(level as usize).clamp(1, 6) - 1])
            }
            Tag::BlockQuote(_) => Element::new("blockquote"),
            Tag::CodeBlock(kind) => match kind {
                CodeBlockKind::Fenced(language) if !language.is_empty() => {
                    Element::new("pre").kind(language.into_string())
                }
                _ => Element::new("pre"),
            },
            Tag::HtmlBlock => Element::new("html"),
            Tag::List(Some(first)) => Element::new("ol").kind(first.to_string()),
            Tag::List(None) => Element::new("ul"),
            Tag::Item => Element::new("li"),
            Tag::Table(sides) => {
                self.sides = sides;
                Element::new("table")
            }
            Tag::TableHead | Tag::TableRow => {
                self.cell = 0;
                self.head = matches!(tag, Tag::TableHead);
                Element::new("tr")
            }
            Tag::TableCell => {
                let side = match self.sides.get(self.cell) {
                    Some(Alignment::Right) => Some("right"),
                    Some(Alignment::Center) => Some("center"),
                    _ => None,
                };
                self.cell += 1;
                let cell = Element::new(if self.head { "th" } else { "td" });
                match side {
                    Some(side) => cell.kind(side),
                    None => cell,
                }
            }
            Tag::Emphasis => Element::new("em"),
            Tag::Strong => Element::new("strong"),
            Tag::Strikethrough => Element::new("s"),
            Tag::Link { link_type: LinkType::WikiLink { .. }, dest_url, .. } => self.link(&dest_url),
            Tag::Link { dest_url, .. } => web(&dest_url, self.find),
            Tag::Image { link_type: LinkType::WikiLink { .. }, dest_url, .. } => {
                self.embeds.push(dest_url.to_string());
                Element { note: self.find.find(&dest_url), ..Element::new("embed") }
            }
            // The page takes pictures from this PC only.
            Tag::Image { dest_url, .. } => web(&dest_url, self.find),
            _ => Element::new("p"),
        };
        self.open.push(element);
    }

    fn end(&mut self, end: TagEnd) {
        match end {
            TagEnd::HtmlBlock => {
                let html = self.open.pop().map(|html| text_of(&html.children)).unwrap_or_default();
                let html = html.trim();
                if html.starts_with("<svg") && html.ends_with("</svg>") {
                    self.put(Node::Element(Element::of("svg", html)));
                } else if !html.starts_with("<!--") {
                    self.put(Node::Element(Element::of("p", html)));
                }
            }
            TagEnd::CodeBlock => {
                if let Some(code) = self.open.pop() {
                    self.code(code);
                }
            }
            TagEnd::Image if self.top().tag == "embed" => {
                let target = self.embeds.pop().unwrap_or_default();
                match self.find.embed(&target) {
                    Some(shown) => {
                        let from = self.open.pop().and_then(|link| link.note);
                        self.put(Node::Element(Element { note: from, ..Element::with("embedded", shown) }));
                    }
                    None => self.close(),
                }
            }
            // One that holds only an embed is no paragraph: what is embedded has its own.
            TagEnd::Paragraph
                if matches!(self.top().children.as_slice(), [Node::Element(Element { tag: "embedded", .. })]) =>
            {
                let paragraph = self.open.pop().map(|paragraph| paragraph.children).unwrap_or_default();
                self.top().children.extend(paragraph);
            }
            TagEnd::BlockQuote(_) => {
                if let Some(quote) = self.open.pop() {
                    self.put(Node::Element(callout(quote)));
                }
            }
            _ => self.close(),
        }
    }

    fn link(&self, target: &str) -> Element {
        // A heading of this same note.
        if let Some(heading) = target.strip_prefix('#') {
            return Element::new("here").kind(heading.rsplit('#').next().unwrap_or(heading).trim());
        }
        match self.find.find(target) {
            // A Base opens at the view that is named.
            Some(note) if note.ends_with(".base") => {
                let link = Element::new("a").to(note);
                match target.split_once('#') {
                    Some((_, view)) => link.kind(view),
                    None => link,
                }
            }
            Some(note) => Element::new("a").to(note),
            None => Element::new("missing"),
        }
    }

    /// A block of code: drawn when it is a diagram or a Base, else with its colours.
    fn code(&mut self, code: Element) {
        let text = text_of(&code.children);
        let language = code.kind.as_deref().and_then(|kind| kind.split([' ', ',', '{']).next()).unwrap_or_default();
        let shown = match language {
            "mermaid" => match drawn::bars(&text) {
                Some(bars) => Some(chart(bars, drawn::unit(&text))),
                None => drawn::diagram(&text).map(|svg| Element::of("diagram", svg)),
            },
            "base" => self.find.base(&text).map(|shown| Element::with("embedded", shown)),
            _ => drawn::colours(language, &text).map(|children| Element { children, ..code.clone() }),
        };
        self.put(Node::Element(shown.unwrap_or(code)));
    }

    fn top(&mut self) -> &mut Element {
        self.open.last_mut().expect("the note itself is never closed")
    }

    fn put(&mut self, node: Node) {
        self.top().children.push(node);
    }

    fn close(&mut self) {
        if self.open.len() > 1
            && let Some(element) = self.open.pop()
        {
            self.put(Node::Element(element));
        }
    }

    /// Obsidian's `==highlight==`, which starts and ends on a letter: `a == b` is none.
    fn highlighted(&mut self, text: &str) {
        let mut rest = text;
        while let Some((before, marked, after)) = highlight(rest) {
            if !before.is_empty() {
                self.put(Node::Text(before.to_owned()));
            }
            self.put(Node::Element(Element::of("mark", marked)));
            rest = after;
        }
        if !rest.is_empty() {
            self.put(Node::Text(rest.to_owned()));
        }
    }
}

/// A bar chart: each bar its name and its value.
fn chart(bars: Vec<(String, f64)>, unit: Option<&str>) -> Element {
    let bar = |(name, value): (String, f64)| Element::of("bar", name).kind(value.to_string()).into();
    let chart = Element::with("bars", bars.into_iter().map(bar).collect());
    match unit {
        Some(unit) => chart.kind(unit),
        None => chart,
    }
}

/// As MathML, or as it is written when it cannot be read.
fn maths(math: &str, block: bool) -> Node {
    let math = math.trim();
    Node::Element(match (drawn::maths(math, block), block) {
        (Some(drawn), _) => Element::of("maths", drawn),
        (None, true) => Element::of("pre", math),
        (None, false) => Element::of("code", math),
    })
}

fn highlight(text: &str) -> Option<(&str, &str, &str)> {
    let start = text.find("==")?;
    let inside = &text[start + 2..];
    let end = inside.find("==")?;
    let marked = &inside[..end];
    (!marked.is_empty() && marked.trim() == marked && !marked.starts_with('='))
        .then(|| (&text[..start], marked, &inside[end + 2..]))
}

/// A link to the web, or to a note by its file as Markdown writes it. Any
/// other kind, `javascript:` among them, is only its words.
fn web(target: &str, find: Find) -> Element {
    let lower = target.to_ascii_lowercase();
    if ["https://", "http://", "mailto:"].iter().any(|scheme| lower.starts_with(scheme)) {
        return Element { href: Some(target.to_owned()), ..Element::new("a") };
    }
    let file = percent_encoding::percent_decode_str(target).decode_utf8_lossy();
    match find.find(&file).filter(|_| !lower.contains(':')) {
        Some(note) => Element { note: Some(note), ..Element::new("a") },
        None => Element::new("span"),
    }
}

/// A quote that starts with `[!kind] Title` is a callout.
fn callout(mut quote: Element) -> Element {
    let Some(Node::Element(first)) = quote.children.first_mut() else { return quote };
    let Some(Node::Text(text)) = first.children.first() else { return quote };
    let Some((kind, title)) = text.strip_prefix("[!").and_then(|rest| rest.split_once(']')) else { return quote };
    let kind = kind.to_lowercase();
    if kind.is_empty() || !kind.chars().all(|letter| letter.is_alphanumeric() || letter == '-') {
        return quote;
    }
    // `-` and `+` say whether Obsidian folds it.
    let title = title.trim_start_matches(['-', '+']).trim_start().to_owned();
    let line = first.children.iter().position(|node| matches!(node, Node::Element(Element { tag: "br", .. })));
    let mut heading: Vec<Node> = first.children.drain(..line.unwrap_or(first.children.len())).collect();
    heading.remove(0);
    if !title.is_empty() {
        let last = heading.is_empty();
        heading.insert(0, Node::Text(if last { title.trim_end().to_owned() } else { title }));
    }
    if heading.is_empty() {
        let mut letters = kind.chars();
        let name = letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str());
        heading.push(Node::Text(name.unwrap_or_default()));
    }
    if line.is_some() {
        first.children.remove(0);
    }
    if first.children.is_empty() {
        quote.children.remove(0);
    }
    quote.children.insert(0, Node::Element(Element { children: heading, ..Element::new("title") }));
    Element { tag: "callout", ..quote }.kind(kind)
}

fn text_of(nodes: &[Node]) -> String {
    nodes
        .iter()
        .map(|node| match node {
            Node::Text(text) => text.clone(),
            Node::Element(element) => text_of(&element.children),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn find(name: &str) -> Option<String> {
        let name = name.split('#').next().unwrap_or_default().trim_end_matches(".md");
        ["Dune", "Linux - Mounting"].contains(&name).then(|| format!("02 Notes/{name}.md"))
    }

    fn seen(text: &str) -> Value {
        serde_json::to_value(read(text, &find)).unwrap()
    }

    /// The pieces of a note that is one paragraph.
    fn line(text: &str) -> Value {
        serde_json::to_value(read_line(text, &find)).unwrap()
    }

    #[test]
    fn headings_lists_and_code_are_their_own_pieces() {
        assert_eq!(
            seen("# One\n\n- [x] a\n- [ ] b\n\n```text\nls <x>\n```\n\n3. c\n"),
            json!([
                {"tag": "h2", "children": ["One"]},
                {"tag": "ul", "children": [
                    {"tag": "li", "children": [{"tag": "check", "kind": "done"}, "a"]},
                    {"tag": "li", "children": [{"tag": "check", "kind": "open"}, "b"]},
                ]},
                {"tag": "pre", "kind": "text", "children": ["ls <x>\n"]},
                {"tag": "ol", "kind": "3", "children": [{"tag": "li", "children": ["c"]}]},
            ])
        );
    }

    #[test]
    fn a_table_keeps_its_head_and_its_columns_sides() {
        assert_eq!(
            seen("| a | b |\n| - | -: |\n| 1 | 2 |\n"),
            json!([{"tag": "table", "children": [
                {"tag": "tr", "children": [
                    {"tag": "th", "children": ["a"]}, {"tag": "th", "kind": "right", "children": ["b"]}]},
                {"tag": "tr", "children": [
                    {"tag": "td", "children": ["1"]}, {"tag": "td", "kind": "right", "children": ["2"]}]},
            ]}])
        );
    }

    #[test]
    fn a_link_to_a_note_leads_there_and_a_missing_one_says_so() {
        let dune = "02 Notes/Dune.md";
        assert_eq!(line("[[Dune]]"), json!([{"tag": "a", "note": dune, "children": ["Dune"]}]));
        assert_eq!(line("[[Dune#Plot|the book]]"), json!([{"tag": "a", "note": dune, "children": ["the book"]}]));
        assert_eq!(line("[[Nowhere]]"), json!([{"tag": "missing", "children": ["Nowhere"]}]));
        assert_eq!(line("[a](Dune.md)"), json!([{"tag": "a", "note": dune, "children": ["a"]}]));
        assert_eq!(
            line("[m](Linux%20-%20Mounting.md)"),
            json!([{"tag": "a", "note": "02 Notes/Linux - Mounting.md", "children": ["m"]}])
        );
    }

    #[test]
    fn an_embed_is_named_with_the_note_it_shows() {
        assert_eq!(
            line("![[Dune]] ![[All.base]]"),
            json!([
                {"tag": "embed", "note": "02 Notes/Dune.md", "children": ["Dune"]}, " ",
                {"tag": "embed", "children": ["All.base"]},
            ])
        );
    }

    struct One;

    impl Notes for One {
        fn find(&self, target: &str) -> Option<String> {
            find(target)
        }

        fn embed(&self, target: &str) -> Option<Vec<Node>> {
            (target == "Dune#Plot").then(|| vec![Element::of("p", "Sand.").into()])
        }

        fn base(&self, text: &str) -> Option<Vec<Node>> {
            text.contains("views").then(|| vec![Element::of("p", "Rows.").into()])
        }
    }

    #[test]
    fn an_embed_and_a_base_are_shown_in_their_place() {
        let seen = |text: &str| serde_json::to_value(read(text, &One)).unwrap();
        assert_eq!(
            seen("![[Dune#Plot]]\n\n![[Gone]]\n"),
            json!([
                {"tag": "embedded", "note": "02 Notes/Dune.md", "children": [{"tag": "p", "children": ["Sand."]}]},
                {"tag": "p", "children": [{"tag": "embed", "children": ["Gone"]}]},
            ])
        );
        assert_eq!(seen("```base\nviews:\n```\n")[0]["children"][0]["children"], json!(["Rows."]));
        assert_eq!(seen("```base\nx\n```\n"), json!([{"tag": "pre", "kind": "base", "children": ["x\n"]}]));
    }

    #[test]
    fn a_diagram_is_drawn_and_code_has_its_colours() {
        let drawn = seen("```mermaid\nflowchart LR\n  A --> B\n```\n");
        assert_eq!(drawn[0]["tag"], "diagram");
        assert!(drawn[0]["children"][0].as_str().unwrap().starts_with("<svg"));
        let code = seen("```python\nx = 'a' # b\n```\n");
        assert_eq!(code[0]["kind"], "python");
        let comment = json!({"tag": "c", "kind": "comment", "children": ["# b\n"]});
        assert!(code[0]["children"].as_array().unwrap().contains(&comment), "{code}");
    }

    #[test]
    fn a_link_to_a_heading_of_the_same_note_stays_in_it() {
        assert_eq!(line("[[#Plot|the plot]]"), json!([{"tag": "here", "kind": "Plot", "children": ["the plot"]}]));
    }

    #[test]
    fn html_in_a_note_stays_text() {
        assert_eq!(line("a<br>b <b>c</b>"), json!(["a", {"tag": "br"}, "b ", "<b>", "c", "</b>"]));
        assert_eq!(
            seen("<script>alert(1)</script>\n"),
            json!([{"tag": "p", "children": ["<script>alert(1)</script>"]}])
        );
        assert_eq!(line("[x](javascript:alert(1))"), json!([{"tag": "span", "children": ["x"]}]));
        assert_eq!(seen("<!-- hidden -->\n"), json!([]));
    }

    #[test]
    fn a_link_to_the_web_keeps_its_address_and_so_does_a_picture_from_there() {
        let link = json!([{"tag": "a", "href": "https://example.com/a", "children": ["x"]}]);
        assert_eq!(line("[x](https://example.com/a)"), link);
        assert_eq!(line("![x](https://example.com/a)"), link);
    }

    #[test]
    fn a_drawing_is_one_piece() {
        let svg = "<svg viewBox=\"0 0 1 1\">\n  <text>&lt;a</text>\n</svg>";
        assert_eq!(seen(&format!("a\n\n{svg}\n\nb\n"))[1], json!({"tag": "svg", "children": [svg]}));
    }

    #[test]
    fn a_callout_has_its_kind_and_a_title() {
        assert_eq!(
            seen("> [!NOTE]  \n> Only *now*.\n"),
            json!([{"tag": "callout", "kind": "note", "children": [
                {"tag": "title", "children": ["Note"]},
                {"tag": "p", "children": ["Only ", {"tag": "em", "children": ["now"]}, "."]},
            ]}])
        );
        assert_eq!(
            seen("> [!tip]- Read `this`\n"),
            json!([{"tag": "callout", "kind": "tip", "children": [
                {"tag": "title", "children": ["Read ", {"tag": "code", "children": ["this"]}]},
            ]}])
        );
        assert_eq!(seen("> [x] said\n")[0]["tag"], "blockquote");
    }

    #[test]
    fn a_highlight_is_marked_and_a_comparison_is_not() {
        assert_eq!(line("a ==b c== d"), json!(["a ", {"tag": "mark", "children": ["b c"]}, " d"]));
        assert_eq!(line("a == b, c == d"), json!(["a == b, c == d"]));
        assert_eq!(line("===="), json!(["===="]));
    }

    #[test]
    fn maths_is_drawn_and_prices_are_not_maths() {
        let drawn = line("$a_1$");
        assert_eq!(drawn[0]["tag"], "maths");
        assert!(drawn[0]["children"][0].as_str().unwrap().contains("<msub>"), "{drawn}");
        assert_eq!(line("$a # b$"), json!([{"tag": "code", "children": ["a # b"]}]), "one that cannot be read");
        assert_eq!(line("$5 and $10"), json!(["$5 and $10"]));
    }

    #[test]
    fn a_line_that_is_no_paragraph_stays_as_it_stands() {
        assert_eq!(line("- a"), json!(["- a"]));
        assert_eq!(line(""), json!([""]));
    }
}

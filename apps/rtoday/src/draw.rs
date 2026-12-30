//! The screen: a line with the date and Claude Code's limits, the sections in
//! one column or two, and a line for the search, a message or the keys. The
//! text and the names are in the terminal's own colours and no background is
//! painted, so it looks like the rest of the terminal. A state's colour is
//! fixed, as in rProjects and rServers: a theme's green may well be orange.

use agents::usage::{Level, Meter};
use chrono::NaiveDateTime;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use viewer::palette::Fixed;

use crate::app::{App, HELP, Note};
use crate::day::{Item, Tone};

/// From this many cells across there are two columns: tasks and sessions on
/// the left, the rest on the right.
const TWO_COLUMNS: u16 = 110;
const SECOND_STARTS: usize = 2;
const GAP: u16 = 4;
const BAR: usize = 12;
/// A note shorter than this says nothing.
const LEAST_NOTE: usize = 6;

const GOOD: Fixed = Fixed(0x9e_ce_6a);
const BUSY: Fixed = Fixed(0x7d_cf_ff);
const NOTICE: Fixed = Fixed(0x7a_a2_f7);
const WARNING: Fixed = Fixed(0xe0_af_68);
const BAD: Fixed = Fixed(0xf7_76_8e);

impl Tone {
    fn style(self) -> Style {
        match self {
            Tone::Plain => Style::new(),
            Tone::Faint => faint(),
            Tone::Good => fixed(GOOD),
            Tone::Busy => fixed(BUSY),
            Tone::Notice => fixed(NOTICE),
            Tone::Warning => fixed(WARNING),
            Tone::Bad => fixed(BAD),
        }
    }
}

fn fixed(colour: Fixed) -> Style {
    Style::new().fg(Color::from_u32(colour.get()))
}

fn faint() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

fn accent() -> Style {
    Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD)
}

pub fn draw(frame: &mut Frame, app: &mut App, now: NaiveDateTime, meters: &[Meter]) {
    // The fixed colours are darker on a light theme.
    viewer::palette::refresh();
    let area = frame.area().inner(Margin::new(2, 1));
    let [top, _, body, _, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    header(frame, top, now, meters);
    if app.help {
        app.second = None;
        frame.render_widget(Paragraph::new(help()), body);
    } else if body.width >= TWO_COLUMNS {
        app.second = Some(SECOND_STARTS);
        let [left, _, right] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(GAP), Constraint::Fill(1)]).areas(body);
        column(frame, left, app, 0..SECOND_STARTS, 0);
        column(frame, right, app, SECOND_STARTS..app.sections.len(), 1);
    } else {
        app.second = None;
        column(frame, body, app, 0..app.sections.len(), 0);
    }
    app.half_page = usize::from(body.height) / 2;
    frame.render_widget(footer(app, usize::from(bottom.width)), bottom);
}

fn header(frame: &mut Frame, area: Rect, now: NaiveDateTime, meters: &[Meter]) {
    let mut limits = Vec::new();
    for meter in meters {
        let tone = match meter.level {
            Level::Calm => Tone::Plain,
            Level::High => Tone::Warning,
            Level::Full => Tone::Bad,
        };
        limits.push(Span::styled(format!("   {} ", meter.name), faint()));
        limits.push(Span::styled(format!("{}%", meter.percent), tone.style()));
        limits.push(Span::styled(format!(" until {}", meter.resets), faint()));
    }
    let date = Line::from(vec![
        Span::styled(now.format("%A %-d %B").to_string(), accent()),
        Span::styled(now.format("  %-I:%M %p").to_string(), Style::new()),
    ]);
    // The limits give way when both do not fit.
    let limits = Line::from(limits);
    if date.width() + limits.width() <= usize::from(area.width) {
        frame.render_widget(Paragraph::new(limits).right_aligned(), area);
    }
    frame.render_widget(date, area);
}

/// Draws these sections, scrolled so that the cursor is in view.
fn column(frame: &mut Frame, area: Rect, app: &mut App, sections: std::ops::Range<usize>, which: usize) {
    let width = usize::from(area.width);
    let mut place: usize = app.sections[..sections.start].iter().map(|section| section.items.len()).sum();
    let mut lines = Vec::new();
    // The cursor's line, and the first to show with it: its section's name,
    // when it is on the first item.
    let mut cursor = None;
    for (index, section) in app.sections.iter().enumerate().skip(sections.start).take(sections.len()) {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        let name = lines.len();
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", index + 1), faint()),
            Span::styled(section.kind.name(), accent()),
            Span::styled(format!("  {}", section.summary), faint()),
        ]));
        if let Some(problem) = &section.problem {
            lines.push(Line::styled(cut(&format!("  {problem}"), width), Tone::Bad.style()));
        }
        if section.items.is_empty() {
            lines.push(Line::styled(cut(&format!("  {}", section.empty), width), faint()));
        }
        for (at, item) in section.items.iter().enumerate() {
            let selected = place == app.cursor();
            if selected {
                cursor = Some((if at == 0 { name } else { lines.len() }, lines.len()));
            }
            lines.push(row(item, width, selected, app.matches(item)));
            place += 1;
        }
    }
    let height = usize::from(area.height);
    let scrolled = &mut app.scrolled[which];
    if let Some((first, last)) = cursor {
        *scrolled = (*scrolled).min(first).max((last + 1).saturating_sub(height));
    }
    *scrolled = (*scrolled).min(lines.len().saturating_sub(height));
    let shown: Vec<Line> = lines.into_iter().skip(*scrolled).take(height).collect();
    frame.render_widget(Paragraph::new(shown), area);
}

/// `▌● title  note ......... detail`. The title gives way to the detail, and
/// the note to both.
fn row(item: &Item, width: usize, selected: bool, matched: bool) -> Line<'static> {
    let bar = item.bar.map(|used| {
        let full = (used * BAR as f64).round() as usize;
        ("━".repeat(full.min(BAR)), "━".repeat(BAR - full.min(BAR)))
    });
    let bar_width = if bar.is_some() { BAR + 2 } else { 0 };
    let detail = cut(&item.detail, width.saturating_sub(8 + bar_width) * 2 / 3);
    let right = bar_width + detail.width();
    let left = width.saturating_sub(4 + right + 2);
    let title = cut(&item.title, left);
    let room = left.saturating_sub(title.width() + 2);
    let note = if room >= LEAST_NOTE.min(item.note.width()) { cut(&item.note, room) } else { String::new() };
    let mut title_style = Style::new();
    if selected {
        title_style = title_style.add_modifier(Modifier::BOLD);
    }
    if matched {
        title_style = title_style.add_modifier(Modifier::UNDERLINED);
    }
    let used = title.width() + if note.is_empty() { 0 } else { 2 + note.width() };
    let mut spans = vec![
        Span::styled(if selected { "▌ " } else { "  " }, accent()),
        Span::styled("● ", item.mark.style()),
        Span::styled(title, title_style),
    ];
    if !note.is_empty() {
        spans.push(Span::styled(format!("  {note}"), faint()));
    }
    spans.push(Span::raw(" ".repeat((left + 2).saturating_sub(used))));
    if let Some((full, rest)) = bar {
        spans.push(Span::styled(full, item.mark.style()));
        spans.push(Span::styled(format!("{rest}  "), faint()));
    }
    spans.push(Span::styled(detail, item.tone.style()));
    Line::from(spans)
}

/// The text in at most `width` cells, with `…` where it was cut.
fn cut(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut left = width.saturating_sub(1);
    let mut out = String::new();
    for character in text.chars() {
        let cells = character.width().unwrap_or(0);
        if cells > left {
            break;
        }
        left -= cells;
        out.push(character);
    }
    if width > 0 {
        out.truncate(out.trim_end().len());
        out.push('…');
    }
    out
}

fn help() -> Vec<Line<'static>> {
    let row = |(keys, does): (&'static str, &'static str)| {
        Line::from(vec![Span::styled(format!("  {keys:<15}"), accent()), Span::raw(does)])
    };
    HELP.into_iter().map(row).collect()
}

fn footer(app: &App, width: usize) -> Line<'static> {
    if app.typing {
        return Line::from(vec![
            Span::styled("/", accent()),
            Span::raw(app.query.clone()),
            Span::styled("▏", accent()),
        ]);
    }
    match &app.note {
        Some(Note::Told(said)) => Line::styled(cut(said, width), Tone::Good.style()),
        Some(Note::Wrong(said)) => Line::styled(cut(said, width), Tone::Bad.style()),
        None => Line::styled(cut("Enter open   / search   r refresh   ? keys   q close", width), faint()),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::app::tests::{app, press};
    use crate::day::tests::{AT, noon};

    fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let meters = [Meter { name: "5h", percent: 43, level: Level::Calm, resets: "3:40 PM".into() }];
        terminal.draw(|frame| draw(frame, app, noon(), &meters)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_owned())
            .collect()
    }

    #[test]
    fn one_column_has_every_section_under_the_date_and_the_limits() {
        let screen = screen(&mut app(), 70, 30);
        assert_eq!(screen[1], "  Wednesday 30 December  12:00 PM               5h 43% until 3:40 PM");
        assert_eq!(screen[3], "  1 Tasks  2 due, 1 late");
        assert!(
            screen[4].starts_with("  ▌ ● Pay the rent  Home  ") && screen[4].ends_with("  3 days late"),
            "{}",
            screen[4]
        );
        assert_eq!([screen[1].width(), screen[4].width()], [68, 68], "both end at the margin");
        let text = screen.join("\n");
        for part in ["2 Claude  1 waiting for you", "3 Projects", "Asking the servers…", "━  50 GB free of 1.0 TB"]
        {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn a_wide_screen_has_two_columns_side_by_side() {
        let mut app = app();
        let screen = screen(&mut app, 140, 20);
        assert!(screen[3].contains("1 Tasks") && screen[3].contains("3 Projects"), "{}", screen[3]);
        assert_eq!(app.second, Some(2));
    }

    #[test]
    fn a_short_screen_scrolls_to_the_cursor_and_back_to_the_first_sections_name() {
        let mut app = app();
        press(&mut app, "G");
        let end = screen(&mut app, 70, 12).join("\n");
        assert!(end.contains("▌ ● /") && !end.contains("1 Tasks"), "{end}");
        press(&mut app, "g");
        assert!(screen(&mut app, 70, 12)[3].contains("1 Tasks"));
    }

    #[test]
    fn no_size_is_too_small() {
        for (width, height) in [(1, 1), (3, 3), (12, 6), (20, 40), (109, 5), (114, 5)] {
            let mut app = app();
            press(&mut app, "G");
            screen(&mut app, width, height);
        }
    }

    #[test]
    fn a_long_title_gives_way_to_when_it_is_due() {
        let mut app = app();
        app.day.tasks.as_mut().unwrap().tasks[1].content = "Write the introduction and the methods of the paper".into();
        app.update(noon(), AT);
        assert_eq!(screen(&mut app, 50, 30)[4], "  ▌ ● Write the introduction and t…  3 days late");
    }

    #[test]
    fn text_is_cut_by_cells_not_letters() {
        assert_eq!([cut("abcdef", 4), cut("日本語", 4), cut("abc", 3), cut("abc", 0)], ["abc…", "日…", "abc", ""]);
    }

    #[test]
    fn the_help_and_the_search_are_drawn() {
        let mut app = app();
        press(&mut app, "?");
        assert!(screen(&mut app, 80, 20).join("\n").contains("ask everything again"));
        press(&mut app, "q/ren");
        assert_eq!(screen(&mut app, 80, 20)[18], "  /ren▏");
    }
}

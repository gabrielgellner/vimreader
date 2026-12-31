//! What can be typed next, shown as it's typed: the keys that follow a first key such as
//! `Space` or `g`, in a window at the corner once the first has waited a moment, and the `:`
//! line as a window in the middle with the commands that match under it.

use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::theme;

/// How long a first key waits before what can follow it is shown. Someone who knows the keys
/// has pressed the second by then, and sees nothing.
pub const DELAY: Duration = Duration::from_millis(300);

/// Where a key is pressed, as far as what it means goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Outline,
    Post,
    /// A list of links: a source's, a page's, or the sites linked to.
    List,
    /// The list of what a search found.
    Hits,
}

/// The keys that follow a first key in a place, each with what it does.
pub fn after(first: char, place: Place) -> Vec<(&'static str, &'static str)> {
    use Place::{Hits, List, Outline, Post};
    let all: &[(char, &[Place], &str, &str)] = &[
        (
            ' ',
            &[Outline, Post, List, Hits],
            "b",
            "browse: choose a source by typing",
        ),
        (
            ' ',
            &[Outline, Post, List, Hits],
            "e",
            "elsewhere: the sites your blogs link to",
        ),
        (
            ' ',
            &[Outline, Post, List, Hits],
            "f",
            "find a blog by typing",
        ),
        (' ', &[Post], "Space", "a page down"),
        ('g', &[Outline, Post, List, Hits], "g", "to the top"),
        ('g', &[Post], "l", "the page's links as a list"),
        (
            'g',
            &[Post],
            "y",
            "copy the link under the cursor, or the page's",
        ),
        ('g', &[Post], "x", "open the link or picture in the browser"),
        ('g', &[List], "y", "copy the link's address"),
        ('g', &[List], "x", "open the link in the browser"),
        ('z', &[Outline, Post], "t", "the cursor's line to the top"),
        (
            'z',
            &[Outline, Post],
            "z",
            "the cursor's line to the middle",
        ),
        (
            'z',
            &[Outline, Post],
            "b",
            "the cursor's line to the bottom",
        ),
        ('z', &[Post], "a", "open or shut the box on the line"),
        ('z', &[Outline], "a", "fold or unfold the blog"),
        ('z', &[Outline], "o", "open the fold"),
        ('z', &[Outline], "c", "close the fold"),
        ('z', &[Outline], "O", "show all the blog's posts"),
        ('z', &[Outline], "M", "close every fold"),
        ('z', &[Outline], "R", "open every fold"),
        (']', &[Post], "]", "the next heading"),
        (']', &[Post], "b", "the next post from the blog"),
        ('[', &[Post], "[", "the previous heading"),
        ('[', &[Post], "b", "the previous post from the blog"),
    ];
    all.iter()
        .filter(|(key, places, ..)| *key == first && places.contains(&place))
        .map(|&(_, _, key, what)| (key, what))
        .collect()
}

/// Draws what can follow a first key, in a window at the area's bottom right.
pub fn draw_after(frame: &mut Frame, area: Rect, first: char, place: Place) {
    let rows = after(first, place);
    if rows.is_empty() {
        return;
    }
    let keys = rows.iter().map(|(key, _)| key.width()).max().unwrap_or(0);
    let lines: Vec<Line> = rows
        .iter()
        .map(|(key, what)| {
            Line::from(vec![
                Span::styled(format!(" {key:keys$}  "), Style::new().fg(theme::ACCENT)),
                Span::raw(format!("{what} ")),
            ])
        })
        .collect();
    let width = (lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2).min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let window = Rect {
        x: area.right() - width,
        y: area.bottom() - height,
        width,
        height,
    };
    let name = match first {
        ' ' => "Space".to_string(),
        first => first.to_string(),
    };
    frame.render_widget(Clear, window);
    let style = Style::new().fg(theme::TEXT).bg(theme::MANTLE);
    let block = Block::bordered().title(format!(" {name} ")).style(style);
    frame.render_widget(Paragraph::new(lines).block(block), window);
}

/// The commands: each one's name, what it takes, and what it does.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "add",
        "[address]",
        "subscribe to a site or feed, or to the link under the cursor",
    ),
    (
        "blogs",
        "",
        "find a blog by typing, in a list of personal blogs",
    ),
    (
        "browse",
        "[source|address]",
        "look through a source or a site's feed",
    ),
    ("elsewhere", "", "the sites your blogs link to"),
    ("hn", "", "look through Hacker News"),
    ("import", "<file>", "subscribe to an OPML file's feeds"),
    (
        "keep",
        "",
        "end the trial of the blog under the cursor: it stays",
    ),
    ("queue", "", "the newest from each subject, as one list"),
    ("quit", "", "leave"),
    (
        "refetch",
        "",
        "read the post's page again, or on a subscription every post's",
    ),
    ("refresh", "", "fetch every subscription"),
    ("search", "<words>", "every post with the words"),
    (
        "set",
        "<option>",
        "nu, rnu for line numbers; nonu, nornu for off",
    ),
    (
        "sync",
        "",
        "subscribe to what feeds.toml lists and isn't here yet",
    ),
    ("try", "[address]", "subscribe for three weeks, to see"),
    ("unsubscribe", "", "drop the subscription under the cursor"),
    ("why", "", "what your ratings say of what the cursor is on"),
];

/// What `:set` takes.
const OPTIONS: &[(&str, &str)] = &[
    ("nu", "number the lines"),
    ("nonu", "don't number the lines"),
    ("rnu", "number the lines from the cursor's"),
    ("nornu", "number them from the top"),
];

/// One thing the word being typed could be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// What's put in the line for it.
    pub text: String,
    /// What's shown after it: what a command takes.
    pub takes: String,
    pub what: String,
}

/// The `:` line's list: what the word being typed could be, and which of them is chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// Where in the line the word being typed starts.
    pub start: usize,
    pub matches: Vec<Match>,
    /// The one put in the line with Tab, if one is.
    pub chosen: Option<usize>,
}

impl Menu {
    /// The list for a line as typed. `sources` are the names `:browse` takes, with their
    /// titles.
    pub fn of(line: &str, sources: &[(String, String)]) -> Self {
        let found = |text: &str, takes: &str, what: &str| Match {
            text: text.to_string(),
            takes: takes.to_string(),
            what: what.to_string(),
        };
        let Some((name, rest)) = line.split_once(char::is_whitespace) else {
            let begun = |(name, ..): &&(&str, &str, &str)| name.starts_with(line);
            let commands = COMMANDS.iter().filter(begun);
            let matches = commands.map(|(name, takes, what)| found(name, takes, what));
            return Self {
                start: 0,
                matches: matches.collect(),
                chosen: None,
            };
        };
        // The last word of the rest is the one being typed.
        let word = rest.rsplit(char::is_whitespace).next().unwrap_or("");
        let start = line.len() - word.len();
        let matches = match resolve(name) {
            Some("browse") if start == line.len() - rest.trim_start().len() => sources
                .iter()
                .filter(|(name, _)| name.starts_with(&word.to_lowercase()))
                .map(|(name, title)| found(name, "", title))
                .collect(),
            Some("set") => OPTIONS
                .iter()
                .filter(|(option, _)| option.starts_with(word))
                .map(|(option, what)| found(option, "", what))
                .collect(),
            _ => Vec::new(),
        };
        Self {
            start,
            matches,
            chosen: None,
        }
    }

    /// Chooses the next match, or the one before, going round, and gives the line with it
    /// in place of the word being typed.
    pub fn step(&mut self, line: &str, forward: bool) -> Option<String> {
        let count = self.matches.len();
        if count == 0 {
            return None;
        }
        let next = match (self.chosen, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        };
        self.chosen = Some(next);
        Some(format!(
            "{}{}",
            &line[..self.start.min(line.len())],
            self.matches[next].text
        ))
    }
}

/// The command a name stands for: itself, one of the short names, or the only command that
/// begins with it.
pub fn resolve(name: &str) -> Option<&'static str> {
    let short = match name {
        "q" => Some("quit"),
        "r" => Some("refresh"),
        "s" | "grep" => Some("search"),
        "b" => Some("browse"),
        "se" => Some("set"),
        _ => None,
    };
    let exact = COMMANDS.iter().find(|(command, ..)| *command == name);
    // Enough of a name to be meant, and never enough to unsubscribe by a slip.
    let mut begun = COMMANDS
        .iter()
        .filter(|(command, ..)| command.starts_with(name) && *command != "unsubscribe");
    let only = match (begun.next(), begun.next()) {
        (Some(one), None) if name.len() >= 3 => Some(one),
        _ => None,
    };
    short.or(exact.or(only).map(|(command, ..)| *command))
}

/// How wide the `:` line's window is, where there's the room.
const WIDTH: u16 = 76;
/// The most matches listed under the line.
const ROWS: usize = 10;

/// Draws the `:` line as a window a little above the area's middle, so that it and the longest
/// list under it sit in the middle together.
pub fn draw_command(frame: &mut Frame, area: Rect, line: &str, menu: &Menu) {
    let width = WIDTH
        .min(area.width.saturating_sub(4))
        .max(20)
        .min(area.width);
    let inside = usize::from(width.saturating_sub(2));
    // The list scrolls to keep the chosen match in it.
    let top = menu.chosen.map_or(0, |at| (at + 1).saturating_sub(ROWS));
    let shown = menu.matches.iter().enumerate().skip(top).take(ROWS);
    // The end of a line longer than the window stays in sight, with the cursor.
    let room = inside.saturating_sub(3);
    let count = line.chars().count();
    let typed: String = line.chars().skip(count.saturating_sub(room)).collect();
    let mut lines = vec![Line::from(vec![
        Span::styled(":", Style::new().fg(theme::PEACH)),
        Span::raw(typed),
        Span::styled(" ", Style::new().add_modifier(Modifier::REVERSED)),
    ])];
    let names = menu
        .matches
        .iter()
        .map(|found| found.text.width() + 1 + found.takes.width())
        .max()
        .unwrap_or(0);
    for (at, found) in shown {
        let used = found.text.width() + 1 + found.takes.width();
        let pad = " ".repeat(names.saturating_sub(used) + 2);
        let room = inside.saturating_sub(1 + names + 2);
        let what: String = found.what.chars().take(room).collect();
        let mut row = Line::from(vec![
            Span::styled(format!(" {}", found.text), Style::new().fg(theme::ACCENT)),
            Span::styled(format!(" {}{pad}", found.takes), theme::faint()),
            Span::raw(what),
        ]);
        if menu.chosen == Some(at) {
            let rest = inside.saturating_sub(row.width());
            row.push_span(Span::raw(" ".repeat(rest)));
            row = row.patch_style(theme::cursor());
        }
        lines.push(row);
    }
    let height = (lines.len() as u16 + 2).min(area.height);
    // Placed for the longest list, so the line doesn't move as the list under it shrinks.
    let most = (ROWS as u16 + 3).min(area.height);
    let window = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - most) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, window);
    let style = Style::new().fg(theme::TEXT).bg(theme::MANTLE);
    let title = Span::styled(" Command ", Style::new().add_modifier(Modifier::BOLD));
    let block = Block::bordered().title(title).style(style);
    frame.render_widget(Paragraph::new(lines).block(block), window);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(menu: &Menu) -> Vec<&str> {
        menu.matches
            .iter()
            .map(|found| found.text.as_str())
            .collect()
    }

    #[test]
    fn the_keys_after_a_first_key_depend_on_the_place() {
        let keys = |first, place| -> Vec<&str> {
            after(first, place)
                .into_iter()
                .map(|(key, _)| key)
                .collect()
        };
        assert_eq!(keys(' ', Place::Outline), ["b", "e", "f"]);
        assert_eq!(keys(' ', Place::Post), ["b", "e", "f", "Space"]);
        assert_eq!(keys('g', Place::Hits), ["g"]);
        assert_eq!(keys(']', Place::Post), ["]", "b"]);
        assert!(keys(']', Place::Outline).is_empty());
        assert!(keys('z', Place::Outline).contains(&"M"));
    }

    #[test]
    fn a_line_is_matched_by_its_command_and_then_by_what_it_takes() {
        let sources = [
            ("hn".to_string(), "Hacker News".to_string()),
            ("aeon".to_string(), "Aeon".to_string()),
            ("ai".to_string(), "Lobsters: AI".to_string()),
        ];
        assert_eq!(Menu::of("", &sources).matches.len(), COMMANDS.len());
        assert_eq!(texts(&Menu::of("s", &sources)), ["search", "set", "sync"]);
        assert!(Menu::of("zz", &sources).matches.is_empty());
        let browse = Menu::of("browse a", &sources);
        assert_eq!((browse.start, texts(&browse)), (7, vec!["aeon", "ai"]));
        // A short name is known for its command, and a second word isn't a source.
        assert_eq!(texts(&Menu::of("b h", &sources)), ["hn"]);
        assert!(Menu::of("browse hn a", &sources).matches.is_empty());
        assert_eq!(texts(&Menu::of("set no", &sources)), ["nonu", "nornu"]);
        assert_eq!(texts(&Menu::of("set nu r", &sources)), ["rnu"]);
        assert!(Menu::of("add a", &sources).matches.is_empty());
    }

    #[test]
    fn tab_goes_round_the_matches_putting_each_in_the_line() {
        let mut menu = Menu::of("s", &[]);
        assert_eq!(menu.step("s", true).as_deref(), Some("search"));
        assert_eq!(menu.step("search", true).as_deref(), Some("set"));
        assert_eq!(menu.step("set", false).as_deref(), Some("search"));
        assert_eq!(menu.step("search", false).as_deref(), Some("sync"));
        let mut option = Menu::of("set r", &[]);
        assert_eq!(option.step("set r", true).as_deref(), Some("set rnu"));
        assert_eq!(Menu::of("zz", &[]).step("zz", true), None);
    }

    #[test]
    fn a_command_is_known_by_how_it_begins() {
        assert_eq!(resolve("elsewhere"), Some("elsewhere"));
        assert_eq!(resolve("els"), Some("elsewhere"));
        assert_eq!(resolve("q"), Some("quit"));
        assert_eq!(resolve("s"), Some("search"));
        assert_eq!(resolve("se"), Some("set"));
        assert_eq!(resolve("syn"), Some("sync"));
        assert_eq!(resolve("kee"), Some("keep"));
        assert_eq!(resolve("k"), None);
        assert_eq!(resolve("unsub"), None);
        assert_eq!(resolve("x"), None);
        assert_eq!(resolve(""), None);
    }
}

//! A list to choose from by typing: a centred box with a search line over the list, as
//! vimtracker's picker is, after snacks.nvim's. What's typed matches a label's letters in order,
//! and the best match is first.

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::theme;

/// The list's width inside its border, at most, and the most rows it shows before it scrolls.
const WIDTH: u16 = 64;
const ROWS: usize = 12;

/// One thing to choose: what it's called, a word about it shown dim beside it, and what
/// choosing it means.
pub(crate) struct Item<T> {
    pub label: String,
    pub detail: String,
    pub pick: T,
}

pub(crate) struct Picker<T> {
    title: String,
    pub query: String,
    items: Vec<Item<T>>,
    /// The items that match, best first, each with where in its label the matched letters are.
    shown: Vec<(usize, Vec<u32>)>,
    cursor: usize,
    top: usize,
}

impl<T> Picker<T> {
    pub fn new(title: &str, items: Vec<Item<T>>) -> Self {
        let mut picker = Self {
            title: title.to_string(),
            query: String::new(),
            items,
            shown: Vec::new(),
            cursor: 0,
            top: 0,
        };
        picker.search();
        picker
    }

    fn search(&mut self) {
        // A search looks through the word beside a label too, after the label.
        let texts = self
            .items
            .iter()
            .map(|item| format!("{} {}", item.label, item.detail));
        let texts: Vec<String> = texts.collect();
        let texts: Vec<&str> = texts.iter().map(|text| &text[..]).collect();
        self.shown = rank(&texts, &self.query);
        (self.cursor, self.top) = (0, 0);
    }

    pub fn push(&mut self, character: char) {
        self.query.push(character);
        self.search();
    }

    pub fn pop(&mut self) {
        self.query.pop();
        self.search();
    }

    pub fn move_by(&mut self, by: isize) {
        let last = self.shown.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(by).min(last);
    }

    /// The item the cursor is on, if anything matches.
    pub fn chosen(&self) -> Option<&Item<T>> {
        let (item, _) = self.shown.get(self.cursor)?;
        self.items.get(*item)
    }

    /// Draws the box in the middle of an area, over what's there.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect) {
        let rows = self.shown.len().clamp(1, ROWS);
        let width = (WIDTH + 2).min(area.width);
        let height = (rows as u16 + 3).min(area.height);
        let rows = usize::from(height.saturating_sub(3)).max(1);
        self.top = self.top.min(self.cursor);
        self.top = self.top.max((self.cursor + 1).saturating_sub(rows));
        let window = Rect {
            x: area.x + (area.width - width) / 2,
            y: area.y + (area.height - height) / 3,
            width,
            height,
        };
        let inside = usize::from(width.saturating_sub(2));
        let mut lines = vec![Line::raw(format!("> {}_", self.query))];
        for (at, (item, matched)) in self.shown.iter().enumerate().skip(self.top).take(rows) {
            let item = &self.items[*item];
            let lit = Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD);
            let mut spans = vec![Span::raw(" ")];
            for (place, character) in item.label.chars().enumerate() {
                let style = match matched.contains(&(place as u32)) {
                    true => lit,
                    false => Style::new(),
                };
                spans.push(Span::styled(character.to_string(), style));
            }
            let used = 1 + item.label.width() + item.detail.width() + 1;
            if used < inside {
                spans.push(Span::raw(" ".repeat(inside - used)));
                // What matched in the word beside it is lit there, counted on from the label.
                let from = item.label.chars().count() + 1;
                for (place, character) in item.detail.chars().enumerate() {
                    let style = match matched.contains(&((from + place) as u32)) {
                        true => lit,
                        false => theme::faint(),
                    };
                    spans.push(Span::styled(character.to_string(), style));
                }
                spans.push(Span::raw(" "));
            }
            let mut line = Line::from(spans);
            if at == self.cursor {
                line = line.patch_style(theme::cursor());
            }
            lines.push(line);
        }
        if self.shown.is_empty() {
            lines.push(Line::styled(" nothing by that name", theme::faint()));
        }
        frame.render_widget(Clear, window);
        let style = Style::new().fg(theme::TEXT).bg(theme::MANTLE);
        // How many there are is said when there are more than fit.
        let title = match self.items.len() > ROWS {
            true => format!(
                " {} · {} of {} ",
                self.title,
                self.shown.len(),
                self.items.len()
            ),
            false => format!(" {} ", self.title),
        };
        let block = Block::bordered().title(title).style(style);
        frame.render_widget(Paragraph::new(lines).block(block), window);
    }
}

/// The positions of the labels a search matches, best first, with where in each its matched
/// letters are, counted in characters. Each word of the search matches on its own, its letters
/// in order. A label the search starts comes before one it's only scattered through, and the
/// order the labels came in breaks ties. An empty search keeps every label. After vimtracker's.
pub(crate) fn rank(labels: &[&str], needle: &str) -> Vec<(usize, Vec<u32>)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return (0..labels.len()).map(|at| (at, Vec::new())).collect();
    }
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(needle, CaseMatching::Ignore, Normalization::Smart);
    let searched = needle.to_lowercase();
    let mut buffer = Vec::new();
    let mut scored: Vec<(bool, u32, usize, Vec<u32>)> = labels
        .iter()
        .enumerate()
        .filter_map(|(at, label)| {
            let mut positions = Vec::new();
            let text = Utf32Str::new(label, &mut buffer);
            let score = pattern.indices(text, &mut matcher, &mut positions)?;
            positions.sort_unstable();
            positions.dedup();
            let starts = label.to_lowercase().starts_with(&searched);
            Some((!starts, score, at, positions))
        })
        .collect();
    scored.sort_by(|a, b| (a.0, b.1, a.2).cmp(&(b.0, a.1, b.2)));
    scored
        .into_iter()
        .map(|(_, _, at, positions)| (at, positions))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_in_order_match_and_a_start_comes_first() {
        let labels = ["Hacker News", "Lobsters", "The new blog", "Newsletter"];
        let found = |needle: &str| -> Vec<&str> {
            let ranked = rank(&labels, needle);
            ranked.into_iter().map(|(at, _)| labels[at]).collect()
        };
        assert_eq!(found(""), labels);
        // Scattered letters match too, after the label whose words they start.
        assert_eq!(found("hn"), ["Hacker News", "The new blog"]);
        assert_eq!(found("LOB"), ["Lobsters"]);
        assert_eq!(found("new")[0], "Newsletter");
        assert_eq!(found("new").len(), 3);
        assert!(found("zzz").is_empty());
        assert_eq!(rank(&labels, "hn")[0].1, [0, 7]);
    }
}

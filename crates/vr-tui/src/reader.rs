//! One post, or a page a post linked to, laid out to read, with a cursor to move through it as
//! through a buffer in Vim. The cursor is how a link is reached, and what a word to look up or
//! a picture to open is under.

use std::collections::{HashMap, HashSet};

use ratatui::text::Line;
use unicode_width::UnicodeWidthChar;
use vr_core::doc::{self, Block, Doc, Inline};
use vr_core::store::{Post, PostHead};

use crate::graphics::{self, Picture};
use crate::jump::{self, Match};
use crate::layout::{Mark, Pictures, Placed, Target, lay_out_wide, wrap};
use crate::theme;

/// The lines kept between the cursor and the window's edge.
const SCROLL_OFF: usize = 3;

/// Where in the window to put the cursor's line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Top,
    Middle,
    Bottom,
}

/// A picture of the text being read.
pub(crate) struct Shown {
    pub id: u32,
    pub picture: Picture,
    /// How many characters the terminal was told it covers, once it has been sent.
    pub cells: Option<(usize, usize)>,
}

pub(crate) struct Reader {
    /// The post. A page reached by a link is a post that no feed has, with an id below zero.
    pub post: Post,
    /// Whose it is, for the line at the bottom.
    pub feed_title: String,
    /// The line under the title: whose it is and when.
    about: String,
    pub doc: Doc,
    /// Whether the article from the post's page is shown, and not the feed's text.
    pub full: bool,
    /// What to say in place of the text while there is none.
    pub note: String,
    lines: Vec<Line<'static>>,
    /// How many of `lines` come before the post's own: its title and what's under it.
    header: usize,
    /// The line of the post each of its top-level blocks starts at, after the header.
    starts: Vec<usize>,
    /// Where the links and pictures are, in reading order.
    marks: Vec<Mark>,
    /// The width `lines` were laid out for. Zero before the first drawing.
    pub width: usize,
    /// How wide a table may be: to the window's edge, past where the text is wrapped.
    wide: usize,
    pub top: usize,
    pub height: usize,
    /// The boxes that open which are open, by their numbers.
    open: HashSet<usize>,
    /// The text last searched for with `/`, whose places are lit.
    pub search: Option<String>,
    /// The cursor's line and column, and the column it would be in were the line long enough.
    pub cursor: (usize, usize),
    want: usize,
    /// The pictures that have arrived, by address.
    pub pictures: HashMap<String, Shown>,
    /// The height the pictures were sized for, and whether something has changed since `lines`
    /// were laid out.
    sized_for: usize,
    pub stale: bool,
}

/// The addresses of every picture in these blocks, in order.
fn picture_sources(blocks: &[Block], sources: &mut Vec<String>) {
    for block in blocks {
        match block {
            Block::Image { src, .. } if !sources.contains(src) => sources.push(src.clone()),
            Block::Quote(inner) => picture_sources(inner, sources),
            Block::Details { blocks, .. } => picture_sources(blocks, sources),
            Block::List { items, .. } => {
                items.iter().for_each(|item| picture_sources(item, sources));
            }
            _ => {}
        }
    }
}

/// A place in the text that holds when it's laid out again: the number of the block, how many
/// lines into it, and how many lines the block had, counting the blank one after it.
type Place = (usize, usize, usize);

/// The block number that stands for the lines above the text: the title and what's under it.
/// The place's second number is then the line itself.
const HEADER: usize = usize::MAX;

impl Reader {
    /// A post from a feed. `about` is the line under its title.
    pub fn new(post: Post, feed_title: String, about: String) -> Self {
        let full = post.full_html.is_some();
        let html = post.full_html.as_deref().unwrap_or(&post.html);
        let doc = doc::parse(html, post.head.url.as_deref());
        Self {
            post,
            feed_title,
            about,
            doc,
            full,
            note: "The feed has no text for this post. o opens it in the browser.".to_string(),
            lines: Vec::new(),
            header: 0,
            starts: Vec::new(),
            marks: Vec::new(),
            width: 0,
            top: 0,
            height: 0,
            open: HashSet::new(),
            search: None,
            cursor: (0, 0),
            want: 0,
            pictures: HashMap::new(),
            sized_for: 0,
            wide: 0,
            stale: false,
        }
    }

    /// A page a link led to, before it has been fetched. `id` is below zero, and its own.
    pub fn linked(id: i64, url: String, site: String) -> Self {
        let head = PostHead {
            id,
            feed_id: 0,
            title: url.clone(),
            url: Some(url.clone()),
            published: 0,
            read: true,
            words: None,
            stub: false,
        };
        let post = Post {
            head,
            author: None,
            html: String::new(),
            full_html: None,
            position: 0.0,
        };
        let mut page = Self::new(post, site, url);
        page.note = "Fetching the page…".to_string();
        page
    }

    /// Whether this is a post from a feed, and not a page a link led to.
    pub fn is_post(&self) -> bool {
        self.post.head.id > 0
    }

    /// The addresses of the pictures in the text being shown, in order.
    pub fn picture_sources(&self) -> Vec<String> {
        let mut sources = Vec::new();
        picture_sources(&self.doc.blocks, &mut sources);
        sources
    }

    /// Wraps the text for a width, and sizes its pictures for the window, if something has
    /// changed since it last was, keeping the place: the one it was left at last time on the
    /// first drawing, and the ones on screen after that. A picture not yet sent at its size is
    /// written to `out`.
    pub fn lay_out(&mut self, width: usize, wide: usize, cell: (u32, u32), out: &mut Vec<u8>) {
        let same = self.width == width && self.wide == wide;
        if same && self.sized_for == self.height && !self.stale {
            return;
        }
        self.wide = wide;
        let first = self.width == 0;
        let (top, cursor) = if first {
            // The place it was left at last time, as so many millionths through its block.
            let kept = self.post.position.max(0.0);
            let place = if kept == 0.0 {
                // Not begun, or read to its end: from the title.
                (HEADER, 0, 1)
            } else {
                (
                    kept.floor() as usize,
                    (kept.fract() * 1e6) as usize,
                    1_000_000,
                )
            };
            (place, place)
        } else {
            (self.place_of(self.top), self.place_of(self.cursor.0))
        };
        // A picture is at most as wide as the text and two thirds of the window tall.
        let most = (width, (self.height * 2 / 3).max(4));
        let mut pictures = Pictures::new();
        for (src, shown) in &mut self.pictures {
            let (columns, rows) =
                graphics::cells((shown.picture.width, shown.picture.height), cell, most);
            if shown.cells != Some((columns, rows)) {
                if shown.cells.is_some() {
                    let _ = graphics::forget(out, shown.id);
                }
                let _ = graphics::transmit(out, shown.id, &shown.picture.png, (columns, rows));
                shown.cells = Some((columns, rows));
            }
            let placed = Placed {
                id: shown.id,
                columns,
                rows,
            };
            pictures.insert(src.clone(), placed);
        }

        let plain = |text: &str| Inline {
            text: text.to_string(),
            style: Default::default(),
            link: None,
            note: None,
        };
        let title = wrap(&[plain(&self.post.head.title)], width, theme::heading());
        // How long it is to read, at a little under four words a second.
        let minutes = self.doc.words().div_ceil(230);
        let about = match minutes {
            0 => self.about.clone(),
            minutes => format!("{} · {minutes} min", self.about),
        };
        let about = wrap(&[plain(&about)], width, theme::faint());
        let mut lines: Vec<Line<'static>> =
            title.into_iter().chain(about).map(Line::from).collect();
        lines.push(Line::raw(""));
        if self.doc.blocks.is_empty() {
            lines.extend(
                wrap(&[plain(&self.note)], width, theme::faint())
                    .into_iter()
                    .map(Line::from),
            );
        }
        let laid = lay_out_wide(&self.doc, (width, wide), &pictures, &self.open);
        self.header = lines.len();
        self.starts = laid.starts;
        self.marks = laid.marks;
        for mark in &mut self.marks {
            mark.line += self.header;
        }
        lines.extend(laid.lines);
        self.lines = lines;
        self.width = width;
        self.sized_for = self.height;
        self.stale = false;
        self.cursor.0 = self.line_of(cursor);
        self.top = if first {
            // The line it was left on, a little down from the window's top.
            self.cursor.0.saturating_sub(SCROLL_OFF)
        } else {
            self.line_of(top)
        };
        self.cursor.1 = self.nearest_column(self.cursor.0, self.want.max(self.cursor.1));
        self.follow();
    }

    /// Shows the article from the post's page, or the feed's text, from its top.
    pub fn show(&mut self, full: bool) {
        let html = match &self.post.full_html {
            Some(html) if full => html,
            _ => &self.post.html,
        };
        self.doc = doc::parse(html, self.post.head.url.as_deref());
        self.full = full && self.post.full_html.is_some();
        // The place in one text says nothing of the place in the other.
        self.post.position = 0.0;
        self.width = 0;
        self.top = 0;
        self.cursor = (0, 0);
        self.want = 0;
        self.open.clear();
        self.stale = true;
    }

    /// Opens the box whose summary is on the cursor's line, or shuts it. False when the line
    /// has none.
    pub fn toggle_details(&mut self) -> bool {
        let line = self.cursor.0;
        let number = self.marks.iter().find_map(|mark| match mark.target {
            Target::Details(number) if mark.line == line => Some(number),
            _ => None,
        });
        let Some(number) = number else { return false };
        if !self.open.remove(&number) {
            self.open.insert(number);
        }
        self.stale = true;
        true
    }

    // --- Places ---

    /// The lines of the block with this number: where it starts, after the header, and how
    /// many it has.
    fn block_lines(&self, block: usize) -> (usize, usize) {
        let start = self.starts.get(block).copied().unwrap_or(0);
        let end = self
            .starts
            .get(block + 1)
            .copied()
            .unwrap_or(self.lines.len().saturating_sub(self.header));
        (start, end.saturating_sub(start).max(1))
    }

    fn place_of(&self, line: usize) -> Place {
        let Some(line) = line.checked_sub(self.header) else {
            return (HEADER, line, 1);
        };
        let block = self
            .starts
            .partition_point(|&start| start <= line)
            .saturating_sub(1);
        let (start, length) = self.block_lines(block);
        (block, line.saturating_sub(start).min(length - 1), length)
    }

    /// The line a place is on now. In a block that has changed its length, by a picture
    /// arriving or the window's width changing, the place is as far through as it was, and the
    /// block's last line stays its last.
    fn line_of(&self, (block, offset, length): Place) -> usize {
        if block == HEADER || self.starts.is_empty() {
            return offset.min(self.header.saturating_sub(1));
        }
        let block = block.min(self.starts.len() - 1);
        let (start, now) = self.block_lines(block);
        let into = if now == length {
            offset
        } else if offset + 1 == length {
            now - 1
        } else {
            (offset as f64 / length as f64 * now as f64).round() as usize
        };
        self.header + start + into.min(now - 1)
    }

    /// The top the window has when the text's last line is its last.
    fn end_top(&self) -> usize {
        self.lines.len().saturating_sub(self.height.max(1))
    }

    /// The furthest the window goes: the text's last line near its top, as in Vim, with
    /// nothing under it.
    fn last_top(&self) -> usize {
        let off = SCROLL_OFF.min(self.height.saturating_sub(1) / 2);
        self.lines.len().saturating_sub(1 + off).max(self.end_top())
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Moves the window so the cursor's line is at its top, its middle or its bottom, as far
    /// from an edge as the cursor is kept: `zt`, `zz`, `zb`.
    pub fn view(&mut self, at: View) {
        let off = SCROLL_OFF.min(self.height.saturating_sub(1) / 2);
        let line = self.cursor.0;
        self.top = match at {
            View::Top => line.saturating_sub(off),
            View::Middle => line.saturating_sub(self.height / 2),
            View::Bottom => (line + off + 1).saturating_sub(self.height),
        }
        .min(self.last_top());
    }

    /// The place to come back to: the number of the block the cursor is in, and in the
    /// fraction how far through it. A post read to its end starts again from the top.
    pub fn position(&self) -> f64 {
        if self.lines.is_empty() || self.top >= self.end_top() {
            return 0.0;
        }
        let (block, offset, length) = self.place_of(self.cursor.0);
        if block == HEADER {
            // Still on the title: not begun.
            return 0.0;
        }
        block as f64 + (offset as f64 / length as f64).min(0.999)
    }

    /// Whether the text's end is in the window: it's been read through.
    pub fn at_end(&self) -> bool {
        !self.lines.is_empty() && self.top >= self.end_top()
    }

    /// How much of the text is above the window's bottom.
    pub fn progress(&self) -> f64 {
        if self.lines.is_empty() {
            return 1.0;
        }
        ((self.top + self.height) as f64 / self.lines.len() as f64).min(1.0)
    }

    // --- What's drawn ---

    /// The lines in the window.
    pub fn visible(&self) -> Vec<Line<'static>> {
        self.lines
            .iter()
            .skip(self.top)
            .take(self.height)
            .cloned()
            .collect()
    }

    /// Where the cursor is in the window, across and down, when it's inside.
    pub fn cursor_in_window(&self) -> Option<(u16, u16)> {
        let row = self.cursor.0.checked_sub(self.top)?;
        (row < self.height).then_some((self.cursor.1 as u16, row as u16))
    }

    // --- The cursor ---

    /// A line's characters that take room, each with the column it starts at.
    fn characters(&self, line: usize) -> Vec<(usize, char)> {
        let mut column = 0;
        let mut characters = Vec::new();
        let spans = self.lines.get(line).map_or(&[][..], |line| &line.spans[..]);
        for character in spans.iter().flat_map(|span| span.content.chars()) {
            let wide = character.width().unwrap_or(0);
            if wide > 0 {
                characters.push((column, character));
                column += wide;
            }
        }
        characters
    }

    /// The column of the character at or before a column on a line, which is none past the
    /// line's last.
    fn nearest_column(&self, line: usize, column: usize) -> usize {
        self.characters(line)
            .iter()
            .rev()
            .map(|&(start, _)| start)
            .find(|&start| start <= column)
            .unwrap_or(0)
    }

    /// Brings the window to the cursor, a few lines kept clear of its edges where there's room.
    fn follow(&mut self) {
        let last = self.lines.len().saturating_sub(1);
        self.cursor.0 = self.cursor.0.min(last);
        let off = SCROLL_OFF.min(self.height.saturating_sub(1) / 2);
        self.top = self.top.min(self.cursor.0.saturating_sub(off));
        let lowest = (self.cursor.0 + off + 1).min(self.lines.len());
        self.top = self.top.max(lowest.saturating_sub(self.height.max(1)));
    }

    pub fn put(&mut self, line: usize, column: usize) {
        self.cursor = (line.min(self.lines.len().saturating_sub(1)), column);
        self.cursor.1 = self.nearest_column(self.cursor.0, column);
        self.want = self.cursor.1;
        self.follow();
    }

    /// Down or up by lines, keeping to the column the cursor was last put in.
    pub fn move_lines(&mut self, by: isize) {
        let last = self.lines.len().saturating_sub(1);
        self.cursor.0 = self.cursor.0.saturating_add_signed(by).min(last);
        self.cursor.1 = self.nearest_column(self.cursor.0, self.want);
        self.follow();
    }

    /// Right or left by characters, within the line.
    pub fn move_columns(&mut self, by: isize) {
        let characters = self.characters(self.cursor.0);
        let at = characters
            .iter()
            .position(|&(start, _)| start == self.cursor.1)
            .unwrap_or(0);
        let to = at
            .saturating_add_signed(by)
            .min(characters.len().saturating_sub(1));
        let column = characters.get(to).map_or(0, |&(start, _)| start);
        self.put(self.cursor.0, column);
    }

    pub fn line_start(&mut self) {
        self.put(self.cursor.0, 0);
    }

    pub fn line_end(&mut self) {
        self.put(self.cursor.0, usize::MAX);
        // Down and up from here keep to the ends of lines.
        self.want = usize::MAX;
    }

    /// To the line's first character that isn't a space.
    pub fn first_word(&mut self) {
        let characters = self.characters(self.cursor.0);
        let column = characters
            .iter()
            .find(|(_, character)| !character.is_whitespace())
            .map_or(0, |&(start, _)| start);
        self.put(self.cursor.0, column);
    }

    pub fn go_top(&mut self) {
        self.put(0, 0);
        self.top = 0;
    }

    pub fn go_bottom(&mut self) {
        self.put(usize::MAX, 0);
    }

    /// The cursor and the window together, down or up by lines.
    pub fn page(&mut self, by: isize) {
        // No further than the text's end at the window's bottom: a page of nothing is no use.
        let furthest = self.end_top().max(self.top);
        self.top = self.top.saturating_add_signed(by).min(furthest);
        self.move_lines(by);
    }

    /// The window alone, down or up by lines. The cursor comes with it only to stay inside.
    pub fn scroll(&mut self, by: isize) {
        self.top = self.top.saturating_add_signed(by).min(self.last_top());
        let bottom = (self.top + self.height.max(1) - 1).min(self.lines.len().saturating_sub(1));
        let line = self.cursor.0.clamp(self.top, bottom);
        if line != self.cursor.0 {
            self.cursor.0 = line;
            self.cursor.1 = self.nearest_column(line, self.want);
        }
    }

    /// Where each word of a line starts and ends, as columns. A word is whatever stands
    /// between spaces.
    fn words(&self, line: usize) -> Vec<(usize, usize)> {
        let mut words: Vec<(usize, usize)> = Vec::new();
        let mut inside = false;
        for (column, character) in self.characters(line) {
            if character.is_whitespace() {
                inside = false;
            } else if inside {
                words.last_mut().expect("inside a word").1 = column;
            } else {
                words.push((column, column));
                inside = true;
            }
        }
        words
    }

    /// To the start of the next word, on this line or a later one.
    pub fn word_forward(&mut self) {
        let (line, column) = self.cursor;
        let next = self
            .words(line)
            .into_iter()
            .find(|&(start, _)| start > column);
        let found = next.map(|(start, _)| (line, start)).or_else(|| {
            (line + 1..self.lines.len())
                .find_map(|line| self.words(line).first().map(|&(start, _)| (line, start)))
        });
        if let Some((line, column)) = found {
            self.put(line, column);
        }
    }

    /// To the start of this word, or of the one before, on this line or an earlier one.
    pub fn word_back(&mut self) {
        let (line, column) = self.cursor;
        let before = self
            .words(line)
            .into_iter()
            .rev()
            .find(|&(start, _)| start < column);
        let found = before.map(|(start, _)| (line, start)).or_else(|| {
            (0..line)
                .rev()
                .find_map(|line| self.words(line).last().map(|&(start, _)| (line, start)))
        });
        if let Some((line, column)) = found {
            self.put(line, column);
        }
    }

    /// To the end of this word, or of the next, on this line or a later one.
    pub fn word_end(&mut self) {
        let (line, column) = self.cursor;
        let next = self.words(line).into_iter().find(|&(_, end)| end > column);
        let found = next.map(|(_, end)| (line, end)).or_else(|| {
            (line + 1..self.lines.len())
                .find_map(|line| self.words(line).first().map(|&(_, end)| (line, end)))
        });
        if let Some((line, column)) = found {
            self.put(line, column);
        }
    }

    /// To the next heading, or the one before, as `]]` and `[[` go in a Markdown file. False
    /// when there's none that way.
    pub fn heading(&mut self, forward: bool) -> bool {
        let blocks = self.doc.blocks.iter().zip(&self.starts);
        let mut headings = blocks.filter_map(|(block, start)| match block {
            Block::Heading { .. } => Some(self.header + start),
            _ => None,
        });
        let at = self.cursor.0;
        let line = match forward {
            true => headings.find(|&line| line > at),
            false => headings.rfind(|&line| line < at),
        };
        if let Some(line) = line {
            self.put(line, 0);
        }
        line.is_some()
    }

    /// To the next line with nothing on it, or the one before: the gaps between blocks.
    pub fn paragraph(&mut self, forward: bool) {
        let blank = |line: &usize| self.words(*line).is_empty();
        let line = if forward {
            (self.cursor.0 + 1..self.lines.len()).find(blank)
        } else {
            (0..self.cursor.0).rev().find(blank)
        };
        let end = if forward { usize::MAX } else { 0 };
        self.put(line.unwrap_or(end), 0);
    }

    /// Where a pattern is in the lines in the window.
    pub fn find(&self, pattern: &str) -> Vec<Match> {
        (self.top..(self.top + self.height).min(self.lines.len()))
            .flat_map(|line| jump::find(line, &self.characters(line), pattern))
            .collect()
    }

    /// Where a pattern is in the whole text, in reading order.
    pub fn find_all(&self, pattern: &str) -> Vec<Match> {
        (0..self.lines.len())
            .flat_map(|line| jump::find(line, &self.characters(line), pattern))
            .collect()
    }

    /// Puts the cursor on the next place the text searched for is, after a place or before
    /// it, going round at the text's end. `at` lets the place itself count. Says which match
    /// it is of how many, or nothing when there are none.
    pub fn go_found(
        &mut self,
        from: (usize, usize),
        forward: bool,
        at: bool,
    ) -> Option<(usize, usize)> {
        let all = self.find_all(self.search.as_deref()?);
        let place = |found: &Match| (found.line, found.start);
        let index = if forward {
            all.iter()
                .position(|found| place(found) > from || (at && place(found) == from))
                .unwrap_or(0)
        } else {
            all.iter()
                .rposition(|found| place(found) < from)
                .unwrap_or(all.len().checked_sub(1)?)
        };
        let found = all.get(index)?;
        self.put(found.line, found.start);
        Some((index + 1, all.len()))
    }

    // --- Links and pictures ---

    /// What the cursor is on, if it's a link or a picture.
    pub fn target(&self) -> Option<&Target> {
        self.mark_at(self.cursor).map(|mark| &mark.target)
    }

    fn mark_at(&self, (line, column): (usize, usize)) -> Option<&Mark> {
        self.marks
            .iter()
            .find(|mark| mark.line == line && mark.columns.contains(&column))
    }

    /// The first footnote's mark on a line at or after a column: the note, and the column
    /// its mark ends before.
    pub fn note_on_line(&self, line: usize, from: usize) -> Option<(usize, usize)> {
        self.marks
            .iter()
            .filter(|mark| mark.line == line && mark.columns.start >= from)
            .find_map(|mark| match mark.target {
                Target::Note(note) => Some((note, mark.columns.end)),
                _ => None,
            })
    }

    /// A footnote as a text of its own, with the post's links, to lay out in a window.
    pub fn note(&self, note: usize) -> Option<Doc> {
        Some(Doc {
            blocks: self.doc.notes.get(note)?.clone(),
            links: self.doc.links.clone(),
            notes: Vec::new(),
        })
    }

    /// How a footnote starts, on one line.
    pub fn note_start(&self, note: usize) -> String {
        fn text(blocks: &[Block], out: &mut String) {
            for block in blocks {
                match block {
                    Block::Paragraph(inlines) | Block::Heading { inlines, .. } => {
                        inlines.iter().for_each(|inline| out.push_str(&inline.text));
                        out.push(' ');
                    }
                    Block::Quote(inner) => text(inner, out),
                    Block::List { items, .. } => items.iter().for_each(|item| text(item, out)),
                    _ => {}
                }
            }
        }
        let mut start = String::new();
        text(
            self.doc.notes.get(note).map_or(&[][..], |n| &n[..]),
            &mut start,
        );
        start.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Where a link goes.
    /// Every link of the page in the order they come, each with the words it's on, where
    /// those are laid out: a link inside a shut box or a note has its address alone.
    pub fn links(&self) -> Vec<(String, String)> {
        let mut words = vec![String::new(); self.doc.links.len()];
        for mark in &self.marks {
            let Target::Link(link) = mark.target else {
                continue;
            };
            let (Some(line), Some(text)) = (self.lines.get(mark.line), words.get_mut(link)) else {
                continue;
            };
            let line: String = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect();
            let piece: String = line
                .chars()
                .skip(mark.columns.start)
                .take(mark.columns.len())
                .collect();
            // A link that goes over a line's end is in pieces.
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(piece.trim());
        }
        words
            .into_iter()
            .zip(self.doc.links.iter().cloned())
            .collect()
    }

    /// The first link on the cursor's line or after it.
    pub fn link_from_cursor(&self) -> Option<usize> {
        self.marks.iter().find_map(|mark| match mark.target {
            Target::Link(link) if mark.line >= self.cursor.0 => Some(link),
            _ => None,
        })
    }

    pub fn link(&self, link: usize) -> Option<&str> {
        self.doc.links.get(link).map(String::as_str)
    }

    /// To the next link after the cursor, or the one before it. False when there isn't one.
    pub fn next_mark(&mut self, forward: bool) -> bool {
        let here = self.target().cloned();
        let cursor = self.cursor;
        // Pictures are passed over: in a post full of them they'd be most of the stops.
        let other = |mark: &&Mark| {
            !matches!(mark.target, Target::Picture(_)) && Some(&mark.target) != here.as_ref()
        };
        let found = if forward {
            self.marks
                .iter()
                .filter(|mark| (mark.line, mark.columns.start) > cursor)
                .find(other)
        } else {
            let before = self
                .marks
                .iter()
                .rev()
                .filter(|mark| (mark.line, mark.columns.start) < cursor)
                .find(other);
            // To where it starts, when it's wrapped over lines or is a picture of many rows.
            before.and_then(|found| self.marks.iter().find(|mark| mark.target == found.target))
        };
        let Some(mark) = found else { return false };
        self.put(mark.line, mark.columns.start);
        true
    }

    /// The word under the cursor, without the punctuation around it or a possessive's ending.
    /// A word here is letters and digits, with the hyphens and apostrophes inside it.
    pub fn word(&self) -> Option<String> {
        let characters = self.characters(self.cursor.0);
        let at = characters
            .iter()
            .position(|&(column, _)| column == self.cursor.1)?;
        let inside = |c: char| c.is_alphanumeric() || matches!(c, '-' | '\'' | '’');
        if !inside(characters[at].1) {
            return None;
        }
        let start = (0..=at)
            .rev()
            .take_while(|&index| inside(characters[index].1))
            .last()?;
        let word: String = characters[start..]
            .iter()
            .map(|&(_, character)| character)
            .take_while(|&character| inside(character))
            .collect();
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let word = word
            .strip_suffix("'s")
            .or_else(|| word.strip_suffix("’s"))
            .unwrap_or(word);
        (!word.is_empty()).then(|| word.to_string())
    }
}

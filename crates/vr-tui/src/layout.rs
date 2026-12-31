//! A post's blocks as lines of a given width: paragraphs wrapped at words, quotes behind a bar,
//! lists hung from their markers, code and tables kept on their own lines. With the lines come
//! the marks: where in them each link and picture is, for the cursor to act on.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use vr_core::doc::{Block, Doc, Inline};

use crate::{graphics, theme};

type Spans = Vec<Span<'static>>;

/// A picture the terminal has, and how many characters it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub id: u32,
    pub columns: usize,
    pub rows: usize,
}

/// The pictures that have arrived, by address.
pub type Pictures = HashMap<String, Placed>;

/// What a stretch of a line is, beyond its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A box that opens, by its number among the post's, counted from the top.
    Details(usize),
    /// A footnote's mark, as an index into the post's notes.
    Note(usize),
    /// A link, as an index into the post's links.
    Link(usize),
    /// A picture, by its address.
    Picture(String),
}

/// A stretch of one line that is a link or a picture. A link wrapped over two lines has a mark
/// on each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub line: usize,
    pub columns: Range<usize>,
    pub target: Target,
}

/// A post laid out: its lines, the line each of its top-level blocks starts at, and its marks in
/// reading order.
pub struct Laid {
    pub lines: Vec<Line<'static>>,
    pub starts: Vec<usize>,
    pub marks: Vec<Mark>,
}

/// What laying out is given and what it gathers on the way.
struct Page<'a> {
    lines: Vec<Line<'static>>,
    marks: Vec<Mark>,
    pictures: &'a Pictures,
    width: usize,
    /// How wide a table may be, where the window has more room than the text is wrapped to.
    wide: usize,
    /// The boxes that are open, and the number the next one met has.
    open: &'a HashSet<usize>,
    details: usize,
}

pub fn lay_out(doc: &Doc, width: usize, pictures: &Pictures) -> Laid {
    lay_out_with(doc, width, pictures, &HashSet::new())
}

/// How many boxes that open there are in these blocks, those inside others too.
fn count_details(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            Block::Details { blocks, .. } => 1 + count_details(blocks),
            Block::Quote(inner) => count_details(inner),
            Block::List { items, .. } => items.iter().map(|item| count_details(item)).sum(),
            _ => 0,
        })
        .sum()
}

/// Lays a post out with some of its boxes open: those whose numbers are given.
pub fn lay_out_with(doc: &Doc, width: usize, pictures: &Pictures, open: &HashSet<usize>) -> Laid {
    lay_out_wide(doc, (width, width), pictures, open)
}

/// Lays a post out for a width, with another that a table too wide for the first may take.
pub fn lay_out_wide(
    doc: &Doc,
    (width, wide): (usize, usize),
    pictures: &Pictures,
    open: &HashSet<usize>,
) -> Laid {
    let mut page = Page {
        lines: Vec::new(),
        marks: Vec::new(),
        pictures,
        width: width.max(20),
        wide: wide.max(width).max(20),
        open,
        details: 0,
    };
    let mut starts = Vec::new();
    for block in &doc.blocks {
        if !page.lines.is_empty() {
            page.lines.push(Line::raw(""));
        }
        starts.push(page.lines.len());
        page.blocks(std::slice::from_ref(block), &[], &[], false);
    }
    Laid {
        lines: page.lines,
        starts,
        marks: page.marks,
    }
}

fn width_of(spans: &[Span]) -> usize {
    spans.iter().map(|span| span.content.width()).sum()
}

impl Page<'_> {
    /// Adds wrapped rows, the first after `first` and the others after `rest`, with their links
    /// as marks.
    fn rows(&mut self, wrapped: Wrapped, first: &[Span<'static>], rest: &[Span<'static>]) {
        let from = self.lines.len();
        for (row, spans) in wrapped.rows.into_iter().enumerate() {
            let prefix = if row == 0 { first } else { rest };
            self.lines.push(Line::from(
                prefix.iter().cloned().chain(spans).collect::<Spans>(),
            ));
        }
        for (row, columns, target) in wrapped.links {
            let indent = width_of(if row == 0 { first } else { rest });
            self.marks.push(Mark {
                line: from + row,
                columns: columns.start + indent..columns.end + indent,
                target,
            });
        }
    }

    /// Adds one row that is all, after its indent, a picture or the words standing for one.
    fn picture_row(&mut self, prefix: &[Span<'static>], spans: Spans, src: &str) {
        let indent = width_of(prefix) + spans.first().map_or(0, |pad| pad.content.width());
        let end = width_of(prefix) + width_of(&spans);
        self.marks.push(Mark {
            line: self.lines.len(),
            columns: indent..end.max(indent + 1),
            target: Target::Picture(src.to_string()),
        });
        self.lines.push(Line::from(
            prefix.iter().cloned().chain(spans).collect::<Spans>(),
        ));
    }

    /// Lays out blocks one under another, a blank line between. The first line of the first
    /// block goes after `first`, every other line after `rest`: a list item's marker and its
    /// indent.
    fn blocks(
        &mut self,
        all: &[Block],
        first: &[Span<'static>],
        rest: &[Span<'static>],
        in_item: bool,
    ) {
        for (index, block) in all.iter().enumerate() {
            let first = if index == 0 { first } else { rest };
            // A list inside an item sits tight under the line that introduces it.
            let tight = in_item && matches!(block, Block::List { .. });
            if index > 0 && !tight {
                // A quote's blank line is its bar alone.
                let mut blank = Line::from(rest.to_vec());
                if let Some(last) = blank.spans.last_mut() {
                    last.content = last.content.trim_end().to_string().into();
                }
                self.lines.push(blank);
            }
            let room = self.width.saturating_sub(width_of(rest)).max(8);
            match block {
                Block::Paragraph(inlines) => {
                    self.rows(wrap_marked(inlines, room, Style::new()), first, rest);
                }
                Block::Heading { level, inlines } => {
                    let style = if *level <= 2 {
                        theme::heading()
                    } else {
                        theme::bold()
                    };
                    self.rows(wrap_marked(inlines, room, style), first, rest);
                }
                Block::Quote(inner) => {
                    let bar = Span::styled("│ ", theme::faint());
                    let with_bar = |prefix: &[Span<'static>]| {
                        prefix
                            .iter()
                            .cloned()
                            .chain([bar.clone()])
                            .collect::<Spans>()
                    };
                    self.blocks(inner, &with_bar(first), &with_bar(rest), false);
                }
                Block::List { ordered, items } => {
                    for (number, item) in items.iter().enumerate() {
                        let marker = if *ordered {
                            format!("{}. ", number + 1)
                        } else {
                            "• ".to_string()
                        };
                        let indent = " ".repeat(marker.width());
                        let lead = if number == 0 { first } else { rest };
                        let item_first: Spans = lead
                            .iter()
                            .cloned()
                            .chain([Span::styled(marker, theme::faint())])
                            .collect();
                        let item_rest: Spans =
                            rest.iter().cloned().chain([Span::raw(indent)]).collect();
                        self.blocks(item, &item_first, &item_rest, true);
                    }
                }
                Block::Details { summary, blocks } => {
                    let number = self.details;
                    self.details += 1;
                    let open = self.open.contains(&number);
                    let mark = Span::styled(if open { "▾ " } else { "▸ " }, theme::faint());
                    let with = |prefix: &[Span<'static>], span: Span<'static>| {
                        prefix.iter().cloned().chain([span]).collect::<Spans>()
                    };
                    let at = self.lines.len();
                    let indent = width_of(first);
                    self.marks.push(Mark {
                        line: at,
                        columns: indent..indent + 1,
                        target: Target::Details(number),
                    });
                    let summary =
                        wrap_marked(summary, room.saturating_sub(2).max(8), theme::bold());
                    self.rows(summary, &with(first, mark), &with(rest, Span::raw("  ")));
                    if open {
                        let inside = with(rest, Span::styled("│ ", theme::faint()));
                        self.blocks(blocks, &inside, &inside, false);
                    } else {
                        // Those inside keep their numbers whether this one is open or not.
                        self.details += count_details(blocks);
                    }
                }
                Block::Code(code) => {
                    // Each word in the colour of what the page's highlighter said it is. A
                    // block nothing was said of is all in the one colour code has in a line.
                    let plain = match code.tokens.is_empty() {
                        true => Style::new().fg(theme::CODE),
                        false => Style::new().fg(theme::TEXT),
                    };
                    // A line too long for the window goes on under itself, after a mark.
                    let wide = room.saturating_sub(4).max(8);
                    let mut tokens = code.tokens.iter().peekable();
                    let mut rows = Vec::new();
                    let mut row = vec![Span::raw("  ")];
                    let (mut piece, mut drawn, mut across) = (String::new(), plain, 0);
                    let put = |row: &mut Vec<Span<'static>>, piece: &mut String, style: Style| {
                        if !piece.is_empty() {
                            row.push(Span::styled(std::mem::take(piece), style));
                        }
                    };
                    for (at, character) in code.text.char_indices() {
                        while tokens.peek().is_some_and(|(range, _)| range.end <= at) {
                            tokens.next();
                        }
                        if character == '\n' {
                            put(&mut row, &mut piece, drawn);
                            rows.push(std::mem::replace(&mut row, vec![Span::raw("  ")]));
                            across = 0;
                            continue;
                        }
                        let style = match tokens.peek() {
                            Some((range, token)) if range.start <= at => theme::token(*token),
                            _ => plain,
                        };
                        let (shown, times) = match character {
                            '\t' => (' ', 4),
                            other => (other, 1),
                        };
                        for _ in 0..times {
                            let width = shown.width().unwrap_or(0);
                            if across + width > wide {
                                put(&mut row, &mut piece, drawn);
                                let on = vec![Span::styled("  ↪ ", theme::faint())];
                                rows.push(std::mem::replace(&mut row, on));
                                across = 0;
                            }
                            if style != drawn {
                                put(&mut row, &mut piece, drawn);
                                drawn = style;
                            }
                            piece.push(shown);
                            across += width;
                        }
                    }
                    put(&mut row, &mut piece, drawn);
                    rows.push(row);
                    self.rows(
                        Wrapped {
                            rows,
                            links: Vec::new(),
                        },
                        first,
                        rest,
                    );
                }
                Block::Math { rows, flat } => {
                    // Set in from the text, as it takes its lines. Where the window is too
                    // narrow for them it's the one line, wrapped as text is.
                    let style = Style::new().fg(theme::MATH);
                    let wide = rows.iter().map(|row| row.width()).max().unwrap_or(0);
                    let set = match wide + 4 <= room {
                        true => Wrapped {
                            rows: rows
                                .iter()
                                .map(|row| vec![Span::styled(format!("    {row}"), style)])
                                .collect(),
                            links: Vec::new(),
                        },
                        false => {
                            let inline = Inline {
                                text: flat.clone(),
                                style: vr_core::doc::Style {
                                    math: true,
                                    ..Default::default()
                                },
                                link: None,
                                note: None,
                            };
                            wrap_marked(&[inline], room, Style::new())
                        }
                    };
                    self.rows(set, first, rest);
                }
                Block::Image { src, .. } if self.pictures.contains_key(src) => {
                    let placed = self.pictures[src];
                    let columns = placed.columns.min(room);
                    let style = Style::new().fg(graphics::id_color(placed.id));
                    for row in 0..placed.rows {
                        let spans = vec![
                            Span::raw(" ".repeat((room - columns) / 2)),
                            Span::styled(graphics::placeholder_row(row, columns), style),
                        ];
                        self.picture_row(if row == 0 { first } else { rest }, spans, src);
                    }
                }
                Block::Image { src, alt } => {
                    let label = if alt.is_empty() {
                        "▣ image".to_string()
                    } else {
                        format!("▣ {alt}")
                    };
                    let inline = Inline {
                        text: label,
                        style: Default::default(),
                        link: None,
                        note: None,
                    };
                    let rows = wrap(&[inline], room, theme::faint());
                    for (row, mut spans) in rows.into_iter().enumerate() {
                        spans.insert(0, Span::raw(""));
                        self.picture_row(if row == 0 { first } else { rest }, spans, src);
                    }
                }
                Block::Table(rows) => {
                    // What the window has past the text's column is the table's to use.
                    let wide = room + (self.wide - self.width);
                    self.rows(table(rows, room, wide), first, rest);
                }
                Block::Rule => {
                    let rule = Span::styled("─".repeat(room.min(24)), theme::faint());
                    self.rows(
                        Wrapped {
                            rows: vec![vec![rule]],
                            links: Vec::new(),
                        },
                        first,
                        rest,
                    );
                }
            }
        }
    }
}

fn style_of(inline: &Inline, base: Style) -> Style {
    let mut style = base;
    if inline.style.bold {
        style = style.add_modifier(Modifier::BOLD);
    }
    if inline.style.italic {
        style = style.add_modifier(Modifier::ITALIC);
    }
    if inline.style.strike {
        style = style.add_modifier(Modifier::CROSSED_OUT);
    }
    if inline.style.code {
        style = style.fg(theme::CODE);
    }
    if inline.style.math {
        style = style.fg(theme::MATH);
    }
    if inline.link.is_some() {
        style = style.fg(theme::LINK).add_modifier(Modifier::UNDERLINED);
    }
    if inline.note.is_some() {
        style = style.fg(theme::ACCENT);
    }
    style
}

/// A piece of a word: its text, its style, and the link or footnote's mark it's part of.
type Piece = (String, Style, Option<Target>);

/// A word: its pieces, and the style of the space before it if there was one. A piece's style
/// changes mid-word where a link ends against a full stop.
enum Token {
    Word(Vec<Piece>, Option<Style>),
    Break,
}

fn tokens(inlines: &[Inline], base: Style) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word: Vec<Piece> = Vec::new();
    let mut before = None;
    for inline in inlines {
        if inline.text == "\n" {
            if !word.is_empty() {
                tokens.push(Token::Word(std::mem::take(&mut word), before.take()));
            }
            tokens.push(Token::Break);
            before = None;
            continue;
        }
        let style = style_of(inline, base);
        for (index, part) in inline.text.split(' ').enumerate() {
            if index > 0 {
                if !word.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut word), before.take()));
                }
                before = Some(style);
            }
            if !part.is_empty() {
                let target = inline
                    .note
                    .map(Target::Note)
                    .or(inline.link.map(Target::Link));
                word.push((part.to_string(), style, target));
            }
        }
    }
    if !word.is_empty() {
        tokens.push(Token::Word(word, before));
    }
    tokens
}

/// Wrapped text: its rows, and where each link is, as a row, its columns there, and the link.
pub struct Wrapped {
    pub rows: Vec<Spans>,
    pub links: Vec<(usize, Range<usize>, Target)>,
}

impl Wrapped {
    /// Notes that columns of a row are part of a link, joining them to the stretch before when
    /// that is the same link with at most a space between.
    fn mark(&mut self, row: usize, columns: Range<usize>, link: Option<&Target>) {
        let Some(link) = link else { return };
        match self.links.last_mut() {
            Some((last_row, last, last_link))
                if *last_row == row && last_link == link && last.end + 1 >= columns.start =>
            {
                last.end = columns.end;
            }
            _ => self.links.push((row, columns, link.clone())),
        }
    }
}

/// Wraps runs of text at words. A word wider than the line is cut where the line ends.
pub fn wrap(inlines: &[Inline], width: usize, base: Style) -> Vec<Spans> {
    wrap_marked(inlines, width, base).rows
}

/// Wraps runs of text at words, and says where the links ended up.
pub fn wrap_marked(inlines: &[Inline], width: usize, base: Style) -> Wrapped {
    let mut wrapped = Wrapped {
        rows: Vec::new(),
        links: Vec::new(),
    };
    let mut line: Spans = Vec::new();
    let mut used = 0;
    for token in tokens(inlines, base) {
        let (pieces, before) = match token {
            Token::Break => {
                wrapped.rows.push(std::mem::take(&mut line));
                used = 0;
                continue;
            }
            Token::Word(pieces, before) => (pieces, before),
        };
        let word: usize = pieces.iter().map(|(text, ..)| text.width()).sum();
        let space = usize::from(used > 0 && before.is_some());
        if used > 0 && used + space + word > width {
            wrapped.rows.push(std::mem::take(&mut line));
            used = 0;
        } else if space == 1 {
            // A space between two words of one link is underlined with them.
            let style = before.filter(|style| *style == pieces[0].1).unwrap_or(base);
            line.push(Span::styled(" ", style));
            used += 1;
        }
        for (text, style, link) in pieces {
            if word <= width {
                let wide = text.width();
                wrapped.mark(wrapped.rows.len(), used..used + wide, link.as_ref());
                used += wide;
                line.push(Span::styled(text, style));
                continue;
            }
            // A word wider than the line, cut where each line ends.
            let mut piece = String::new();
            let mut start = used;
            for character in text.chars() {
                let wide = character.width().unwrap_or(0);
                if used + wide > width && used > 0 {
                    wrapped.mark(wrapped.rows.len(), start..used, link.as_ref());
                    line.push(Span::styled(std::mem::take(&mut piece), style));
                    wrapped.rows.push(std::mem::take(&mut line));
                    used = 0;
                    start = 0;
                }
                piece.push(character);
                used += wide;
            }
            wrapped.mark(wrapped.rows.len(), start..used, link.as_ref());
            line.push(Span::styled(piece, style));
        }
    }
    if !line.is_empty() {
        wrapped.rows.push(line);
    }
    wrapped
}

/// Text cut to a width, with `…` where it was cut, and padded to it.
pub(crate) fn fit(text: &str, width: usize) -> String {
    let mut fitted = String::new();
    let mut used = 0;
    if text.width() > width {
        for character in text.chars() {
            let wide = character.width().unwrap_or(0);
            if used + wide + 1 > width {
                break;
            }
            fitted.push(character);
            used += wide;
        }
        if width > 0 {
            fitted.truncate(fitted.trim_end().len());
            used = fitted.width();
            fitted.push('…');
            used += 1;
        }
    } else {
        fitted.push_str(text);
        used = text.width();
    }
    fitted.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    fitted
}

/// A table's rows, each cell wrapped to its column. One that fits the text's width is set in
/// it. One that doesn't has `wide`, the window to its edge. One too wide even for that, with
/// columns that would be narrower than their words, is set as a list: each row as its cells
/// one under another, each after its column's heading.
fn table(rows: &[Vec<Vec<Inline>>], width: usize, wide: usize) -> Wrapped {
    const GAP: &str = " │ ";
    /// The longest word a column is made narrower than only when nothing else will do.
    const WORD: usize = 16;
    let mut laid = Wrapped {
        rows: Vec::new(),
        links: Vec::new(),
    };
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return laid;
    }
    let text = |cell: &[Inline]| {
        cell.iter()
            .map(|inline| &inline.text[..])
            .collect::<String>()
    };
    let (mut widths, mut least) = (vec![0; columns], vec![1; columns]);
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            let text = text(cell);
            widths[column] = widths[column].max(text.width());
            let word = text.split_whitespace().map(|word| word.width()).max();
            least[column] = least[column].max(word.unwrap_or(0).min(WORD));
        }
    }
    let gaps = GAP.width() * (columns - 1);
    let room = match widths.iter().sum::<usize>() + gaps <= width {
        true => width,
        false => wide,
    };
    let room = room.saturating_sub(gaps).max(columns);
    if least.iter().sum::<usize>() > room && rows.len() > 1 && columns > 1 {
        return records(rows, width);
    }
    // The widest column gives way first, until they fit. Its cells then go onto more lines.
    while widths.iter().sum::<usize>() > room {
        let widest = (0..columns)
            .max_by_key(|&column| widths[column])
            .expect("a column");
        if widths[widest] <= 1 {
            break;
        }
        widths[widest] -= 1;
    }
    for (index, row) in rows.iter().enumerate() {
        let style = if index == 0 {
            theme::bold()
        } else {
            Style::new()
        };
        // Each cell wrapped to its column, and the row as tall as its tallest cell.
        let empty = Vec::new();
        let mut cells: Vec<Wrapped> = widths
            .iter()
            .enumerate()
            .map(|(column, &wide)| {
                wrap_marked(row.get(column).unwrap_or(&empty), wide.max(1), style)
            })
            .collect();
        let tall = cells
            .iter()
            .map(|cell| cell.rows.len())
            .max()
            .unwrap_or(1)
            .max(1);
        let from = laid.rows.len();
        for line in 0..tall {
            let mut spans = Vec::new();
            for (column, &wide) in widths.iter().enumerate() {
                if column > 0 {
                    spans.push(Span::styled(GAP, theme::faint()));
                }
                let cell = cells[column].rows.get_mut(line).map(std::mem::take);
                let cell = cell.unwrap_or_default();
                let used = width_of(&cell);
                spans.extend(cell);
                spans.push(Span::raw(" ".repeat(wide.saturating_sub(used))));
            }
            laid.rows.push(spans);
        }
        // Where each cell's links are, counted from the table's left edge.
        let mut left = 0;
        for (column, cell) in cells.into_iter().enumerate() {
            for (line, across, target) in cell.links {
                laid.links
                    .push((from + line, across.start + left..across.end + left, target));
            }
            left += widths[column] + GAP.width();
        }
        if (index == 0 && rows.len() > 1) || (tall > 1 && index + 1 < rows.len()) {
            // Under the heading, and between rows when a row is more than a line.
            let rule: Vec<String> = widths.iter().map(|&wide| "─".repeat(wide)).collect();
            laid.rows
                .push(vec![Span::styled(rule.join("─┼─"), theme::faint())]);
        }
    }
    laid
}

/// A table as a list, for one with more columns than there's room for: each row after the
/// first as its cells one under another, each after what the first row calls its column.
fn records(rows: &[Vec<Vec<Inline>>], width: usize) -> Wrapped {
    let mut laid = Wrapped {
        rows: Vec::new(),
        links: Vec::new(),
    };
    let plain = |text: String, bold: bool| Inline {
        text,
        style: vr_core::doc::Style {
            bold,
            ..Default::default()
        },
        link: None,
        note: None,
    };
    let headings = &rows[0];
    for (index, row) in rows.iter().enumerate().skip(1) {
        if index > 1 {
            laid.rows.push(vec![Span::styled(
                "─".repeat(width.min(24)),
                theme::faint(),
            )]);
        }
        for (column, cell) in row.iter().enumerate().filter(|(_, cell)| !cell.is_empty()) {
            let heading: String = headings
                .get(column)
                .map(|heading| heading.iter().map(|inline| &inline.text[..]).collect())
                .unwrap_or_default();
            let mut runs = Vec::new();
            if !heading.trim().is_empty() {
                runs.push(plain(heading.trim().to_string(), true));
                runs.push(plain(": ".to_string(), false));
            }
            runs.extend(cell.iter().cloned());
            let wrapped = wrap_marked(&runs, width, Style::new());
            let from = laid.rows.len();
            laid.rows.extend(wrapped.rows);
            let links = wrapped.links.into_iter();
            laid.links
                .extend(links.map(|(line, across, target)| (from + line, across, target)));
        }
    }
    laid
}

#[cfg(test)]
mod tests {
    use super::*;
    use vr_core::doc;

    fn text(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    fn laid_out(html: &str, width: usize) -> Vec<String> {
        text(&lay_out(&doc::parse(html, None), width, &Pictures::new()).lines)
    }

    #[test]
    fn wraps_at_words_and_keeps_a_full_stop_with_its_link() {
        let lines = laid_out("<p>aaaa bbbb <a href='x'>cccc dddd</a>. eeee</p>", 20);
        assert_eq!(lines, ["aaaa bbbb cccc dddd.", "eeee"]);
    }

    #[test]
    fn a_long_word_is_cut() {
        assert_eq!(
            laid_out("<p>ab abcdefghijklmnopqrstuvwxyz</p>", 20),
            ["ab", "abcdefghijklmnopqrst", "uvwxyz"]
        );
    }

    #[test]
    fn quotes_and_lists_hang() {
        let lines = laid_out(
            "<blockquote><p>one two three four five six</p><p>seven</p></blockquote>\
             <ol><li>first item wraps round here</li><li>second<ul><li>inner</li></ul></li></ol>",
            20,
        );
        assert_eq!(
            lines,
            [
                "│ one two three four",
                "│ five six",
                "│",
                "│ seven",
                "",
                "1. first item wraps",
                "   round here",
                "2. second",
                "   • inner",
            ]
        );
    }

    #[test]
    fn a_table_fits_its_width() {
        let lines = laid_out(
            "<table><tr><th>Name</th><th>Note</th></tr><tr><td>a</td><td>a long note that is cut</td></tr></table>",
            20,
        );
        assert_eq!(
            lines,
            [
                "Name │ Note         ",
                "─────┼──────────────",
                "a    │ a long note  ",
                "     │ that is cut  ",
            ]
        );
    }

    #[test]
    fn a_table_too_wide_for_the_text_takes_the_window_and_then_becomes_a_list() {
        let html = "<table><tr><th>Name</th><th>What it does</th><th>Since</th></tr>\
            <tr><td><a href='https://a.example/'>alpha</a></td><td>the first of them</td><td>2019</td></tr>\
            <tr><td>beta</td><td>the <b>second</b></td><td>2021</td></tr></table>";
        let doc = doc::parse(html, None);
        let lay =
            |width, wide| lay_out_wide(&doc, (width, wide), &Pictures::new(), &HashSet::new());
        // With the window's room it's set whole, though the text's column is narrower.
        let wide = lay(24, 40);
        assert_eq!(
            text(&wide.lines),
            [
                "Name  │ What it does      │ Since",
                "──────┼───────────────────┼──────",
                "alpha │ the first of them │ 2019 ",
                "beta  │ the second        │ 2021 ",
            ]
        );
        // A link in a cell is a link still, where it is.
        assert_eq!(wide.marks.len(), 1);
        assert_eq!(
            (wide.marks[0].line, wide.marks[0].columns.clone()),
            (2, 0..5)
        );
        // Without it the columns would be narrower than their words, so each row is a list.
        let narrow = lay(20, 20);
        assert_eq!(
            text(&narrow.lines),
            [
                "Name: alpha",
                "What it does: the",
                "first of them",
                "Since: 2019",
                "────────────────────",
                "Name: beta",
                "What it does: the",
                "second",
                "Since: 2021",
            ]
        );
        assert_eq!(
            (narrow.marks[0].line, narrow.marks[0].columns.clone()),
            (0, 6..11)
        );
    }

    #[test]
    fn a_picture_that_has_arrived_takes_its_rows() {
        let html = "<p>before</p><img src='https://a.example/p.png' alt='A chart'><p>after</p>";
        let doc = doc::parse(html, None);
        let waiting = lay_out(&doc, 20, &Pictures::new());
        assert_eq!(
            text(&waiting.lines),
            ["before", "", "▣ A chart", "", "after"]
        );
        assert_eq!(waiting.starts, [0, 2, 4]);

        let placed = Placed {
            id: 9,
            columns: 4,
            rows: 2,
        };
        let pictures = Pictures::from([("https://a.example/p.png".to_string(), placed)]);
        let laid = lay_out(&doc, 20, &pictures);
        assert_eq!(laid.starts, [0, 2, 5]);
        let row = &laid.lines[3];
        // In the middle of the column, and coloured with its id.
        assert_eq!(row.spans[0].content, " ".repeat(8));
        assert_eq!(row.spans[1].content, graphics::placeholder_row(1, 4));
        assert_eq!(row.spans[1].style.fg, Some(graphics::id_color(9)));
    }

    #[test]
    fn links_and_pictures_are_marked_where_they_land() {
        let html = "<blockquote><p>aaaa <a href='https://x.example/'>bbbb cccc dddd</a>. \
                    <a href='https://y.example/'>eeee</a></p></blockquote>\
                    <img src='https://a.example/p.png' alt='A chart'>";
        let laid = lay_out(&doc::parse(html, None), 20, &Pictures::new());
        assert_eq!(
            text(&laid.lines),
            ["│ aaaa bbbb cccc", "│ dddd. eeee", "", "▣ A chart"]
        );
        let link = |line, columns, link| Mark {
            line,
            columns,
            target: Target::Link(link),
        };
        assert_eq!(
            laid.marks,
            [
                link(0, 7..16, 0),
                link(1, 2..6, 0),
                link(1, 8..12, 1),
                Mark {
                    line: 3,
                    columns: 0..9,
                    target: Target::Picture("https://a.example/p.png".into()),
                },
            ]
        );
    }

    #[test]
    fn code_is_coloured_by_what_its_words_are() {
        let html = "<pre><span class=\"k\">let</span> x = <span class=\"s\">\"a long string\"</span>;</pre>";
        let laid = lay_out(&doc::parse(html, None), 20, &Pictures::new());
        assert_eq!(text(&laid.lines), ["  let x = \"a long ", "  ↪ string\";"]);
        let colours = |line: &Line| -> Vec<(String, Option<ratatui::style::Color>)> {
            let spans = line
                .spans
                .iter()
                .filter(|span| !span.content.trim().is_empty());
            spans
                .map(|span| (span.content.to_string(), span.style.fg))
                .collect()
        };
        assert_eq!(
            colours(&laid.lines[0]),
            [
                ("let".to_string(), Some(theme::MAUVE)),
                (" x = ".to_string(), Some(theme::TEXT)),
                ("\"a long ".to_string(), Some(theme::GREEN)),
            ]
        );
        // The string goes on in its colour on the line under.
        assert_eq!(
            colours(&laid.lines[1])[1..],
            [
                ("string\"".to_string(), Some(theme::GREEN)),
                (";".to_string(), Some(theme::TEXT))
            ]
        );
        // A block nothing is said of is all code's one colour.
        let laid = lay_out(&doc::parse("<pre>x = 1</pre>", None), 20, &Pictures::new());
        assert_eq!(
            colours(&laid.lines[0]),
            [("x = 1".to_string(), Some(theme::CODE))]
        );
    }

    #[test]
    fn a_box_is_shut_until_it_is_opened() {
        let html = "<details><summary>Proof</summary><p>It follows.</p>\
                    <details><summary>Inner</summary><p>Deep.</p></details></details>\
                    <details><summary>Other</summary><p>Else.</p></details>";
        let doc = doc::parse(html, None);
        let shut = lay_out(&doc, 30, &Pictures::new());
        assert_eq!(text(&shut.lines), ["▸ Proof", "", "▸ Other"]);
        // The third box is the third whether or not the first is open.
        let numbers: Vec<&Target> = shut.marks.iter().map(|mark| &mark.target).collect();
        assert_eq!(numbers, [&Target::Details(0), &Target::Details(2)]);
        let open = lay_out_with(&doc, 30, &Pictures::new(), &HashSet::from([0, 2]));
        assert_eq!(
            text(&open.lines),
            [
                "▾ Proof",
                "│ It follows.",
                "│",
                "│ ▸ Inner",
                "",
                "▾ Other",
                "│ Else."
            ]
        );
    }

    #[test]
    fn long_code_goes_on_under_itself_and_cells_wrap() {
        let html = "<pre>let a_long_name = another_long_name + 1;\nshort</pre>";
        let laid = lay_out(&doc::parse(html, None), 24, &Pictures::new());
        assert_eq!(
            text(&laid.lines),
            [
                "  let a_long_name = an",
                "  ↪ other_long_name + 1;",
                "  short"
            ]
        );
        let html = "<table><tr><th>Name</th><th>What it is</th></tr>\
                    <tr><td>Alpha</td><td>The first letter of the Greek alphabet</td></tr>\
                    <tr><td>Beta</td><td>The second</td></tr></table>";
        let laid = lay_out(&doc::parse(html, None), 24, &Pictures::new());
        assert_eq!(
            text(&laid.lines),
            [
                "Name  │ What it is      ",
                "──────┼─────────────────",
                "Alpha │ The first letter",
                "      │ of the Greek    ",
                "      │ alphabet        ",
                "──────┼─────────────────",
                "Beta  │ The second      ",
            ]
        );
    }

    #[test]
    fn a_line_break_starts_a_line() {
        assert_eq!(
            laid_out("<p>one<br>two three</p>", 20),
            ["one", "two three"]
        );
    }
}

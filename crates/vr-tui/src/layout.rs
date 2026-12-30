//! A post's blocks as lines of a given width: paragraphs wrapped at words, quotes behind a bar,
//! lists hung from their markers, code and tables kept on their own lines.

use std::collections::HashMap;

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

/// A post laid out: its lines, and the line each of its top-level blocks starts at.
pub struct Laid {
    pub lines: Vec<Line<'static>>,
    pub starts: Vec<usize>,
}

pub fn lay_out(doc: &Doc, width: usize, pictures: &Pictures) -> Laid {
    let mut lines = Vec::new();
    let mut starts = Vec::new();
    for block in &doc.blocks {
        if !lines.is_empty() {
            lines.push(Line::raw(""));
        }
        starts.push(lines.len());
        let one = std::slice::from_ref(block);
        blocks(&mut lines, one, &[], &[], width.max(20), false, pictures);
    }
    Laid { lines, starts }
}

fn width_of(spans: &[Span]) -> usize {
    spans.iter().map(|span| span.content.width()).sum()
}

fn prefixed(prefix: &[Span<'static>], rest: Spans) -> Line<'static> {
    Line::from(prefix.iter().cloned().chain(rest).collect::<Spans>())
}

/// Lays out blocks one under another, a blank line between. The first line of the first block
/// goes after `first`, every other line after `rest`: a list item's marker and its indent.
fn blocks(
    lines: &mut Vec<Line<'static>>,
    all: &[Block],
    first: &[Span<'static>],
    rest: &[Span<'static>],
    width: usize,
    in_item: bool,
    pictures: &Pictures,
) {
    for (index, block) in all.iter().enumerate() {
        let first = if index == 0 { first } else { rest };
        // A list inside an item sits tight under the line that introduces it.
        let tight = in_item && matches!(block, Block::List { .. });
        if index > 0 && !tight {
            let mut blank = prefixed(rest, vec![]);
            trim_end(&mut blank);
            lines.push(blank);
        }
        let room = width.saturating_sub(width_of(rest)).max(8);
        match block {
            Block::Paragraph(inlines) => {
                for (row, spans) in wrap(inlines, room, Style::new()).into_iter().enumerate() {
                    lines.push(prefixed(if row == 0 { first } else { rest }, spans));
                }
            }
            Block::Heading { level, inlines } => {
                let style = if *level <= 2 {
                    theme::heading()
                } else {
                    theme::bold()
                };
                for (row, spans) in wrap(inlines, room, style).into_iter().enumerate() {
                    lines.push(prefixed(if row == 0 { first } else { rest }, spans));
                }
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
                blocks(
                    lines,
                    inner,
                    &with_bar(first),
                    &with_bar(rest),
                    width,
                    false,
                    pictures,
                );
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
                    blocks(lines, item, &item_first, &item_rest, width, true, pictures);
                }
            }
            Block::Code(code) => {
                for (row, text) in code.lines().enumerate() {
                    let text = text.replace('\t', "    ");
                    let span = Span::styled(format!("  {text}"), Style::new().fg(theme::CODE));
                    lines.push(prefixed(if row == 0 { first } else { rest }, vec![span]));
                }
            }
            Block::Image { src, .. } if pictures.contains_key(src) => {
                let placed = pictures[src];
                let columns = placed.columns.min(room);
                let style = Style::new().fg(graphics::id_color(placed.id));
                for row in 0..placed.rows {
                    let spans = vec![
                        Span::raw(" ".repeat((room - columns) / 2)),
                        Span::styled(graphics::placeholder_row(row, columns), style),
                    ];
                    lines.push(prefixed(if row == 0 { first } else { rest }, spans));
                }
            }
            Block::Image { alt, .. } => {
                let label = if alt.is_empty() {
                    "▣ image".to_string()
                } else {
                    format!("▣ {alt}")
                };
                let inline = Inline {
                    text: label,
                    style: Default::default(),
                    link: None,
                };
                for (row, spans) in wrap(&[inline], room, theme::faint())
                    .into_iter()
                    .enumerate()
                {
                    lines.push(prefixed(if row == 0 { first } else { rest }, spans));
                }
            }
            Block::Table(rows) => {
                for (row, spans) in table(rows, room).into_iter().enumerate() {
                    lines.push(prefixed(if row == 0 { first } else { rest }, spans));
                }
            }
            Block::Rule => {
                let rule = Span::styled("─".repeat(room.min(24)), theme::faint());
                lines.push(prefixed(first, vec![rule]));
            }
        }
    }
}

/// Takes the white space off a line's end, so a quote's blank line is its bar alone.
fn trim_end(line: &mut Line<'static>) {
    if let Some(last) = line.spans.last_mut() {
        last.content = last.content.trim_end().to_string().into();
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
    if inline.link.is_some() {
        style = style.fg(theme::LINK).add_modifier(Modifier::UNDERLINED);
    }
    style
}

/// A word: its pieces, each in its own style, and the style of the space before it if there was
/// one. A piece's style changes mid-word where a link ends against a full stop.
enum Token {
    Word(Vec<(String, Style)>, Option<Style>),
    Break,
}

fn tokens(inlines: &[Inline], base: Style) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word: Vec<(String, Style)> = Vec::new();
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
                word.push((part.to_string(), style));
            }
        }
    }
    if !word.is_empty() {
        tokens.push(Token::Word(word, before));
    }
    tokens
}

/// Wraps runs of text at words. A word wider than the line is cut where the line ends.
pub fn wrap(inlines: &[Inline], width: usize, base: Style) -> Vec<Spans> {
    let mut lines: Vec<Spans> = Vec::new();
    let mut line: Spans = Vec::new();
    let mut used = 0;
    for token in tokens(inlines, base) {
        let (pieces, before) = match token {
            Token::Break => {
                lines.push(std::mem::take(&mut line));
                used = 0;
                continue;
            }
            Token::Word(pieces, before) => (pieces, before),
        };
        let word: usize = pieces.iter().map(|(text, _)| text.width()).sum();
        let space = usize::from(used > 0 && before.is_some());
        if used > 0 && used + space + word > width {
            lines.push(std::mem::take(&mut line));
            used = 0;
        } else if space == 1 {
            // A space between two words of one link is underlined with them.
            let style = before.filter(|style| *style == pieces[0].1).unwrap_or(base);
            line.push(Span::styled(" ", style));
            used += 1;
        }
        if word <= width {
            used += word;
            line.extend(
                pieces
                    .into_iter()
                    .map(|(text, style)| Span::styled(text, style)),
            );
            continue;
        }
        for (text, style) in pieces {
            let mut piece = String::new();
            for character in text.chars() {
                let wide = character.width().unwrap_or(0);
                if used + wide > width && used > 0 {
                    line.push(Span::styled(std::mem::take(&mut piece), style));
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                piece.push(character);
                used += wide;
            }
            line.push(Span::styled(piece, style));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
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

/// A table as aligned columns, its first row bold over a rule. Columns share the width when the
/// cells don't fit, and a cell that still doesn't is cut.
fn table(rows: &[Vec<String>], width: usize) -> Vec<Spans> {
    const GAP: &str = " │ ";
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return Vec::new();
    }
    let mut widths = vec![0; columns];
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            widths[column] = widths[column].max(cell.width());
        }
    }
    let room = width
        .saturating_sub(GAP.width() * (columns - 1))
        .max(columns);
    // The widest column gives way first, until they fit.
    while widths.iter().sum::<usize>() > room {
        let widest = (0..columns)
            .max_by_key(|&column| widths[column])
            .expect("a column");
        if widths[widest] <= 1 {
            break;
        }
        widths[widest] -= 1;
    }
    let mut lines = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let style = if index == 0 {
            theme::bold()
        } else {
            Style::new()
        };
        let mut spans = Vec::new();
        for (column, &wide) in widths.iter().enumerate() {
            if column > 0 {
                spans.push(Span::styled(GAP, theme::faint()));
            }
            let cell = row.get(column).map_or("", String::as_str);
            spans.push(Span::styled(fit(cell, wide), style));
        }
        lines.push(spans);
        if index == 0 && rows.len() > 1 {
            let rule: Vec<String> = widths.iter().map(|&wide| "─".repeat(wide)).collect();
            lines.push(vec![Span::styled(rule.join("─┼─"), theme::faint())]);
        }
    }
    lines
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
                "a    │ a long note… "
            ]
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
    fn a_line_break_starts_a_line() {
        assert_eq!(
            laid_out("<p>one<br>two three</p>", 20),
            ["one", "two three"]
        );
    }
}

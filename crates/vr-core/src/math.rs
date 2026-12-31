//! Mathematics as text a terminal can show: TeX, which is what MathJax and KaTeX are written
//! in and what MathML carries beside itself, set in Unicode.
//!
//! In a line of text an equation is one line: `x_{n+1}` is `xₙ₊₁` and `\frac{a}{b}` is `a/b`.
//! Set apart it has room, and a fraction is stacked, a sum has its limits over and under it,
//! and a matrix is rows and columns. Nothing is measured but characters, so it's no
//! typesetter: it's what a careful person would type.

use unicode_width::UnicodeWidthStr;

/// An equation in a line of text, on one line.
pub fn inline(tex: &str) -> String {
    let mut parser = Parser::new(tex, true);
    let set = parser.rows(Grid::Aligned);
    tidy(&set.rows.join(" "))
}

/// An equation set apart, as the lines it takes.
pub fn display(tex: &str) -> Vec<String> {
    let mut parser = Parser::new(tex, false);
    let set = parser.rows(Grid::Aligned);
    let rows = set.rows.iter().map(|row| row.trim_end().to_string());
    let rows: Vec<String> = rows.collect();
    // The blank lines above and below go, and what the lines share of their indent.
    let first = rows.iter().position(|row| !row.is_empty()).unwrap_or(0);
    let last = rows
        .iter()
        .rposition(|row| !row.is_empty())
        .map_or(0, |at| at + 1);
    let rows = &rows[first.min(last)..last];
    let indent = |row: &String| row.len() - row.trim_start_matches(' ').len();
    let shared = rows.iter().filter(|row| !row.is_empty()).map(indent).min();
    let shared = shared.unwrap_or(0);
    rows.iter()
        .map(|row| row.get(shared..).unwrap_or("").to_string())
        .collect()
}

/// The text without its delimiters, and whether they say it's set apart: `\[…\]`, `$$…$$`
/// and an environment of its own are, `\(…\)` and `$…$` are not.
pub fn unwrapped(tex: &str) -> (&str, Option<bool>) {
    let tex = tex.trim();
    for (open, close, apart) in [
        ("\\[", "\\]", true),
        ("$$", "$$", true),
        ("\\(", "\\)", false),
        ("$", "$", false),
    ] {
        let inner = tex
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close));
        if let Some(inner) = inner {
            return (inner.trim(), Some(apart));
        }
    }
    // Wikipedia's pictures of equations say how they're set in their alternative text.
    if let Some(inner) = tex
        .strip_prefix("{\\displaystyle")
        .and_then(|rest| rest.strip_suffix('}'))
    {
        return (inner.trim(), None);
    }
    let apart = tex.starts_with("\\begin{").then_some(true);
    (tex, apart)
}

/// Whether what a picture of an equation holds, for those who can't see it, is the equation
/// as it was written: its classes say so, or it looks it.
pub fn looks_written(text: &str, classes: &str) -> bool {
    let named = ["math", "latex", "tex", "katex", "equation"];
    let said = named
        .iter()
        .any(|name| classes.to_lowercase().contains(name));
    !text.trim().is_empty() && (said || unwrapped(text).1.is_some() || text.contains('\\'))
}

/// A word with the signs TeX would take for its own made plain.
pub fn escaped(word: &str) -> String {
    let mut plain = String::new();
    for c in word.chars() {
        match c {
            '{' | '}' | '&' | '%' | '#' | '$' | '_' => {
                plain.push('\\');
                plain.push(c);
            }
            '\\' => plain.push_str("\\backslash "),
            '^' => plain.push_str("\\hat{}"),
            c => plain.push(c),
        }
    }
    plain
}

/// The first equation written in a text between the marks MathJax looks for: what's before
/// it, the equation with its marks, and what's after.
pub fn written_in(text: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    while let Some(at) = text[from..].find(['\\', '$']).map(|at| at + from) {
        let rest = &text[at..];
        let close = [("\\(", "\\)"), ("\\[", "\\]"), ("$$", "$$")]
            .iter()
            .find(|(open, _)| rest.starts_with(open))
            .and_then(|(open, close)| {
                let end = rest[open.len()..].find(close)? + open.len() + close.len();
                (end > open.len() + close.len()).then_some(end)
            })
            .or_else(|| dollars(rest));
        match close {
            Some(end) => return Some((&text[..at], &rest[..end], &rest[end..])),
            None => from = at + 1,
        }
    }
    None
}

/// Where an equation between single dollar signs ends, if `text` starts with one. A price
/// isn't one: the equation is hard against its signs, has no dollar in it, isn't followed by
/// a figure, and has in it something only mathematics has, or is a letter alone.
fn dollars(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('$')?;
    let end = inside.find('$')?;
    let (tex, after) = (&inside[..end], &inside[end + 1..]);
    let hard = !tex.is_empty()
        && !tex.starts_with(char::is_whitespace)
        && !tex.ends_with(char::is_whitespace);
    let figure = after.starts_with(|c: char| c.is_ascii_digit());
    let letter = tex.chars().count() == 1 && tex.chars().all(char::is_alphabetic);
    let mathematics = letter || tex.contains(['\\', '^', '_', '=']);
    (hard && !figure && mathematics && !tex.contains('\n')).then_some(end + 2)
}

/// One space where there were several, and none at the ends.
fn tidy(text: &str) -> String {
    text.split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Characters in rows, with the row that sits on the line of the text around it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Set {
    rows: Vec<String>,
    base: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Centre,
    Right,
}

fn padded(row: &str, width: usize, side: Side) -> String {
    let room = width.saturating_sub(row.width());
    let before = match side {
        Side::Left => 0,
        Side::Centre => room / 2,
        Side::Right => room,
    };
    format!("{}{row}{}", " ".repeat(before), " ".repeat(room - before))
}

impl Set {
    fn text(text: impl Into<String>) -> Self {
        Self {
            rows: vec![text.into()],
            base: 0,
        }
    }

    fn empty() -> Self {
        Self::text("")
    }

    fn width(&self) -> usize {
        self.rows.iter().map(|row| row.width()).max().unwrap_or(0)
    }

    fn is_flat(&self) -> bool {
        self.rows.len() == 1
    }

    fn is_empty(&self) -> bool {
        self.rows.iter().all(String::is_empty)
    }

    /// The one row, or all of them run together when there are several.
    fn flat(&self) -> String {
        match self.is_flat() {
            true => self.rows[0].clone(),
            false => tidy(&self.rows.join(" ")),
        }
    }

    /// This without the space at its right edge.
    fn trimmed(mut self) -> Set {
        loop {
            let width = self.width();
            let edge = |row: &String| row.width() == width;
            if width == 0
                || !self
                    .rows
                    .iter()
                    .filter(|row| edge(row))
                    .all(|row| row.ends_with(' '))
            {
                return self;
            }
            for row in self.rows.iter_mut().filter(|row| row.width() == width) {
                row.pop();
            }
        }
    }

    /// This with another to its right, their lines level.
    fn beside(mut self, other: Set) -> Set {
        if self.is_flat() && other.is_flat() {
            self.rows[0].push_str(&other.rows[0]);
            return self;
        }
        let above = self.base.max(other.base);
        let below = |set: &Set| set.rows.len() - set.base - 1;
        let under = below(&self).max(below(&other));
        let (left, right) = (self.width(), other.width());
        let row = |set: &Set, at: usize, width: usize| {
            let own = (at + set.base)
                .checked_sub(above)
                .and_then(|at| set.rows.get(at));
            padded(own.map_or("", |row| row.as_str()), width, Side::Left)
        };
        let rows = (0..above + 1 + under)
            .map(|at| format!("{}{}", row(&self, at, left), row(&other, at, right)))
            .collect();
        Set { rows, base: above }
    }

    /// Sets piled up, each in the middle of the widest, with the line of the text on one.
    fn piled(sets: Vec<Set>, on: usize, side: Side) -> Set {
        let width = sets.iter().map(Set::width).max().unwrap_or(0);
        let base = sets[..on].iter().map(|set| set.rows.len()).sum::<usize>() + sets[on].base;
        let rows = sets
            .iter()
            .flat_map(|set| set.rows.iter().map(|row| padded(row, width, side)))
            .collect();
        Set { rows, base }
    }

    /// A fraction: one over a rule over the other.
    fn over(self, under: Set) -> Set {
        let width = self.width().max(under.width()) + 2;
        let rule = Set::text("─".repeat(width));
        Set::piled(vec![self, rule, under], 1, Side::Centre)
    }

    /// This between brackets as tall as it is. `.` is TeX's bracket that isn't there.
    fn between(self, open: &str, close: &str) -> Set {
        let height = self.rows.len();
        let base = self.base;
        let side = |bracket: &str| Set {
            rows: tall(bracket, height, base),
            base,
        };
        side(open).beside(self).beside(side(close))
    }

    /// This with a box drawn round it.
    fn boxed(self) -> Set {
        let width = self.width();
        let mut rows = vec![format!("┌─{}─┐", "─".repeat(width))];
        rows.extend(
            self.rows
                .iter()
                .map(|row| format!("│ {} │", padded(row, width, Side::Left))),
        );
        rows.push(format!("└─{}─┘", "─".repeat(width)));
        Set {
            rows,
            base: self.base + 1,
        }
    }

    /// Cells in rows and columns, each column as wide as its widest cell.
    fn grid(cells: Vec<Vec<Set>>, kind: Grid) -> Set {
        let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..columns)
            .map(|column| {
                let cell = |row: &Vec<Set>| row.get(column).map_or(0, Set::width);
                cells.iter().map(cell).max().unwrap_or(0)
            })
            .collect();
        let mut rows = Vec::new();
        let mut bases = Vec::new();
        for row in &cells {
            let above = row.iter().map(|cell| cell.base).max().unwrap_or(0);
            let under = row
                .iter()
                .map(|cell| cell.rows.len() - cell.base - 1)
                .max()
                .unwrap_or(0);
            bases.push(rows.len() + above);
            for at in 0..above + 1 + under {
                let mut line = String::new();
                for (column, width) in widths.iter().enumerate() {
                    let cell = row.get(column);
                    let own = cell.and_then(|cell| {
                        (at + cell.base)
                            .checked_sub(above)
                            .and_then(|at| cell.rows.get(at))
                    });
                    if column > 0 {
                        line.push_str(kind.gap());
                    }
                    line.push_str(&padded(
                        own.map_or("", |row| row.as_str()),
                        *width,
                        kind.side(column),
                    ));
                }
                rows.push(line);
            }
            // Tall rows are told apart by a line left empty between them.
            if above + under > 0 && kind != Grid::Aligned {
                rows.push(String::new());
            }
        }
        while rows.len() > 1 && rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        if rows.is_empty() {
            return Set::empty();
        }
        // One row sits on the line. Several are centred on it.
        let base = match bases.len() {
            1 => bases[0],
            _ => (rows.len() - 1) / 2,
        };
        Set { rows, base }
    }
}

/// What rows and columns are for, which says how their cells sit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grid {
    /// Lines of an equation, lined up where each has its `&`.
    Aligned,
    Matrix,
    /// A choice of values, each with when it holds.
    Cases,
}

impl Grid {
    fn gap(self) -> &'static str {
        match self {
            Grid::Aligned => "",
            Grid::Matrix | Grid::Cases => "  ",
        }
    }

    fn side(self, column: usize) -> Side {
        match self {
            // What's before the first `&` ends at it, and what's after begins there.
            Grid::Aligned if column.is_multiple_of(2) => Side::Right,
            Grid::Aligned | Grid::Cases => Side::Left,
            Grid::Matrix => Side::Centre,
        }
    }
}

/// A bracket's rows when it stands beside something `height` rows tall.
fn tall(bracket: &str, height: usize, base: usize) -> Vec<String> {
    if bracket.is_empty() || bracket == "." {
        return vec![String::new(); height];
    }
    if height == 1 {
        return vec![bracket.to_string()];
    }
    // Top, middle, bottom, and what fills between them.
    let (top, middle, bottom, fill) = match bracket {
        "(" => ("⎛", "⎜", "⎝", "⎜"),
        ")" => ("⎞", "⎟", "⎠", "⎟"),
        "[" => ("⎡", "⎢", "⎣", "⎢"),
        "]" => ("⎤", "⎥", "⎦", "⎥"),
        "{" => ("⎧", "⎨", "⎩", "⎪"),
        "}" => ("⎫", "⎬", "⎭", "⎪"),
        "⌊" => ("⎢", "⎢", "⎣", "⎢"),
        "⌋" => ("⎥", "⎥", "⎦", "⎥"),
        "⌈" => ("⎡", "⎢", "⎢", "⎢"),
        "⌉" => ("⎤", "⎥", "⎥", "⎥"),
        "|" | "∣" => ("│", "│", "│", "│"),
        "‖" => ("║", "║", "║", "║"),
        // One with no tall form stands on the line alone.
        other => {
            let width = other.width();
            let row = |at: usize| match at == base {
                true => other.to_string(),
                false => " ".repeat(width),
            };
            return (0..height).map(row).collect();
        }
    };
    let curly = matches!(bracket, "{" | "}");
    (0..height)
        .map(|at| match at {
            0 => top,
            at if at == height - 1 => bottom,
            at if curly && at == (height - 1) / 2 => middle,
            _ => fill,
        })
        .map(str::to_string)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// `\name`, or `\` and one character that isn't a letter.
    Command(String),
    Open,
    Close,
    Raise,
    Lower,
    /// `&`, between the cells of a row.
    Cell,
    /// `\\`, between rows.
    Row,
    Space,
    Char(char),
}

fn tokens(tex: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = tex.chars().peekable();
    while let Some(c) = chars.next() {
        let token = match c {
            '\\' => match chars.peek().copied() {
                Some('\\') => {
                    chars.next();
                    Token::Row
                }
                Some(next) if next.is_ascii_alphabetic() => {
                    let mut name = String::new();
                    while let Some(letter) = chars.next_if(char::is_ascii_alphabetic) {
                        name.push(letter);
                    }
                    Token::Command(name)
                }
                Some(next) => {
                    chars.next();
                    Token::Command(next.to_string())
                }
                None => break,
            },
            '{' => Token::Open,
            '}' => Token::Close,
            '^' => Token::Raise,
            '_' => Token::Lower,
            '&' => Token::Cell,
            '~' => Token::Space,
            c if c.is_whitespace() => {
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
                Token::Space
            }
            c => Token::Char(c),
        };
        tokens.push(token);
    }
    tokens
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    /// Whether everything is kept to one line.
    linear: bool,
}

/// What ends the run of things being read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    /// `}`.
    Close,
    /// `\right`.
    Right,
    /// `\end`, `&` and `\\`: a cell of rows and columns.
    Cell,
}

impl Parser {
    fn new(tex: &str, linear: bool) -> Self {
        let (tex, _) = unwrapped(tex);
        Self {
            tokens: tokens(tex),
            at: 0,
            linear,
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += usize::from(token.is_some());
        token
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(&Token::Space) {
            self.at += 1;
        }
    }

    fn is_command(&self, name: &str) -> bool {
        matches!(self.peek(), Some(Token::Command(found)) if found == name)
    }

    /// Rows of cells up to `\end` or the end of everything, as a grid of the kind asked for.
    fn rows(&mut self, kind: Grid) -> Set {
        let mut cells: Vec<Vec<Set>> = vec![Vec::new()];
        loop {
            // A cell of a table is what's in it, without the space around it.
            if kind != Grid::Aligned {
                self.skip_spaces();
            }
            let cell = self.run(Until::Cell);
            // What's lined up at an `&` is a sign that brings its own room.
            let lined_up = self.peek() == Some(&Token::Cell);
            let cell = match kind {
                Grid::Aligned if !lined_up => cell,
                _ => cell.trimmed(),
            };
            cells.last_mut().expect("there is a row").push(cell);
            match self.peek() {
                // A `}` nothing opened is passed over.
                Some(Token::Cell | Token::Close) => self.at += 1,
                Some(Token::Row) => {
                    self.at += 1;
                    self.skip_length();
                    cells.push(Vec::new());
                }
                // As is a `\right` nothing opened.
                Some(Token::Command(name)) if name == "right" => {
                    self.at += 1;
                    self.delimiter();
                }
                _ => break,
            }
        }
        // A row with nothing in it, as after a last `\\`, isn't one.
        cells.retain(|row| row.iter().any(|cell| !cell.is_empty()));
        if self.linear {
            let row = |row: &Vec<Set>| {
                let cells: Vec<String> = row.iter().map(Set::flat).collect();
                tidy(&cells.join(if kind == Grid::Aligned { "" } else { " " }))
            };
            let rows: Vec<String> = cells.iter().map(row).collect();
            return Set::text(rows.join(if kind == Grid::Aligned { " " } else { "; " }));
        }
        Set::grid(cells, kind)
    }

    /// The space TeX lets a `\\` be followed by, as `[2pt]`.
    fn skip_length(&mut self) {
        if self.peek() != Some(&Token::Char('[')) {
            return;
        }
        let rest = &self.tokens[self.at..];
        let Some(end) = rest.iter().position(|token| *token == Token::Char(']')) else {
            return;
        };
        let inside: String = rest[1..end]
            .iter()
            .filter_map(|token| match token {
                Token::Char(c) => Some(*c),
                _ => None,
            })
            .collect();
        let unit = ["pt", "em", "ex", "mm", "cm", "in"];
        if unit.iter().any(|unit| inside.ends_with(unit)) {
            self.at += end + 1;
        }
    }

    /// Things one after another, until what ends them, which is left to be read.
    fn run(&mut self, until: Until) -> Set {
        let mut set = Set::empty();
        let mut spaced = false;
        loop {
            let was_spaced = std::mem::take(&mut spaced);
            match self.peek() {
                None => break,
                Some(Token::Close) if until != Until::Cell || self.at > 0 => break,
                Some(Token::Command(name)) if name == "right" || name == "end" => break,
                Some(Token::Cell | Token::Row) if until == Until::Cell => break,
                Some(Token::Cell | Token::Row) => {
                    // Outside rows and columns they only part things.
                    self.at += 1;
                    set = set.beside(Set::text(" "));
                }
                Some(Token::Space) => {
                    self.at += 1;
                    spaced = true;
                    if !was_spaced {
                        set = set.beside(Set::text(" "));
                    }
                }
                Some(_) => {
                    let mut thing = self.thing();
                    // A sign that parts what's beside it brings its own space.
                    let led = thing
                        .rows
                        .iter()
                        .all(|row| row.is_empty() || row.starts_with(' '));
                    if was_spaced && led {
                        for row in thing.rows.iter_mut().filter(|row| !row.is_empty()) {
                            row.remove(0);
                        }
                    }
                    spaced = thing.rows[thing.base].ends_with(' ');
                    set = set.beside(thing);
                }
            }
        }
        set
    }

    /// One thing with what's raised and lowered on it.
    fn thing(&mut self) -> Set {
        let limits = matches!(self.peek(), Some(Token::Command(name)) if has_limits(name));
        let mut body = match self.peek() {
            // Something raised or lowered on nothing.
            Some(Token::Raise | Token::Lower) => Set::empty(),
            _ => self.atom(),
        };
        let (mut raised, mut lowered) = (None, None);
        loop {
            match self.peek() {
                Some(Token::Raise) => {
                    self.at += 1;
                    raised = Some(self.script());
                }
                Some(Token::Lower) => {
                    self.at += 1;
                    lowered = Some(self.script());
                }
                Some(Token::Char('\'')) => {
                    self.at += 1;
                    body = body.beside(Set::text("′"));
                }
                Some(Token::Command(name)) if name == "limits" || name == "nolimits" => {
                    self.at += 1;
                }
                _ => break,
            }
        }
        if raised.is_none() && lowered.is_none() {
            return body;
        }
        // A sum set apart has its limits over and under it.
        if limits && !self.linear {
            let mut pile = Vec::new();
            let on = usize::from(raised.is_some());
            let close = |limit: String| Set::text(limit.replace(' ', ""));
            pile.extend(raised.map(close));
            pile.push(body);
            pile.extend(lowered.map(close));
            // With room either side, so the limits don't run into what's beside them.
            let pile = Set::piled(pile, on, Side::Centre);
            return Set::text(" ").beside(pile).beside(Set::text(" "));
        }
        let lowered = lowered.map(|text| script(&text, false));
        let raised = raised.map(|text| script(&text, true));
        if body.is_flat() {
            let both = format!(
                "{}{}",
                lowered.unwrap_or_default(),
                raised.unwrap_or_default()
            );
            return body.beside(Set::text(both));
        }
        // On something tall, one goes at its top and the other at its foot.
        let height = body.rows.len();
        let mut rows = vec![String::new(); height];
        rows[0] = raised.unwrap_or_default();
        rows[height - 1] = lowered.unwrap_or_default();
        let base = body.base;
        body.beside(Set { rows, base })
    }

    /// What's raised or lowered, on one line.
    fn script(&mut self) -> String {
        self.skip_spaces();
        let was = std::mem::replace(&mut self.linear, true);
        let text = self.atom().flat();
        self.linear = was;
        text
    }

    /// What a command takes: the next thing, on its own or between braces.
    fn argument(&mut self) -> Set {
        self.skip_spaces();
        self.atom()
    }

    fn flat_argument(&mut self) -> String {
        let was = std::mem::replace(&mut self.linear, true);
        let text = self.argument().flat();
        self.linear = was;
        text
    }

    /// What's between braces as it's written, for words that aren't mathematics.
    fn words(&mut self) -> String {
        self.skip_spaces();
        if self.peek() != Some(&Token::Open) {
            return self.atom().flat();
        }
        self.at += 1;
        let (mut text, mut depth) = (String::new(), 0);
        while let Some(token) = self.next() {
            match token {
                Token::Close if depth == 0 => break,
                Token::Close => depth -= 1,
                Token::Open => depth += 1,
                Token::Space | Token::Row => text.push(' '),
                Token::Char('$') => {}
                Token::Char(c) => text.push(c),
                Token::Raise => text.push('^'),
                Token::Lower => text.push('_'),
                Token::Cell => text.push('&'),
                Token::Command(name) => match symbol(&name) {
                    Some((sign, _)) => text.push_str(sign),
                    None if name.chars().all(|c| c.is_ascii_alphabetic()) => {}
                    None => text.push_str(&name),
                },
            }
        }
        text
    }

    /// A bracket after `\left` or `\right`.
    fn delimiter(&mut self) -> String {
        self.skip_spaces();
        match self.next() {
            Some(Token::Char(c)) => c.to_string(),
            Some(Token::Command(name)) => {
                symbol(&name).map_or(String::new(), |(sign, _)| sign.trim().to_string())
            }
            _ => String::new(),
        }
    }

    /// One thing: a character, what's between braces, or a command with what it takes.
    fn atom(&mut self) -> Set {
        let Some(token) = self.next() else {
            return Set::empty();
        };
        match token {
            Token::Open => {
                let inside = self.run(Until::Close);
                if self.peek() == Some(&Token::Close) {
                    self.at += 1;
                }
                inside
            }
            // An equals sign has room either side of it, however it was written.
            Token::Char('=') => Set::text(" = "),
            Token::Char(c) => Set::text(c),
            Token::Space | Token::Close | Token::Cell | Token::Row => Set::empty(),
            Token::Raise => Set::text("^"),
            Token::Lower => Set::text("_"),
            Token::Command(name) => self.command(&name),
        }
    }

    fn command(&mut self, name: &str) -> Set {
        if let Some((sign, _)) = symbol(name) {
            return Set::text(sign);
        }
        match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let before = self.at.checked_sub(2).and_then(|at| self.tokens.get(at));
                let before = before.is_some_and(|token| sticks(token, true));
                let (over, under) = (self.argument(), self.argument());
                if !self.linear {
                    return over.over(under);
                }
                // Written against what it multiplies, it's kept whole.
                let after = self.peek().is_some_and(|token| sticks(token, false));
                let fraction = format!("{}/{}", whole(&over.flat()), whole(&under.flat()));
                Set::text(match before || after {
                    true => format!("({fraction})"),
                    false => fraction,
                })
            }
            "binom" | "dbinom" | "tbinom" | "choose" => {
                let (over, under) = (self.argument(), self.argument());
                match self.linear {
                    true => Set::text(format!("C({}, {})", over.flat(), under.flat())),
                    false => Set::piled(vec![over, under], 0, Side::Centre).between("(", ")"),
                }
            }
            "sqrt" => {
                let mut root = "√".to_string();
                if self.peek() == Some(&Token::Char('[')) {
                    self.at += 1;
                    let mut index = String::new();
                    while let Some(token) = self.next() {
                        match token {
                            Token::Char(']') => break,
                            Token::Char(c) => index.push(c),
                            _ => {}
                        }
                    }
                    root = match index.as_str() {
                        "3" => "∛".to_string(),
                        "4" => "∜".to_string(),
                        _ => format!("{}√", script(&index, true).trim_start_matches('^')),
                    };
                }
                let under = self.argument();
                match under.is_flat() {
                    true => Set::text(format!("{root}{}", whole(&under.rows[0]))),
                    false => Set::text(root).beside(under.between("(", ")")),
                }
            }
            "left" => {
                let open = self.delimiter();
                self.skip_spaces();
                let inside = self.run(Until::Right).trimmed();
                let close = match self.is_command("right") {
                    true => {
                        self.at += 1;
                        self.delimiter()
                    }
                    false => String::new(),
                };
                inside.between(&open, &close)
            }
            "begin" => {
                let kind = self.words();
                let set = self.environment(kind.trim_end_matches('*'));
                if self.is_command("end") {
                    self.at += 1;
                    self.words();
                }
                set
            }
            "text" | "textrm" | "textnormal" | "textit" | "textsf" | "texttt" | "mbox" | "hbox"
            | "operatorname" | "mathop" => {
                if self.peek() == Some(&Token::Char('*')) {
                    self.at += 1;
                }
                Set::text(self.words())
            }
            "mathrm" | "mathit" | "mathsf" | "mathtt" | "mathnormal" | "boxed" | "mathstrut"
            | "textcolor" | "color" | "underbrace" | "overbrace" | "mathring" | "pmb"
            | "mathfrak" => {
                // A colour is named before what it colours.
                if matches!(name, "textcolor" | "color") {
                    self.words();
                }
                match name {
                    "boxed" if self.linear => self.argument(),
                    "boxed" => self.argument().trimmed().boxed(),
                    "color" | "mathstrut" => Set::empty(),
                    _ => self.argument(),
                }
            }
            "mathbb" | "mathbf" | "textbf" | "boldsymbol" | "bm" | "mathcal" | "mathscr" => {
                let inside = self.argument();
                match inside.is_flat() {
                    true => Set::text(lettered(&inside.rows[0], name)),
                    false => inside,
                }
            }
            "hat" | "widehat" | "bar" | "overline" | "tilde" | "widetilde" | "vec" | "dot"
            | "ddot" | "check" | "underline" | "overrightarrow" => {
                let inside = self.argument();
                match inside.is_flat() {
                    true => Set::text(accented(&inside.rows[0], name)),
                    false => inside,
                }
            }
            "not" => {
                let struck = self.argument().flat();
                Set::text(format!("{}\u{338}", struck.trim()))
            }
            "overset" | "stackrel" | "underset" => {
                let (small, body) = (self.flat_argument(), self.argument());
                body.beside(Set::text(script(&small, name != "underset")))
            }
            "pmod" => Set::text(format!(" (mod {})", self.flat_argument())),
            "tag" => Set::text(format!("    ({})", self.words())),
            "label" | "phantom" | "hphantom" | "vphantom" | "hspace" | "vspace" | "kern" => {
                self.words();
                Set::empty()
            }
            "quad" => Set::text("  "),
            "qquad" => Set::text("    "),
            "," | ":" | ";" | " " | ">" | "enspace" | "thinspace" | "space" => Set::text(" "),
            "!" | "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits"
            | "nolimits" | "nonumber" | "notag" | "hline" | "rm" | "bf" | "it" | "big" | "Big"
            | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl" | "biggr" | "Biggl"
            | "Biggr" | "bigm" | "Bigm" | "middle" | "allowbreak" | "relax" | "protect"
            | "negthinspace" | "small" | "large" | "normalsize" | "left." | "right" | "end" => {
                Set::empty()
            }
            // What follows a function's name is parted from it.
            name if FUNCTIONS.contains(&name) => {
                let parted = match self.peek() {
                    Some(Token::Char(c)) => c.is_alphanumeric(),
                    Some(Token::Command(next)) => !matches!(next.as_str(), "left" | "limits"),
                    Some(Token::Open) => true,
                    _ => false,
                };
                Set::text(format!("{name}{}", if parted { " " } else { "" }))
            }
            // One it doesn't know is shown as it's written.
            other => Set::text(format!("\\{other}")),
        }
    }

    /// What's between `\begin` and `\end`.
    fn environment(&mut self, kind: &str) -> Set {
        // The columns of a table are said before it.
        if matches!(
            kind,
            "array" | "alignedat" | "alignat" | "tabular" | "subarray"
        ) {
            self.skip_spaces();
            if self.peek() == Some(&Token::Open) {
                self.words();
            }
        }
        let brackets = match kind {
            "pmatrix" => Some(("(", ")")),
            "bmatrix" => Some(("[", "]")),
            "Bmatrix" => Some(("{", "}")),
            "vmatrix" => Some(("|", "|")),
            "Vmatrix" => Some(("‖", "‖")),
            "matrix" | "smallmatrix" | "array" | "subarray" => Some(("", "")),
            _ => None,
        };
        match (brackets, kind) {
            (Some((open, close)), _) => {
                let grid = self.rows(Grid::Matrix);
                match self.linear && !open.is_empty() {
                    true => Set::text(format!("{open}{}{close}", grid.flat())),
                    false => grid.between(open, close),
                }
            }
            (None, "cases" | "dcases" | "rcases") => {
                let grid = self.rows(Grid::Cases);
                match self.linear {
                    true => Set::text(format!("{{{}", grid.flat())),
                    false => grid.between("{", ""),
                }
            }
            (None, _) => self.rows(Grid::Aligned),
        }
    }
}

/// Something that's to stay whole when what's beside it is written against it: between
/// brackets unless it's one thing already.
fn whole(text: &str) -> String {
    let text = text.trim();
    let one = text.chars().all(|c| {
        c.is_alphanumeric()
            || script_letter(c)
            || matches!(c, '.' | '′' | '∞' | '\u{300}'..='\u{36f}' | '\u{20d0}'..='\u{20ff}')
    });
    let bracketed = text.starts_with('(') && text.ends_with(')') && {
        // The first bracket is shut by the last, and not before.
        let mut depth = 0;
        text.char_indices().all(|(at, c)| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth > 0 || at == text.len() - 1
        })
    };
    match one || bracketed {
        true => text.to_string(),
        false => format!("({text})"),
    }
}

/// Whether a token is written against a fraction beside it, with nothing between: a letter,
/// a number or a bracket, and not a sign or a space.
fn sticks(token: &Token, before: bool) -> bool {
    match token {
        Token::Char(c) => c.is_alphanumeric() || *c == if before { ')' } else { '(' },
        Token::Open => !before,
        Token::Close => before,
        Token::Command(name) => {
            symbol(name)
                .is_some_and(|(sign, parted)| !parted && sign.chars().all(char::is_alphanumeric))
                || (!before && matches!(name.as_str(), "frac" | "sqrt" | "left"))
        }
        _ => false,
    }
}

fn script_letter(c: char) -> bool {
    RAISED.iter().chain(LOWERED).any(|(_, small)| *small == c)
}

/// What's raised or lowered, in the small letters Unicode has for it when it has them all,
/// and otherwise after `^` or `_`.
fn script(text: &str, up: bool) -> String {
    let text: String = text.chars().filter(|c| *c != ' ').collect();
    // Marks that are written raised as they are.
    if up
        && !text.is_empty()
        && text
            .chars()
            .all(|c| matches!(c, '′' | '*' | '†' | '‡' | '°'))
    {
        return text;
    }
    let text = match (up, text.as_str()) {
        (true, "∘") => return "°".to_string(),
        (true, "⊤") => "T".to_string(),
        _ => text,
    };
    let table = if up { RAISED } else { LOWERED };
    let small = |c: char| {
        table
            .iter()
            .find(|(plain, _)| *plain == c)
            .map(|(_, small)| *small)
    };
    if let Some(small) = text.chars().map(small).collect::<Option<String>>() {
        return small;
    }
    let mark = if up { '^' } else { '_' };
    match text.chars().count() {
        0 => String::new(),
        1 => format!("{mark}{text}"),
        _ => format!("{mark}({text})"),
    }
}

const RAISED: &[(char, char)] = &[
    ('0', '⁰'),
    ('1', '¹'),
    ('2', '²'),
    ('3', '³'),
    ('4', '⁴'),
    ('5', '⁵'),
    ('6', '⁶'),
    ('7', '⁷'),
    ('8', '⁸'),
    ('9', '⁹'),
    ('+', '⁺'),
    ('-', '⁻'),
    ('−', '⁻'),
    ('=', '⁼'),
    ('(', '⁽'),
    (')', '⁾'),
    ('a', 'ᵃ'),
    ('b', 'ᵇ'),
    ('c', 'ᶜ'),
    ('d', 'ᵈ'),
    ('e', 'ᵉ'),
    ('f', 'ᶠ'),
    ('g', 'ᵍ'),
    ('h', 'ʰ'),
    ('i', 'ⁱ'),
    ('j', 'ʲ'),
    ('k', 'ᵏ'),
    ('l', 'ˡ'),
    ('m', 'ᵐ'),
    ('n', 'ⁿ'),
    ('o', 'ᵒ'),
    ('p', 'ᵖ'),
    ('r', 'ʳ'),
    ('s', 'ˢ'),
    ('t', 'ᵗ'),
    ('u', 'ᵘ'),
    ('v', 'ᵛ'),
    ('w', 'ʷ'),
    ('x', 'ˣ'),
    ('y', 'ʸ'),
    ('z', 'ᶻ'),
    ('A', 'ᴬ'),
    ('B', 'ᴮ'),
    ('D', 'ᴰ'),
    ('E', 'ᴱ'),
    ('G', 'ᴳ'),
    ('H', 'ᴴ'),
    ('I', 'ᴵ'),
    ('J', 'ᴶ'),
    ('K', 'ᴷ'),
    ('L', 'ᴸ'),
    ('M', 'ᴹ'),
    ('N', 'ᴺ'),
    ('O', 'ᴼ'),
    ('P', 'ᴾ'),
    ('R', 'ᴿ'),
    ('T', 'ᵀ'),
    ('U', 'ᵁ'),
    ('V', 'ⱽ'),
    ('W', 'ᵂ'),
    ('β', 'ᵝ'),
    ('γ', 'ᵞ'),
    ('δ', 'ᵟ'),
    ('θ', 'ᶿ'),
    ('φ', 'ᵠ'),
    ('χ', 'ᵡ'),
];

const LOWERED: &[(char, char)] = &[
    ('0', '₀'),
    ('1', '₁'),
    ('2', '₂'),
    ('3', '₃'),
    ('4', '₄'),
    ('5', '₅'),
    ('6', '₆'),
    ('7', '₇'),
    ('8', '₈'),
    ('9', '₉'),
    ('+', '₊'),
    ('-', '₋'),
    ('−', '₋'),
    ('=', '₌'),
    ('(', '₍'),
    (')', '₎'),
    ('a', 'ₐ'),
    ('e', 'ₑ'),
    ('h', 'ₕ'),
    ('i', 'ᵢ'),
    ('j', 'ⱼ'),
    ('k', 'ₖ'),
    ('l', 'ₗ'),
    ('m', 'ₘ'),
    ('n', 'ₙ'),
    ('o', 'ₒ'),
    ('p', 'ₚ'),
    ('r', 'ᵣ'),
    ('s', 'ₛ'),
    ('t', 'ₜ'),
    ('u', 'ᵤ'),
    ('v', 'ᵥ'),
    ('x', 'ₓ'),
    ('β', 'ᵦ'),
    ('γ', 'ᵧ'),
    ('ρ', 'ᵨ'),
    ('φ', 'ᵩ'),
    ('χ', 'ᵪ'),
];

/// Letters in another alphabet of mathematics: the hollow ones of `\mathbb`, bold, and script.
fn lettered(text: &str, how: &str) -> String {
    let letter = |c: char| -> char {
        let from = |start: u32, first: char| char::from_u32(start + (c as u32 - first as u32));
        let found = match how {
            "mathbb" => match c {
                'C' => Some('ℂ'),
                'H' => Some('ℍ'),
                'N' => Some('ℕ'),
                'P' => Some('ℙ'),
                'Q' => Some('ℚ'),
                'R' => Some('ℝ'),
                'Z' => Some('ℤ'),
                'A'..='Z' => from(0x1d538, 'A'),
                'a'..='z' => from(0x1d552, 'a'),
                '0'..='9' => from(0x1d7d8, '0'),
                _ => None,
            },
            "mathcal" | "mathscr" => match c {
                'B' => Some('ℬ'),
                'E' => Some('ℰ'),
                'F' => Some('ℱ'),
                'H' => Some('ℋ'),
                'I' => Some('ℐ'),
                'L' => Some('ℒ'),
                'M' => Some('ℳ'),
                'R' => Some('ℛ'),
                'A'..='Z' => from(0x1d49c, 'A'),
                _ => None,
            },
            _ => match c {
                'A'..='Z' => from(0x1d400, 'A'),
                'a'..='z' => from(0x1d41a, 'a'),
                '0'..='9' => from(0x1d7ce, '0'),
                _ => None,
            },
        };
        found.unwrap_or(c)
    };
    text.chars().map(letter).collect()
}

/// A mark over a letter, as the mark Unicode joins to the letter before it.
fn accented(text: &str, how: &str) -> String {
    let mark = match how {
        "hat" | "widehat" => '\u{302}',
        "bar" | "overline" => '\u{304}',
        "tilde" | "widetilde" => '\u{303}',
        "vec" | "overrightarrow" => '\u{20d7}',
        "dot" => '\u{307}',
        "ddot" => '\u{308}',
        "check" => '\u{30c}',
        _ => '\u{332}',
    };
    let text = text.trim();
    // A line goes over or under every letter, and any other mark on the last.
    let every = matches!(how, "bar" | "overline" | "underline");
    let last = text.chars().count().saturating_sub(1);
    let mut marked = String::new();
    for (at, c) in text.chars().enumerate() {
        marked.push(c);
        if (every || at == last) && c != ' ' {
            marked.push(mark);
        }
    }
    marked
}

/// Whether a sum-like sign has its limits over and under it when it's set apart.
fn has_limits(name: &str) -> bool {
    matches!(
        name,
        "sum"
            | "prod"
            | "coprod"
            | "bigcup"
            | "bigcap"
            | "bigoplus"
            | "bigotimes"
            | "bigvee"
            | "bigwedge"
            | "bigsqcup"
            | "lim"
            | "liminf"
            | "limsup"
            | "max"
            | "min"
            | "sup"
            | "inf"
            | "argmax"
            | "argmin"
    )
}

/// The functions written upright, by their names.
const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
    "coth", "log", "ln", "lg", "exp", "lim", "liminf", "limsup", "max", "min", "sup", "inf", "arg",
    "det", "dim", "ker", "gcd", "deg", "hom", "Pr", "argmax", "argmin",
];

/// A command that's one sign, and whether the sign is parted from what's beside it.
fn symbol(name: &str) -> Option<(&'static str, bool)> {
    let parted = |sign: &'static str| Some((sign, true));
    let sign = |sign: &'static str| Some((sign, false));
    match name {
        "alpha" => sign("α"),
        "beta" => sign("β"),
        "gamma" => sign("γ"),
        "delta" => sign("δ"),
        "epsilon" => sign("ϵ"),
        "varepsilon" => sign("ε"),
        "zeta" => sign("ζ"),
        "eta" => sign("η"),
        "theta" => sign("θ"),
        "vartheta" => sign("ϑ"),
        "iota" => sign("ι"),
        "kappa" => sign("κ"),
        "lambda" => sign("λ"),
        "mu" => sign("μ"),
        "nu" => sign("ν"),
        "xi" => sign("ξ"),
        "pi" => sign("π"),
        "varpi" => sign("ϖ"),
        "rho" => sign("ρ"),
        "varrho" => sign("ϱ"),
        "sigma" => sign("σ"),
        "varsigma" => sign("ς"),
        "tau" => sign("τ"),
        "upsilon" => sign("υ"),
        "phi" => sign("ϕ"),
        "varphi" => sign("φ"),
        "chi" => sign("χ"),
        "psi" => sign("ψ"),
        "omega" => sign("ω"),
        "Gamma" => sign("Γ"),
        "Delta" => sign("Δ"),
        "Theta" => sign("Θ"),
        "Lambda" => sign("Λ"),
        "Xi" => sign("Ξ"),
        "Pi" => sign("Π"),
        "Sigma" => sign("Σ"),
        "Upsilon" => sign("Υ"),
        "Phi" => sign("Φ"),
        "Psi" => sign("Ψ"),
        "Omega" => sign("Ω"),
        "in" => parted(" ∈ "),
        "notin" => parted(" ∉ "),
        "ni" => parted(" ∋ "),
        "leq" | "le" | "leqslant" => parted(" ≤ "),
        "geq" | "ge" | "geqslant" => parted(" ≥ "),
        "neq" | "ne" => parted(" ≠ "),
        "approx" => parted(" ≈ "),
        "equiv" => parted(" ≡ "),
        "sim" => parted(" ∼ "),
        "simeq" => parted(" ≃ "),
        "cong" => parted(" ≅ "),
        "propto" => parted(" ∝ "),
        "ll" => parted(" ≪ "),
        "gg" => parted(" ≫ "),
        "prec" => parted(" ≺ "),
        "succ" => parted(" ≻ "),
        "to" | "rightarrow" => parted(" → "),
        "leftarrow" | "gets" => parted(" ← "),
        "leftrightarrow" => parted(" ↔ "),
        "Rightarrow" | "implies" => parted(" ⇒ "),
        "Leftarrow" | "impliedby" => parted(" ⇐ "),
        "Leftrightarrow" | "iff" => parted(" ⇔ "),
        "longrightarrow" => parted(" ⟶ "),
        "longleftarrow" => parted(" ⟵ "),
        "Longrightarrow" => parted(" ⟹ "),
        "mapsto" => parted(" ↦ "),
        "hookrightarrow" => parted(" ↪ "),
        "uparrow" => sign("↑"),
        "downarrow" => sign("↓"),
        "subset" => parted(" ⊂ "),
        "subseteq" => parted(" ⊆ "),
        "supset" => parted(" ⊃ "),
        "supseteq" => parted(" ⊇ "),
        "mid" => parted(" ∣ "),
        "parallel" => parted(" ∥ "),
        "perp" => parted(" ⊥ "),
        "vdash" => parted(" ⊢ "),
        "models" => parted(" ⊨ "),
        "coloneqq" => parted(" ≔ "),
        "triangleq" => parted(" ≜ "),
        "land" | "wedge" => parted(" ∧ "),
        "lor" | "vee" => parted(" ∨ "),
        "cup" => parted(" ∪ "),
        "cap" => parted(" ∩ "),
        "setminus" => parted(" ∖ "),
        "times" => parted(" × "),
        "cdot" => parted(" · "),
        "div" => parted(" ÷ "),
        "pm" => parted(" ± "),
        "mp" => parted(" ∓ "),
        "oplus" => parted(" ⊕ "),
        "otimes" => parted(" ⊗ "),
        "odot" => parted(" ⊙ "),
        "circ" => sign("∘"),
        "ast" => sign("∗"),
        "star" => sign("⋆"),
        "bullet" => sign("•"),
        "bmod" => parted(" mod "),
        "infty" => sign("∞"),
        "partial" => sign("∂"),
        "nabla" => sign("∇"),
        "forall" => sign("∀"),
        "exists" => sign("∃"),
        "nexists" => sign("∄"),
        "emptyset" | "varnothing" => sign("∅"),
        "neg" | "lnot" => sign("¬"),
        "ldots" | "dots" | "dotsc" | "dotso" => sign("…"),
        "cdots" | "dotsb" | "dotsm" => sign("⋯"),
        "vdots" => sign("⋮"),
        "ddots" => sign("⋱"),
        "angle" => sign("∠"),
        "hbar" => sign("ℏ"),
        "ell" => sign("ℓ"),
        "Re" => sign("ℜ"),
        "Im" => sign("ℑ"),
        "aleph" => sign("ℵ"),
        "top" => sign("⊤"),
        "bot" => sign("⊥"),
        "langle" => sign("⟨"),
        "rangle" => sign("⟩"),
        "lfloor" => sign("⌊"),
        "rfloor" => sign("⌋"),
        "lceil" => sign("⌈"),
        "rceil" => sign("⌉"),
        "lvert" | "rvert" | "vert" => sign("|"),
        "lVert" | "rVert" | "Vert" | "|" => sign("‖"),
        "lbrace" | "{" => sign("{"),
        "rbrace" | "}" => sign("}"),
        "lbrack" => sign("["),
        "rbrack" => sign("]"),
        "backslash" => sign("\\"),
        "prime" => sign("′"),
        "dagger" => sign("†"),
        "ddagger" => sign("‡"),
        "degree" => sign("°"),
        "checkmark" => sign("✓"),
        "square" | "Box" => sign("□"),
        "blacksquare" | "qed" => sign("■"),
        "triangle" => sign("△"),
        "therefore" => sign("∴"),
        "because" => sign("∵"),
        "colon" => parted(": "),
        "sum" => sign("∑"),
        "prod" => sign("∏"),
        "coprod" => sign("∐"),
        "int" => sign("∫"),
        "iint" => sign("∬"),
        "iiint" => sign("∭"),
        "oint" => sign("∮"),
        "bigcup" => sign("⋃"),
        "bigcap" => sign("⋂"),
        "bigoplus" => sign("⨁"),
        "bigotimes" => sign("⨂"),
        "bigvee" => sign("⋁"),
        "bigwedge" => sign("⋀"),
        "bigsqcup" => sign("⨆"),
        "%" => sign("%"),
        "$" => sign("$"),
        "#" => sign("#"),
        "&" => sign("&"),
        "_" => sign("_"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_equation_in_a_line_is_one_line() {
        for (tex, set) in [
            ("N", "N"),
            ("x[n]", "x[n]"),
            ("x_{n+1} = x_n^2 + c", "xₙ₊₁ = xₙ² + c"),
            ("\\frac{a}{b}", "a/b"),
            ("\\frac{a+b}{2}", "(a+b)/2"),
            ("e^{-j\\omega n}", "e^(-jωn)"),
            ("\\omega_k=\\frac{2\\pi k}{N}", "ωₖ = (2π k)/N"),
            ("\\frac{1}{2}x + y\\frac{a}{b}", "(1/2)x + y(a/b)"),
            ("n\\in\\{0..N-1\\}", "n ∈ {0..N-1}"),
            ("\\sum_{n=0}^{N-1} x[n]", "∑ₙ₌₀ᴺ⁻¹ x[n]"),
            ("\\sqrt{2}", "√2"),
            ("\\sqrt{x^2+1}", "√(x²+1)"),
            ("\\sqrt[3]{x}", "∛x"),
            ("\\mathbb{R}^n", "ℝⁿ"),
            ("\\hat{x} \\cdot \\vec{v}", "x̂ · v⃗"),
            ("f\\colon A \\to B", "f: A → B"),
            ("\\sin\\theta + \\cos(x)", "sin θ + cos(x)"),
            ("a \\leq b \\text{ for all } b", "a ≤ b for all b"),
            ("\\left( \\frac{1}{2} \\right)^n", "(1/2)ⁿ"),
            ("90^\\circ", "90°"),
            ("A^T A^\\top f'", "Aᵀ Aᵀ f′"),
            ("x_N", "x_N"),
            (
                "\\begin{bmatrix} a & b \\\\ c & d \\end{bmatrix}",
                "[a b; c d]",
            ),
            ("\\(x\\)", "x"),
            ("$x$", "x"),
            ("\\unknown{x}", "\\unknownx"),
        ] {
            assert_eq!(inline(tex), set, "{tex}");
        }
    }

    #[test]
    fn an_equation_set_apart_has_room() {
        let lines = |tex: &str| display(tex).join("\n");
        assert_eq!(
            lines("\\[x[n]\\qquad n\\in\\{0..N-1\\}\\]"),
            "x[n]    n ∈ {0..N-1}"
        );
        assert_eq!(
            lines("X[k] = \\sum_{n=0}^{N-1} x[n] e^{-j\\frac{2\\pi}{N}kn}"),
            ["       N-1", "X[k] =  ∑  x[n] e^(-j(2π/N)kn)", "       n=0"].join("\n")
        );
        assert_eq!(
            lines("x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}"),
            [
                "     -b ± √(b² - 4ac)",
                "x = ──────────────────",
                "            2a"
            ]
            .join("\n")
        );
        assert_eq!(
            lines("\\left( \\frac{a}{b} \\right)^2"),
            ["⎛ a ⎞²", "⎜───⎟", "⎝ b ⎠"].join("\n")
        );
        assert_eq!(
            lines("A = \\begin{pmatrix} 1 & 0 \\\\ 0 & 1 \\end{pmatrix}"),
            ["A = ⎛1  0⎞", "    ⎝0  1⎠"].join("\n")
        );
        assert_eq!(
            lines("\\begin{aligned} a &= b + c \\\\ long &= d \\end{aligned}"),
            ["   a = b + c", "long = d"].join("\n")
        );
        assert_eq!(
            lines(
                "|x| = \\begin{cases} x & \\text{if } x \\geq 0 \\\\ -x & \\text{otherwise} \\end{cases}"
            ),
            ["|x| = ⎧x   if x ≥ 0", "      ⎩-x  otherwise"].join("\n")
        );
    }

    #[test]
    fn what_says_how_an_equation_is_set() {
        assert_eq!(unwrapped("\\[ a \\]"), ("a", Some(true)));
        assert_eq!(unwrapped("$$a$$"), ("a", Some(true)));
        assert_eq!(unwrapped("\\(a\\)"), ("a", Some(false)));
        assert_eq!(unwrapped("{\\displaystyle a}"), ("a", None));
        assert_eq!(unwrapped("a"), ("a", None));
    }
}

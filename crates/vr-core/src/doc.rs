//! A post's HTML as the few kinds of block a reader lays out. Text is kept as runs with a style
//! and perhaps a link, with white space already collapsed, so laying out is only wrapping.

use std::collections::HashMap;
use std::ops::Range;

use ego_tree::{NodeId, NodeRef};
use scraper::{Html, Node};
use url::Url;

use crate::math;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    /// Mathematics, set in a line of text.
    pub math: bool,
}

/// A run of text in one style. A run of `"\n"` alone is a line break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub style: Style,
    /// An index into [`Doc::links`].
    pub link: Option<usize>,
    /// An index into [`Doc::notes`], when the run is the mark of a footnote.
    pub note: Option<usize>,
}

/// A block of code, and what the page says its words are: the page's own highlighter has
/// already told keywords from strings, and left a class on each.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Code {
    pub text: String,
    /// The stretches of the text, in bytes and in order, that are something. The rest is plain.
    pub tokens: Vec<(Range<usize>, Token)>,
}

/// What a word of code is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Type,
    Function,
    Builtin,
    Property,
    String,
    Number,
    Constant,
    Comment,
    Preprocessor,
    Operator,
    Punctuation,
    Deleted,
    Inserted,
}

impl Token {
    /// What a class says its element holds, in the names Pygments, Chroma and Rouge share, and
    /// those of highlight.js and Prism.
    fn of_class(class: &str) -> Option<Token> {
        class.split_whitespace().find_map(|word| {
            let word = word.strip_prefix("hljs-").unwrap_or(word);
            Some(match word {
                "k" | "kd" | "kn" | "kp" | "kr" | "ow" | "nt" | "keyword" | "tag"
                | "selector-tag" => Token::Keyword,
                "kt" | "nc" | "nn" | "ne" | "type" | "class-name" | "class_" => Token::Type,
                "nf" | "fm" | "nd" | "function" | "function_" | "title" => Token::Function,
                "nb" | "bp" | "built_in" | "builtin" => Token::Builtin,
                "na" | "nl" | "attr" | "attr-name" | "attribute" | "property" => Token::Property,
                "s" | "s1" | "s2" | "sa" | "sb" | "sc" | "sd" | "se" | "sh" | "si" | "sr"
                | "ss" | "sx" | "dl" | "string" | "char" | "regex" | "regexp" | "attr-value" => {
                    Token::String
                }
                "m" | "mi" | "mf" | "mh" | "mo" | "mb" | "il" | "number" => Token::Number,
                "kc" | "no" | "literal" | "boolean" | "constant" | "symbol" => Token::Constant,
                "c" | "c1" | "cm" | "cs" | "ch" | "cpf" | "comment" | "prolog" | "doctag" => {
                    Token::Comment
                }
                "cp" | "meta" | "preprocessor" | "macro" => Token::Preprocessor,
                "o" | "operator" => Token::Operator,
                "p" | "gp" | "punctuation" => Token::Punctuation,
                "gd" | "deleted" | "deletion" => Token::Deleted,
                "gi" | "inserted" | "addition" => Token::Inserted,
                _ => return None,
            })
        })
    }
}

impl Code {
    /// The text of a `pre`, with what its elements' classes say of each piece.
    fn read(pre: NodeRef<Node>) -> Code {
        let (mut text, mut tokens) = (String::new(), Vec::new());
        for node in pre.descendants() {
            let Some(piece) = node.value().as_text() else {
                continue;
            };
            let start = text.len();
            text.push_str(piece);
            // The nearest element around it that names something, inside the block.
            let around = node.ancestors().take_while(|above| above.id() != pre.id());
            let token = around
                .filter_map(|above| above.value().as_element()?.attr("class"))
                .find_map(Token::of_class);
            if let Some(token) = token {
                tokens.push((start..text.len(), token));
            }
        }
        // The blank lines around it go, and what's left of each stretch is counted from there.
        let lead = text.len() - text.trim_start_matches('\n').len();
        let end = lead + text[lead..].trim_end().len();
        let tokens = tokens
            .into_iter()
            .map(|(range, token)| {
                (
                    range.start.clamp(lead, end) - lead..range.end.clamp(lead, end) - lead,
                    token,
                )
            })
            .filter(|(range, _)| !range.is_empty())
            .collect();
        let text = text[lead..end].to_string();
        Code { text, tokens }
    }
}

impl From<&str> for Code {
    fn from(text: &str) -> Self {
        Code {
            text: text.to_string(),
            tokens: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    Quote(Vec<Block>),
    List {
        ordered: bool,
        items: Vec<Vec<Block>>,
    },
    /// Preformatted text, with its line breaks.
    Code(Code),
    Image {
        src: String,
        alt: String,
    },
    /// Rows of cells, each cell the runs of its text.
    Table(Vec<Vec<Vec<Inline>>>),
    /// An equation set apart: the lines it takes, and the one line it is where they don't fit.
    Math {
        rows: Vec<String>,
        flat: String,
    },
    /// A box that opens: what it's called, and what's in it.
    Details {
        summary: Vec<Inline>,
        blocks: Vec<Block>,
    },
    Rule,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Where each link goes, in the order they appear, those of the notes among them.
    pub links: Vec<String>,
    /// The footnotes that are cited in the text, taken out of it: each is shown where it's
    /// cited. A note nothing cites stays in the blocks where the post has it.
    pub notes: Vec<Vec<Block>>,
}

/// Reads a post's HTML. `base` is the post's own address, which relative links are taken from.
pub fn parse(html: &str, base: Option<&str>) -> Doc {
    let tree = Html::parse_fragment(html);
    let cited = Cited::find(&tree);
    let mut reader = Reader {
        base: base.and_then(|base| Url::parse(base).ok()),
        links: Vec::new(),
        cited: &cited,
        in_note: false,
    };
    let mut flow = Flow::default();
    reader.walk(tree.tree.root(), &mut flow, Style::default(), None);
    flow.flush();
    let mut blocks = flow.blocks;
    reader.in_note = true;
    let notes: Vec<Vec<Block>> = cited
        .notes
        .iter()
        .filter_map(|&id| tree.tree.get(id))
        .map(|note| reader.inner(note, Style::default(), None))
        .collect();
    if !notes.is_empty() {
        // What's left of where the notes were: the rule over them, and their heading.
        while let Some(last) = blocks.last() {
            let heading = match last {
                Block::Heading { inlines, .. } => inlines.iter().map(|i| &i.text[..]).collect(),
                _ => String::new(),
            };
            let left_over = *last == Block::Rule
                || matches!(heading.to_lowercase().as_str(), "footnotes" | "notes");
            if !left_over {
                break;
            }
            blocks.pop();
        }
    }
    Doc {
        blocks,
        links: reader.links,
        notes,
    }
}

/// The footnotes a post cites: which links are citations, and which elements are the notes.
#[derive(Default)]
struct Cited {
    /// The note each citing link is for, as an index into `notes`.
    marks: HashMap<NodeId, usize>,
    notes: Vec<NodeId>,
}

impl Cited {
    /// Pairs each link to a place in the page that looks like a footnote's mark with the
    /// element it points at, across what the common generators write: kramdown and Jekyll,
    /// Hugo, Pandoc, markdown-it and Ghost, WordPress, Substack. They agree on little but
    /// that the mark is a link to `#some-id` and the note has that id, or holds what does.
    fn find(tree: &Html) -> Self {
        let mut cited = Self::default();
        let mut ids: HashMap<&str, NodeRef<Node>> = HashMap::new();
        let mut order: HashMap<NodeId, usize> = HashMap::new();
        for (at, node) in tree.tree.root().descendants().enumerate() {
            order.insert(node.id(), at);
            if let Some(element) = node.value().as_element() {
                let name = element.attr("name").filter(|_| element.name() == "a");
                for id in element.id().into_iter().chain(name) {
                    ids.entry(id).or_insert(node);
                }
            }
        }
        for node in tree.tree.root().descendants() {
            let Some(element) = node.value().as_element() else {
                continue;
            };
            let target = element
                .attr("href")
                .filter(|_| element.name() == "a")
                .and_then(|href| href.trim().strip_prefix('#'))
                .and_then(|id| ids.get(id));
            let Some(&target) = target else { continue };
            if !looks_like_a_mark(node) {
                continue;
            }
            // The note is the block the link points at or into.
            let holds = |name: &str| matches!(name, "li" | "p" | "div" | "dd" | "aside" | "td");
            let note = std::iter::once(target)
                .chain(target.ancestors())
                .find(|node| {
                    node.value()
                        .as_element()
                        .is_some_and(|element| holds(element.name()))
                });
            let Some(note) = note else { continue };
            // A note comes after its mark and doesn't hold it. Anything else is a link back
            // up from a note, or a table of contents.
            if order[&note.id()] < order[&node.id()] || node.ancestors().any(|a| a == note) {
                continue;
            }
            let index = match cited.notes.iter().position(|id| *id == note.id()) {
                Some(index) => index,
                None => {
                    cited.notes.push(note.id());
                    cited.notes.len() - 1
                }
            };
            cited.marks.insert(node.id(), index);
        }
        cited
    }

    /// The note a node is the mark of, when it's a citing link or only wraps one, as a
    /// `<sup>` does.
    fn mark(&self, node: NodeRef<Node>) -> Option<usize> {
        if self.marks.is_empty() {
            return None;
        }
        node.descendants()
            .find_map(|inner| self.marks.get(&inner.id()).copied())
    }
}

/// Whether a link within the page is written as a footnote's mark is: raised, or named a
/// footnote by its class or role, or nothing but a number or a sign.
fn looks_like_a_mark(link: NodeRef<Node>) -> bool {
    let named = |node: NodeRef<Node>| {
        node.value().as_element().is_some_and(|element| {
            let has = |attribute| {
                element.attr(attribute).is_some_and(|value| {
                    let value = value.to_lowercase();
                    value.contains("footnote") || value.contains("noteref") || value == "fnref"
                })
            };
            element.name() == "sup" || has("class") || has("role") || has("rel")
        })
    };
    let text = collapsed_text(link);
    let bare = text.trim_matches(['[', ']', '(', ')']);
    let sign = !bare.is_empty()
        && bare.chars().count() <= 3
        && bare
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '*' | '†' | '‡' | '§'));
    sign || named(link) || link.parent().is_some_and(named)
}

/// Whether a post's text breaks off where the feed cut it: at an ellipsis, or at the words a
/// site puts where the rest is a click away.
pub fn breaks_off(html: &str) -> bool {
    let text = plain_text(html).to_lowercase();
    let marks = |c: char| c.is_whitespace() || "→»>.:".contains(c);
    // A link to the comments can come after the link to the rest.
    let end = text.trim_end_matches(marks);
    let end = end.strip_suffix("comments").unwrap_or(end);
    let end = end.trim_end_matches(marks);
    let dots = text.trim_end().ends_with(['…', ']']) && {
        let end = text.trim_end().trim_end_matches(']').trim_end();
        end.ends_with('…') || end.ends_with("...")
    };
    let words = [
        "read more",
        "continue reading",
        "keep reading",
        "read the rest",
        "read full article",
        "read the full article",
        "read full story",
        "read the full story",
        "read the full post",
        "read the whole thing",
    ];
    dots || text.trim_end().ends_with("...") || words.iter().any(|words| end.ends_with(words))
}

/// Whether a text says the rest of it is for those who pay: the words a site puts where a
/// post stops for everyone else.
pub fn is_paywalled(html: &str) -> bool {
    let text = plain_text(html).to_lowercase().replace('’', "'");
    let words = [
        "this post is for paid subscribers",
        "this post is for paying subscribers",
        "this post is for subscribers only",
        "this article is for paid subscribers",
        "subscribe to continue reading",
        "subscribe to keep reading",
        "subscribe to read the rest",
        "upgrade to paid to read",
        "become a paid subscriber to",
        "already a paid subscriber",
        "member-only story",
        "this content is for members only",
        "become a member to read",
        "sign in to continue reading",
        "log in to continue reading",
    ];
    words.iter().any(|words| text.contains(words))
}

impl Doc {
    /// How many words the text has, its notes among them.
    pub fn words(&self) -> usize {
        fn count(blocks: &[Block]) -> usize {
            let of = |inlines: &[Inline]| -> usize {
                let text: String = inlines.iter().map(|inline| &inline.text[..]).collect();
                text.split_whitespace().count()
            };
            blocks
                .iter()
                .map(|block| match block {
                    Block::Paragraph(inlines) | Block::Heading { inlines, .. } => of(inlines),
                    Block::Quote(inner) => count(inner),
                    Block::Details { summary, blocks } => of(summary) + count(blocks),
                    Block::List { items, .. } => items.iter().map(|item| count(item)).sum(),
                    Block::Code(code) => code.text.split_whitespace().count(),
                    Block::Table(rows) => rows.iter().flatten().map(|cell| of(cell)).sum(),
                    Block::Image { .. } | Block::Rule | Block::Math { .. } => 0,
                })
                .sum()
        }
        count(&self.blocks) + self.notes.iter().map(|note| count(note)).sum::<usize>()
    }
}

/// Blocks as the runs of one stretch of text, for a table's cell: paragraphs one after
/// another, a list's items parted by semicolons, and no pictures.
fn in_a_line(blocks: &[Block]) -> Vec<Inline> {
    let plain = |text: &str| Inline {
        text: text.to_string(),
        style: Style::default(),
        link: None,
        note: None,
    };
    let mut line: Vec<Inline> = Vec::new();
    for block in blocks {
        let runs: Vec<Inline> = match block {
            Block::Paragraph(inlines) | Block::Heading { inlines, .. } => inlines
                .iter()
                .map(|inline| match inline.text.as_str() {
                    "\n" => plain(" "),
                    _ => inline.clone(),
                })
                .collect(),
            Block::Quote(inner) => in_a_line(inner),
            Block::Details { summary, .. } => summary.clone(),
            Block::List { items, .. } => {
                let mut runs = Vec::new();
                for item in items {
                    if !runs.is_empty() {
                        runs.push(plain("; "));
                    }
                    runs.extend(in_a_line(item));
                }
                runs
            }
            Block::Code(code) => vec![Inline {
                style: Style {
                    code: true,
                    ..Style::default()
                },
                ..plain(&code.text.split_whitespace().collect::<Vec<_>>().join(" "))
            }],
            Block::Math { flat, .. } => vec![Inline {
                style: Style {
                    math: true,
                    ..Style::default()
                },
                ..plain(flat)
            }],
            Block::Table(rows) => rows.iter().flatten().flatten().cloned().collect(),
            Block::Image { alt, .. } => vec![plain(alt)],
            Block::Rule => Vec::new(),
        };
        if !line.is_empty() && !runs.is_empty() {
            line.push(plain(" "));
        }
        line.extend(runs);
    }
    line
}

/// MathML that doesn't say what it was written as, as the TeX it would have been.
fn tex_of(node: NodeRef<Node>) -> String {
    let Some(element) = node.value().as_element() else {
        let text = node.value().as_text().map_or("", |text| &text[..]);
        return text
            .split_whitespace()
            .map(math::escaped)
            .collect::<Vec<_>>()
            .join(" ");
    };
    let parts: Vec<String> = node
        .children()
        .filter(|child| child.value().is_element())
        .map(|child| format!("{{{}}}", tex_of(child)))
        .collect();
    let part = |at: usize| parts.get(at).cloned().unwrap_or_default();
    let all = || node.children().map(tex_of).collect::<String>();
    match element.name() {
        "annotation" | "annotation-xml" | "mphantom" => String::new(),
        "mfrac" => format!("\\frac{}{}", part(0), part(1)),
        "msqrt" => format!("\\sqrt{{{}}}", all()),
        "mroot" => format!("\\sqrt[{}]{}", part(1).trim_matches(['{', '}']), part(0)),
        "msup" | "mover" => format!("{}^{}", part(0), part(1)),
        "msub" | "munder" => format!("{}_{}", part(0), part(1)),
        "msubsup" | "munderover" => format!("{}_{}^{}", part(0), part(1), part(2)),
        "mtext" => format!("\\text{{{}}}", collapsed_text(node)),
        "mspace" => " ".to_string(),
        "mtable" => format!("\\begin{{matrix}}{}\\end{{matrix}}", all()),
        "mtr" => format!("{}\\\\", parts.join("&")),
        "mo" => {
            let sign = collapsed_text(node);
            match sign.as_str() {
                "∑" => "\\sum".to_string(),
                "∏" => "\\prod".to_string(),
                "=" | "<" | ">" | "≤" | "≥" | "≠" | "≈" | "∈" | "→" | "⇒" | "≡" => {
                    format!(" {sign} ")
                }
                // Signs that are there for a machine to read.
                "\u{2061}" | "\u{2062}" | "\u{2063}" | "\u{2064}" => String::new(),
                _ => math::escaped(&sign),
            }
        }
        _ => all(),
    }
}

/// The text alone, on one line.
pub fn plain_text(html: &str) -> String {
    let tree = Html::parse_fragment(html);
    collapsed_text(tree.tree.root())
}

fn collapsed_text(node: NodeRef<Node>) -> String {
    let mut text = String::new();
    for descendant in node.descendants() {
        match descendant.value() {
            Node::Text(piece) => text.push_str(piece),
            Node::Element(element) if is_block(element.name()) || element.name() == "br" => {
                text.push(' ');
            }
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Elements that are never shown.
fn is_hidden(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "noscript"
            | "template"
            | "svg"
            | "form"
            | "button"
            | "input"
            | "select"
            | "textarea"
            | "head"
            | "title"
            | "object"
    )
}

/// Elements that only start and end a block, whatever they hold.
fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "main"
            | "aside"
            | "header"
            | "footer"
            | "nav"
            | "figure"
            | "figcaption"
            | "details"
            | "summary"
            | "address"
            | "dl"
            | "dt"
            | "dd"
            | "li"
            | "center"
            | "html"
            | "body"
            | "picture"
            | "tr"
            | "td"
            | "th"
    )
}

/// The blocks so far, and the runs of the paragraph being read.
#[derive(Default)]
struct Flow {
    blocks: Vec<Block>,
    inlines: Vec<Inline>,
}

impl Flow {
    fn text(&mut self, text: &str, style: Style, link: Option<usize>) {
        let mut at_space = self
            .inlines
            .last()
            .is_none_or(|last| last.text.ends_with([' ', '\n']));
        let mut collapsed = String::with_capacity(text.len());
        for character in text.chars() {
            if character.is_whitespace() && character != '\u{a0}' {
                if !at_space {
                    collapsed.push(' ');
                }
                at_space = true;
            } else {
                collapsed.push(character);
                at_space = false;
            }
        }
        if collapsed.is_empty() {
            return;
        }
        match self.inlines.last_mut() {
            Some(last)
                if last.style == style
                    && last.link == link
                    && last.note.is_none()
                    && last.text != "\n" =>
            {
                last.text.push_str(&collapsed);
            }
            _ => self.inlines.push(Inline {
                text: collapsed,
                style,
                link,
                note: None,
            }),
        }
    }

    /// The mark of a footnote, as a run of its own.
    fn mark(&mut self, text: &str, style: Style, note: usize) {
        self.inlines.push(Inline {
            text: text.to_string(),
            style,
            link: None,
            note: Some(note),
        });
    }

    fn line_break(&mut self) {
        if let Some(last) = self.inlines.last_mut() {
            let trimmed = last.text.trim_end_matches(' ').len();
            last.text.truncate(trimmed);
            self.inlines.push(Inline {
                text: "\n".into(),
                style: Style::default(),
                link: None,
                note: None,
            });
        }
    }

    /// The runs read since the last block, without white space at their end.
    fn take(&mut self) -> Vec<Inline> {
        let mut inlines = std::mem::take(&mut self.inlines);
        while let Some(last) = inlines.last_mut() {
            let trimmed = last.text.trim_end_matches([' ', '\n']).len();
            last.text.truncate(trimmed);
            if last.text.is_empty() {
                inlines.pop();
            } else {
                break;
            }
        }
        inlines
    }

    /// Ends the paragraph being read, if there is one.
    fn flush(&mut self) {
        let inlines = self.take();
        if !inlines.is_empty() {
            self.blocks.push(Block::Paragraph(inlines));
        }
    }
}

struct Reader<'a> {
    base: Option<Url>,
    links: Vec<String>,
    cited: &'a Cited,
    /// Whether it's a note being read, where a link within the page only leads back up.
    in_note: bool,
}

impl Reader<'_> {
    fn resolve(&self, href: &str) -> String {
        match &self.base {
            Some(base) => base
                .join(href)
                .map_or_else(|_| href.to_string(), String::from),
            None => href.to_string(),
        }
    }

    /// Reads a node's children into `flow`.
    fn walk(&mut self, node: NodeRef<Node>, flow: &mut Flow, style: Style, link: Option<usize>) {
        for child in node.children() {
            let element = match child.value() {
                Node::Text(text) => {
                    self.text(text, flow, style, link);
                    continue;
                }
                Node::Element(element) => element,
                _ => continue,
            };
            let name = element.name();
            let classes = element.attr("class").unwrap_or_default();
            let was = element.attr("data-was").unwrap_or_default();
            match name {
                // An equation as MathML, which mostly says what it was written as.
                "math" => {
                    let written = child.descendants().find(|node| {
                        let element = node.value().as_element();
                        element.is_some_and(|e| {
                            e.name() == "annotation"
                                && e.attr("encoding") == Some("application/x-tex")
                        })
                    });
                    let tex = match written {
                        Some(written) => collapsed_text(written),
                        None => tex_of(child),
                    };
                    let apart = element.attr("display") == Some("block");
                    self.math(&tex, apart, flow, style, link);
                }
                // What KaTeX draws for the eye is the same equation again.
                _ if classes
                    .split_whitespace()
                    .any(|class| class == "katex-html") => {}
                // An equation as MathJax is handed it, in a script.
                "script" | "span"
                    if element.attr("type").unwrap_or(was).starts_with("math/tex") =>
                {
                    let kind = element.attr("type").unwrap_or(was);
                    let tex = collapsed_text(child);
                    self.math(&tex, kind.contains("display"), flow, style, link);
                }
                // An equation as a picture, with what it was written as for those who can't
                // see it.
                "object" | "span"
                    if (name == "object" || was == "object")
                        && element.attr("type") == Some("image/svg+xml")
                        && math::looks_written(&collapsed_text(child), classes) =>
                {
                    self.math(&collapsed_text(child), false, flow, style, link);
                }
                "img"
                    if classes.split_whitespace().any(|class| {
                        matches!(
                            class,
                            "latex" | "math" | "tex" | "mwe-math-fallback-image-inline"
                        ) || class.starts_with("mwe-math")
                    }) && element
                        .attr("alt")
                        .is_some_and(|alt| !alt.trim().is_empty()) =>
                {
                    let apart = classes.contains("display");
                    self.math(element.attr("alt").unwrap_or(""), apart, flow, style, link);
                }
                _ if is_hidden(name) => {}
                // A note that's cited is shown where it's cited, and not here.
                _ if self.cited.notes.contains(&child.id()) => {}
                "a" | "sup" if !self.in_note && self.cited.mark(child).is_some() => {
                    let text = collapsed_text(child);
                    let raised = superscript(&text)
                        .unwrap_or_else(|| format!("[{}]", text.trim_matches(['[', ']'])));
                    flow.mark(&raised, style, self.cited.mark(child).unwrap_or(0));
                }
                "a" if self.in_note
                    && element
                        .attr("href")
                        .is_some_and(|h| h.trim().starts_with('#')) => {}
                "br" => flow.line_break(),
                "hr" => {
                    flow.flush();
                    flow.blocks.push(Block::Rule);
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    flow.flush();
                    self.walk(child, flow, style, link);
                    let inlines = flow.take();
                    if !inlines.is_empty() {
                        let level = name.as_bytes()[1] - b'0';
                        flow.blocks.push(Block::Heading { level, inlines });
                    }
                }
                "blockquote" => {
                    flow.flush();
                    let blocks = self.inner(child, style, link);
                    if !blocks.is_empty() {
                        flow.blocks.push(Block::Quote(blocks));
                    }
                }
                "ul" | "ol" | "menu" => {
                    flow.flush();
                    let items: Vec<_> = child
                        .children()
                        .filter(|item| item.value().as_element().is_some_and(|e| e.name() == "li"))
                        .filter(|item| !self.cited.notes.contains(&item.id()))
                        .map(|item| self.inner(item, style, link))
                        .filter(|blocks| !blocks.is_empty())
                        .collect();
                    if !items.is_empty() {
                        flow.blocks.push(Block::List {
                            ordered: name == "ol",
                            items,
                        });
                    }
                }
                "pre" => {
                    flow.flush();
                    let code = Code::read(child);
                    if !code.text.is_empty() {
                        flow.blocks.push(Block::Code(code));
                    }
                }
                "img" => {
                    let tiny = |side| {
                        element
                            .attr(side)
                            .is_some_and(|size| size == "1" || size == "0")
                    };
                    let src = element
                        .attr("src")
                        .or(element.attr("data-src"))
                        .unwrap_or("");
                    if !src.is_empty()
                        && !src.starts_with("data:")
                        && !tiny("width")
                        && !tiny("height")
                    {
                        flow.flush();
                        flow.blocks.push(Block::Image {
                            src: self.resolve(src),
                            alt: element.attr("alt").unwrap_or("").trim().to_string(),
                        });
                    }
                }
                "iframe" | "video" | "audio" | "embed" => {
                    // What can't be shown is named, with where it is, and not dropped.
                    let source = child.descendants().find_map(|node| {
                        let element = node.value().as_element()?;
                        element.attr("src").or(element.attr("data-src"))
                    });
                    if let Some(source) = source.filter(|src| !src.trim().is_empty()) {
                        let (what, url) = embedded(name, &self.resolve(source.trim()));
                        flow.flush();
                        self.links.push(url);
                        flow.blocks.push(Block::Paragraph(vec![Inline {
                            text: format!("▶ {what}"),
                            style,
                            link: Some(self.links.len() - 1),
                            note: None,
                        }]));
                    }
                }
                "details" => {
                    flow.flush();
                    let is_summary = |node: &NodeRef<Node>| {
                        node.value()
                            .as_element()
                            .is_some_and(|e| e.name() == "summary")
                    };
                    let mut head = Flow::default();
                    if let Some(summary) = child.children().find(is_summary) {
                        self.walk(summary, &mut head, style, link);
                    }
                    let mut summary = head.take();
                    if summary.is_empty() {
                        summary.push(Inline {
                            text: "Details".into(),
                            style,
                            link: None,
                            note: None,
                        });
                    }
                    // The summary is passed over where it's met among what's inside.
                    let blocks = self.inner(child, style, link);
                    flow.blocks.push(Block::Details { summary, blocks });
                }
                "summary"
                    if child.parent().is_some_and(|parent| {
                        parent
                            .value()
                            .as_element()
                            .is_some_and(|e| e.name() == "details")
                    }) => {}
                "table" => {
                    flow.flush();
                    let rows: Vec<Vec<Vec<Inline>>> = child
                        .descendants()
                        .filter(|row| row.value().as_element().is_some_and(|e| e.name() == "tr"))
                        .map(|row| {
                            row.children()
                                .filter(|cell| {
                                    cell.value()
                                        .as_element()
                                        .is_some_and(|e| matches!(e.name(), "td" | "th"))
                                })
                                .map(|cell| in_a_line(&self.inner(cell, style, link)))
                                .collect::<Vec<_>>()
                        })
                        .filter(|row| row.iter().any(|cell| !cell.is_empty()))
                        .collect();
                    if !rows.is_empty() {
                        flow.blocks.push(Block::Table(rows));
                    }
                }
                "a" => {
                    // A link within the page is a footnote or a heading's anchor, not somewhere to go.
                    let link = match element.attr("href").map(str::trim) {
                        Some(href) if !href.is_empty() && !href.starts_with('#') => {
                            self.links.push(self.resolve(href));
                            Some(self.links.len() - 1)
                        }
                        _ => link,
                    };
                    self.walk(child, flow, style, link);
                }
                "em" | "i" | "cite" | "var" | "dfn" => {
                    self.walk(
                        child,
                        flow,
                        Style {
                            italic: true,
                            ..style
                        },
                        link,
                    );
                }
                "strong" | "b" => self.walk(
                    child,
                    flow,
                    Style {
                        bold: true,
                        ..style
                    },
                    link,
                ),
                "code" | "kbd" | "tt" | "samp" => {
                    self.walk(
                        child,
                        flow,
                        Style {
                            code: true,
                            ..style
                        },
                        link,
                    );
                }
                "del" | "s" | "strike" => {
                    self.walk(
                        child,
                        flow,
                        Style {
                            strike: true,
                            ..style
                        },
                        link,
                    );
                }
                "sup" => {
                    let text = collapsed_text(child);
                    match superscript(&text) {
                        Some(raised) => flow.text(&raised, style, link),
                        None => self.walk(child, flow, style, link),
                    }
                }
                "figcaption" | "summary" => {
                    flow.flush();
                    self.walk(
                        child,
                        flow,
                        Style {
                            italic: true,
                            ..style
                        },
                        link,
                    );
                    flow.flush();
                }
                "dt" => {
                    flow.flush();
                    self.walk(
                        child,
                        flow,
                        Style {
                            bold: true,
                            ..style
                        },
                        link,
                    );
                    flow.flush();
                }
                _ if is_block(name) => {
                    flow.flush();
                    self.walk(child, flow, style, link);
                    flow.flush();
                }
                _ => self.walk(child, flow, style, link),
            }
        }
    }

    /// An equation, in the line being read or as a block of its own. What it's written
    /// between says which, when it's between anything.
    fn math(&mut self, tex: &str, apart: bool, flow: &mut Flow, style: Style, link: Option<usize>) {
        let (tex, said) = math::unwrapped(tex);
        if tex.is_empty() {
            return;
        }
        let flat = math::inline(tex);
        let rows = math::display(tex);
        if said.unwrap_or(apart) && !rows.is_empty() {
            flow.flush();
            flow.blocks.push(Block::Math { rows, flat });
        } else {
            let style = Style {
                math: true,
                ..style
            };
            flow.text(&flat, style, link);
        }
    }

    /// Text, with the equations written in it as MathJax is left them: between `\(` and
    /// `\)`, `\[` and `\]`, or dollar signs.
    fn text(&mut self, text: &str, flow: &mut Flow, style: Style, link: Option<usize>) {
        let mut rest = text;
        // Code is as it's written, signs and all.
        let found = |rest| math::written_in(rest).filter(|_| !style.code);
        while let Some((before, tex, after)) = found(rest) {
            flow.text(before, style, link);
            self.math(tex, false, flow, style, link);
            rest = after;
        }
        flow.text(rest, style, link);
    }

    /// A node's children as blocks of their own, for a quote or a list's item.
    fn inner(&mut self, node: NodeRef<Node>, style: Style, link: Option<usize>) -> Vec<Block> {
        let mut flow = Flow::default();
        self.walk(node, &mut flow, style, link);
        flow.flush();
        flow.blocks
    }
}

/// What an embedded thing is called, and the address to open it at: a video on YouTube is at
/// its own page, not the player's.
fn embedded(element: &str, source: &str) -> (String, String) {
    let url = Url::parse(source).ok();
    let host = url
        .as_ref()
        .and_then(|url| url.host_str())
        .map(|host| host.trim_start_matches("www.").to_string())
        .unwrap_or_default();
    let video = url.as_ref().and_then(|url| {
        let id = url.path().strip_prefix("/embed/")?;
        matches!(host.as_str(), "youtube.com" | "youtube-nocookie.com")
            .then(|| format!("https://www.youtube.com/watch?v={id}"))
    });
    let what = match (element, &video) {
        (_, Some(_)) => "video on YouTube".to_string(),
        ("video", _) => format!("video · {host}"),
        ("audio", _) => format!("audio · {host}"),
        _ if host.contains("vimeo") => "video on Vimeo".to_string(),
        _ => format!("embedded from {host}"),
    };
    (what, video.unwrap_or_else(|| source.to_string()))
}

/// A footnote's number raised, as `¹²`. Nothing when the text isn't a short number.
fn superscript(text: &str) -> Option<String> {
    const RAISED: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    let digits = text.trim_matches(['[', ']']);
    (!digits.is_empty() && digits.len() <= 4)
        .then(|| {
            digits
                .chars()
                .map(|c| c.to_digit(10).map(|d| RAISED[d as usize]))
                .collect()
        })
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Inline {
        Inline {
            text: text.into(),
            style: Style::default(),
            link: None,
            note: None,
        }
    }

    fn note(text: &str, number: usize) -> Inline {
        Inline {
            note: Some(number),
            ..plain(text)
        }
    }

    #[test]
    fn footnotes_are_paired_with_their_marks_and_taken_out() {
        // As kramdown writes them, with one note nothing cites.
        let doc = parse(
            "<p>Said.<sup id='fnref:1'><a href='#fn:1' class='footnote'>1</a></sup> And \
             again.<sup id='fnref:2'><a href='#fn:2' class='footnote'>2</a></sup></p>\
             <div class='footnotes'><ol>\
             <li id='fn:1'><p>First, with <a href='/x'>a link</a>. \
             <a href='#fnref:1' class='reversefootnote'>&#8617;</a></p></li>\
             <li id='fn:2'><p>Second. <a href='#fnref:2'>&#8617;</a></p></li>\
             <li id='fn:3'><p>Nobody cites this.</p></li></ol></div>",
            Some("https://a.example/p"),
        );
        assert_eq!(
            doc.blocks,
            [
                Block::Paragraph(vec![
                    plain("Said."),
                    note("¹", 0),
                    plain(" And again."),
                    note("²", 1),
                ]),
                Block::List {
                    ordered: true,
                    items: vec![vec![Block::Paragraph(vec![plain("Nobody cites this.")])]],
                },
            ]
        );
        assert_eq!(doc.notes.len(), 2);
        assert_eq!(
            doc.notes[0],
            [Block::Paragraph(vec![
                plain("First, with "),
                Inline {
                    link: Some(0),
                    ..plain("a link")
                },
                plain("."),
            ])]
        );
        assert_eq!(doc.notes[1], [Block::Paragraph(vec![plain("Second.")])]);
        assert_eq!(doc.links, ["https://a.example/x"]);
    }

    #[test]
    fn footnotes_as_substack_and_pandoc_write_them() {
        let substack = parse(
            "<p>Claim<a class='footnote-anchor' id='footnote-anchor-1' href='#footnote-1'>1</a>.</p>\
             <div class='footnote'><a id='footnote-1' href='#footnote-anchor-1' \
             class='footnote-number'>1</a><div class='footnote-content'><p>Why.</p></div></div>",
            None,
        );
        assert_eq!(
            substack.blocks,
            [Block::Paragraph(vec![
                plain("Claim"),
                note("¹", 0),
                plain(".")
            ])]
        );
        assert_eq!(
            substack.notes,
            [vec![Block::Paragraph(vec![plain("Why.")])]]
        );

        let pandoc = parse(
            "<p>Claim.<a href='#fn1' class='footnote-ref' id='fnref1'><sup>1</sup></a></p>\
             <section class='footnotes'><hr><ol><li id='fn1'><p>Why.\
             <a href='#fnref1' class='footnote-back'>↩︎</a></p></li></ol></section>",
            None,
        );
        assert_eq!(
            pandoc.blocks,
            [Block::Paragraph(vec![plain("Claim."), note("¹", 0)])],
            "and the rule over the notes goes with them"
        );
        assert_eq!(pandoc.notes, [vec![Block::Paragraph(vec![plain("Why.")])]]);
    }

    #[test]
    fn a_link_to_a_heading_is_no_footnote() {
        let doc = parse(
            "<p><a href='#part-2'>Part 2</a> and <a href='#nowhere'>1</a></p>\
             <h2 id='part-2'>Part 2</h2><p>Text.</p>",
            None,
        );
        assert!(doc.notes.is_empty());
        assert_eq!(doc.blocks.len(), 3);
    }

    #[test]
    fn a_post_that_breaks_off_is_known_and_words_are_counted() {
        for cut in [
            "<p>It began […]</p>",
            "<p>It began...</p>",
            "<p>It began… <a href='/x'>Read more »</a></p>",
            "<p>It began</p><p><a href='/x'>Continue reading →</a></p>",
            "<p>It began</p><p><a href='/x'>Read full article</a></p><p><a href='/c'>Comments</a></p>",
        ] {
            assert!(breaks_off(cut), "{cut}");
        }
        assert!(!breaks_off("<p>It began, and it ended.</p>"));
        assert!(!breaks_off("<p>See the list [of things]</p>"));
        let doc = parse(
            "<p>One two <b>three</b></p><ul><li>four five</li></ul>",
            None,
        );
        assert_eq!(doc.words(), 5);
    }

    #[test]
    fn a_code_block_keeps_what_its_highlighter_said() {
        // As Pygments writes it, with an empty span first and a blank line before.
        let html = "<div class=\"highlight\"><pre><span></span>\n<span class=\"k\">def</span> \
                    <span class=\"nf\">f</span><span class=\"p\">():</span>\n    \
                    <span class=\"k\">return</span> <span class=\"s1\">&#39;é&#39;</span>\n</pre></div>";
        let doc = parse(html, None);
        let [Block::Code(code)] = &doc.blocks[..] else {
            panic!("{:?}", doc.blocks);
        };
        assert_eq!(code.text, "def f():\n    return 'é'");
        let said: Vec<(&str, Token)> = code
            .tokens
            .iter()
            .map(|(range, token)| (&code.text[range.clone()], *token))
            .collect();
        assert_eq!(
            said,
            [
                ("def", Token::Keyword),
                ("f", Token::Function),
                ("():", Token::Punctuation),
                ("return", Token::Keyword),
                ("'é'", Token::String),
            ]
        );
        // highlight.js and Prism name theirs in words. A block with no classes is plain.
        let html = "<pre><code class=\"language-js\"><span class=\"hljs-keyword\">let</span> x = \
                    <span class=\"token number\">1</span></code></pre><pre>plain</pre>";
        let doc = parse(html, None);
        let [Block::Code(first), Block::Code(second)] = &doc.blocks[..] else {
            panic!("{:?}", doc.blocks);
        };
        assert_eq!(
            first.tokens,
            [(0..3, Token::Keyword), (8..9, Token::Number)]
        );
        assert_eq!(second, &Code::from("plain"));
    }

    #[test]
    fn embeds_are_named_and_details_keep_their_summary() {
        let doc = parse(
            "<p>Watch:</p><iframe src='https://www.youtube.com/embed/abc123?rel=0'></iframe>\
             <video controls><source src='/clip.mp4'>No video for you.</video>\
             <details><summary>The <b>proof</b></summary><p>It follows.</p></details>",
            Some("https://a.example/p"),
        );
        let link = |text: &str, link| Inline {
            link: Some(link),
            ..plain(text)
        };
        assert_eq!(
            doc.blocks,
            [
                Block::Paragraph(vec![plain("Watch:")]),
                Block::Paragraph(vec![link("▶ video on YouTube", 0)]),
                Block::Paragraph(vec![link("▶ video · a.example", 1)]),
                Block::Details {
                    summary: vec![
                        plain("The "),
                        Inline {
                            style: Style {
                                bold: true,
                                ..Style::default()
                            },
                            ..plain("proof")
                        }
                    ],
                    blocks: vec![Block::Paragraph(vec![plain("It follows.")])],
                },
            ]
        );
        assert_eq!(
            doc.links,
            [
                "https://www.youtube.com/watch?v=abc123",
                "https://a.example/clip.mp4"
            ]
        );
    }

    #[test]
    fn paragraphs_styles_and_links() {
        let doc = parse(
            "<p>One  <em>two</em>\n three<a href='/x'>four</a>.</p>\n<div>Loose <b>text</b></div>",
            Some("https://a.example/posts/1"),
        );
        assert_eq!(doc.links, ["https://a.example/x"]);
        assert_eq!(
            doc.blocks,
            [
                Block::Paragraph(vec![
                    plain("One "),
                    Inline {
                        text: "two".into(),
                        style: Style {
                            italic: true,
                            ..Style::default()
                        },
                        link: None,
                        note: None,
                    },
                    plain(" three"),
                    Inline {
                        text: "four".into(),
                        style: Style::default(),
                        link: Some(0),
                        note: None,
                    },
                    plain("."),
                ]),
                Block::Paragraph(vec![
                    plain("Loose "),
                    Inline {
                        text: "text".into(),
                        style: Style {
                            bold: true,
                            ..Style::default()
                        },
                        link: None,
                        note: None,
                    },
                ]),
            ]
        );
    }

    #[test]
    fn nested_blocks() {
        let doc = parse(
            "<h2>Title</h2><blockquote><p>Quoted</p><ul><li>a</li><li><p>b</p><p>c</p></li></ul></blockquote>\
             <pre><code>fn x() {\n    1\n}\n</code></pre><hr><img src='pic.png' alt='A picture'>\
             <img src='pixel.gif' width='1' height='1'>",
            Some("https://a.example/p/"),
        );
        let paragraph = |text: &str| Block::Paragraph(vec![plain(text)]);
        assert_eq!(
            doc.blocks,
            [
                Block::Heading {
                    level: 2,
                    inlines: vec![plain("Title")]
                },
                Block::Quote(vec![
                    paragraph("Quoted"),
                    Block::List {
                        ordered: false,
                        items: vec![vec![paragraph("a")], vec![paragraph("b"), paragraph("c")]],
                    },
                ]),
                Block::Code("fn x() {\n    1\n}".into()),
                Block::Rule,
                Block::Image {
                    src: "https://a.example/p/pic.png".into(),
                    alt: "A picture".into()
                },
            ]
        );
    }

    #[test]
    fn breaks_footnotes_and_tables() {
        let doc = parse(
            "<p>Line one<br>line two<sup><a href='#fn1'>1</a></sup></p>\
             <table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td> two  words </td></tr></table>",
            None,
        );
        assert!(doc.links.is_empty());
        assert_eq!(
            doc.blocks,
            [
                Block::Paragraph(vec![plain("Line one"), plain("\n"), plain("line two¹")]),
                Block::Table(vec![
                    vec![vec![plain("A")], vec![plain("B")]],
                    vec![vec![plain("1")], vec![plain("two words")]],
                ]),
            ]
        );
    }

    #[test]
    fn equations_are_read_however_a_page_carries_them() {
        // What each block's text comes to.
        let read = |html: &str| -> Vec<String> {
            let blocks = parse(html, None).blocks;
            blocks
                .iter()
                .map(|block| match block {
                    Block::Paragraph(inlines) => {
                        inlines.iter().map(|inline| &inline.text[..]).collect()
                    }
                    Block::Math { rows, .. } => format!("apart: {}", rows.join(" / ")),
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        // MathJax's marks, left in the text.
        assert_eq!(
            read(r"<p>So \(x_1 \leq y\) and $z^2$, for $5 or $10.</p>"),
            ["So x₁ ≤ y and z², for $5 or $10."]
        );
        assert_eq!(
            read(r"<p>Then</p><p>\[ a = \frac{b}{c} \]</p>")[1],
            "apart:      b / a = ─── /      c"
        );
        assert_eq!(read("<p>And $$E = mc^2$$</p>"), ["And", "apart: E = mc²"]);
        // KaTeX: the equation as MathML with what it was written as, and again for the eye.
        let katex = r#"<p>Take <span class="katex"><span class="katex-mathml"><math><semantics>
            <mrow><mi>x</mi></mrow><annotation encoding="application/x-tex">\alpha^2</annotation>
            </semantics></math></span><span class="katex-html" aria-hidden="true">α2</span></span>.</p>"#;
        assert_eq!(read(katex), ["Take α²."]);
        // MathML alone.
        let mathml = "<p>Is <math><mfrac><mn>1</mn><mrow><mi>n</mi><mo>+</mo><mn>1</mn></mrow>\
            </mfrac><mo>=</mo><msup><mi>x</mi><mn>2</mn></msup></math></p>";
        assert_eq!(read(mathml), ["Is 1/(n+1) = x²"]);
        // A script for MathJax, a picture in an object, and a picture with its TeX beside it.
        assert_eq!(
            read(r#"<p>Here <script type="math/tex">\pi r^2</script></p>"#),
            ["Here π r²"]
        );
        let object = r#"<p>With <object class="latex-math" data="/m.svg" type="image/svg+xml">N</object>
            samples.</p><object data="/n.svg" type="image/svg+xml">\[x[n]\]</object>"#;
        assert_eq!(read(object), ["With N samples.", "apart: x[n]"]);
        assert_eq!(
            read(r#"<p>Or <img class="latex" src="/l.png" alt="\sqrt{2}"></p>"#),
            ["Or √2"]
        );
        // Code is left as it's written.
        let code = parse(r"<p><code>\(x\)</code></p>", None).blocks;
        let Block::Paragraph(inlines) = &code[0] else {
            panic!("{code:?}")
        };
        assert_eq!(inlines[0].text, r"\(x\)");
    }

    #[test]
    fn text_alone() {
        assert_eq!(
            plain_text("<p>One</p><p>two &amp; <b>three</b></p>"),
            "One two & three"
        );
    }
}

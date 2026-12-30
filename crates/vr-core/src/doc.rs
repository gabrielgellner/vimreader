//! A post's HTML as the few kinds of block a reader lays out. Text is kept as runs with a style
//! and perhaps a link, with white space already collapsed, so laying out is only wrapping.

use ego_tree::NodeRef;
use scraper::{Html, Node};
use url::Url;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
}

/// A run of text in one style. A run of `"\n"` alone is a line break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub style: Style,
    /// An index into [`Doc::links`].
    pub link: Option<usize>,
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
    Code(String),
    Image {
        src: String,
        alt: String,
    },
    /// Rows of cells, each cell as plain text.
    Table(Vec<Vec<String>>),
    Rule,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Where each link goes, in the order they appear.
    pub links: Vec<String>,
}

/// Reads a post's HTML. `base` is the post's own address, which relative links are taken from.
pub fn parse(html: &str, base: Option<&str>) -> Doc {
    let tree = Html::parse_fragment(html);
    let mut reader = Reader {
        base: base.and_then(|base| Url::parse(base).ok()),
        links: Vec::new(),
    };
    let mut flow = Flow::default();
    reader.walk(tree.tree.root(), &mut flow, Style::default(), None);
    flow.flush();
    Doc {
        blocks: flow.blocks,
        links: reader.links,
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
            | "iframe"
            | "form"
            | "button"
            | "input"
            | "select"
            | "textarea"
            | "head"
            | "title"
            | "audio"
            | "video"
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
            Some(last) if last.style == style && last.link == link && last.text != "\n" => {
                last.text.push_str(&collapsed);
            }
            _ => self.inlines.push(Inline {
                text: collapsed,
                style,
                link,
            }),
        }
    }

    fn line_break(&mut self) {
        if let Some(last) = self.inlines.last_mut() {
            let trimmed = last.text.trim_end_matches(' ').len();
            last.text.truncate(trimmed);
            self.inlines.push(Inline {
                text: "\n".into(),
                style: Style::default(),
                link: None,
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

struct Reader {
    base: Option<Url>,
    links: Vec<String>,
}

impl Reader {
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
                    flow.text(text, style, link);
                    continue;
                }
                Node::Element(element) => element,
                _ => continue,
            };
            let name = element.name();
            match name {
                _ if is_hidden(name) => {}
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
                    let code: String = child
                        .descendants()
                        .filter_map(|node| node.value().as_text().map(|text| &text[..]))
                        .collect();
                    let code = code.trim_matches('\n').trim_end();
                    if !code.is_empty() {
                        flow.blocks.push(Block::Code(code.to_string()));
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
                "table" => {
                    flow.flush();
                    let rows: Vec<Vec<String>> = child
                        .descendants()
                        .filter(|row| row.value().as_element().is_some_and(|e| e.name() == "tr"))
                        .map(|row| {
                            row.children()
                                .filter(|cell| {
                                    cell.value()
                                        .as_element()
                                        .is_some_and(|e| matches!(e.name(), "td" | "th"))
                                })
                                .map(collapsed_text)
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

    /// A node's children as blocks of their own, for a quote or a list's item.
    fn inner(&mut self, node: NodeRef<Node>, style: Style, link: Option<usize>) -> Vec<Block> {
        let mut flow = Flow::default();
        self.walk(node, &mut flow, style, link);
        flow.flush();
        flow.blocks
    }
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
        }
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
                        link: None
                    },
                    plain(" three"),
                    Inline {
                        text: "four".into(),
                        style: Style::default(),
                        link: Some(0)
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
                        link: None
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
                    vec!["A".into(), "B".into()],
                    vec!["1".into(), "two words".into()],
                ]),
            ]
        );
    }

    #[test]
    fn text_alone() {
        assert_eq!(
            plain_text("<p>One</p><p>two &amp; <b>three</b></p>"),
            "One two & three"
        );
    }
}

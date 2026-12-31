//! The colours: Catppuccin Frappé, as vimtracker and gmuse have it. They are exact values rather
//! than the terminal's named colours, so the program looks the same whatever the terminal's theme.

use ratatui::style::{Color, Modifier, Style};

pub(crate) const MAUVE: Color = Color::Rgb(0xca, 0x9e, 0xe6);
pub(crate) const RED: Color = Color::Rgb(0xe7, 0x82, 0x84);
pub(crate) const GREEN: Color = Color::Rgb(0xa6, 0xd1, 0x89);
pub(crate) const SKY: Color = Color::Rgb(0x99, 0xd1, 0xdb);
/// What's found by a search: sky, three parts in ten over the base.
pub(crate) const FOUND: Color = Color::Rgb(0x4f, 0x63, 0x73);
pub(crate) const BLUE: Color = Color::Rgb(0x8c, 0xaa, 0xee);
pub(crate) const LAVENDER: Color = Color::Rgb(0xba, 0xbb, 0xf1);
pub(crate) const TEXT: Color = Color::Rgb(0xc6, 0xd0, 0xf5);
pub(crate) const OVERLAY2: Color = Color::Rgb(0x94, 0x9c, 0xbb);
pub(crate) const OVERLAY0: Color = Color::Rgb(0x73, 0x79, 0x94);
pub(crate) const SURFACE0: Color = Color::Rgb(0x41, 0x45, 0x59);
pub(crate) const BASE: Color = Color::Rgb(0x30, 0x34, 0x46);
pub(crate) const MANTLE: Color = Color::Rgb(0x29, 0x2c, 0x3c);

pub(crate) const ACCENT: Color = MAUVE;
pub(crate) const LINK: Color = BLUE;
pub(crate) const CODE: Color = GREEN;
/// Mathematics, in a line of text and set apart.
pub(crate) const MATH: Color = YELLOW;
pub(crate) const PEACH: Color = Color::Rgb(0xef, 0x9f, 0x76);
pub(crate) const YELLOW: Color = Color::Rgb(0xe5, 0xc8, 0x90);
pub(crate) const TEAL: Color = Color::Rgb(0x81, 0xc8, 0xbe);
pub(crate) const PINK: Color = Color::Rgb(0xf4, 0xb8, 0xe4);

/// A word of code in its colour, as Catppuccin gives them to an editor.
pub(crate) fn token(token: vr_core::doc::Token) -> Style {
    use vr_core::doc::Token;
    let colour = match token {
        Token::Keyword => MAUVE,
        Token::Type => YELLOW,
        Token::Function => BLUE,
        Token::Builtin | Token::Deleted => RED,
        Token::Property => TEAL,
        Token::String | Token::Inserted => GREEN,
        Token::Number | Token::Constant => PEACH,
        Token::Comment | Token::Punctuation => OVERLAY2,
        Token::Preprocessor => PINK,
        Token::Operator => SKY,
    };
    match token {
        Token::Comment => Style::new().fg(colour).add_modifier(Modifier::ITALIC),
        _ => Style::new().fg(colour),
    }
}
pub(crate) const WARN: Color = RED;

/// The window's own colours, under everything.
pub(crate) fn base() -> Style {
    Style::new().fg(TEXT).bg(BASE)
}

/// Text beside the text that matters: ages, bars, markers, the line at the bottom.
pub(crate) fn faint() -> Style {
    Style::new().fg(OVERLAY2)
}

/// A post that has been read.
pub(crate) fn read() -> Style {
    Style::new().fg(OVERLAY0)
}

/// The line the cursor is on.
pub(crate) fn cursor() -> Style {
    Style::new().bg(SURFACE0)
}

pub(crate) fn heading() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}

/// A subscription's title in the outline.
pub(crate) fn feed() -> Style {
    Style::new().fg(LAVENDER).add_modifier(Modifier::BOLD)
}

pub(crate) fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

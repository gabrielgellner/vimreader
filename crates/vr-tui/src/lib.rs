//! vimreader's terminal program: an outline of subscriptions to move around in with Vim's keys,
//! and a reader for one post.
//!
//! - [`app`]: the program's state and what each key does. It draws into any ratatui frame, so the
//!   tests run it with no terminal.
//! - [`layout`]: a post's blocks wrapped to a column of text.
//! - [`graphics`]: pictures, with kitty's graphics protocol.
//! - `reader`: one post laid out to read, and the cursor that moves through it.
//! - [`jobs`]: fetching, on threads of its own.
//! - [`run`]: the terminal, and the loop that reads keys and draws.

pub mod app;
pub mod graphics;
mod hints;
pub mod jobs;
mod jump;
pub mod layout;
mod picker;
mod reader;
pub mod run;
mod theme;

use std::path::PathBuf;

/// The folder the database is kept in: `VIMREADER_DATA`, or `vimreader` in the XDG data folder.
pub fn data_folder() -> PathBuf {
    let from = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    from("VIMREADER_DATA")
        .or_else(|| from("XDG_DATA_HOME").map(|folder| folder.join("vimreader")))
        .or_else(|| from("HOME").map(|home| home.join(".local/share/vimreader")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Where `feeds.toml` is: `VIMREADER_FEEDS`, or in `vimreader` in the XDG config folder.
pub fn feeds_file() -> PathBuf {
    let from = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    from("VIMREADER_FEEDS")
        .or_else(|| from("XDG_CONFIG_HOME").map(|folder| folder.join("vimreader/feeds.toml")))
        .or_else(|| from("HOME").map(|home| home.join(".config/vimreader/feeds.toml")))
        .unwrap_or_else(|| PathBuf::from("feeds.toml"))
}

//! What vimreader knows without a terminal: the subscriptions and their posts on disk, how a feed
//! is fetched and found, and a post's HTML as blocks a reader can lay out.
//!
//! - [`store`]: the SQLite file. Feeds, posts, what has been read and how far.
//! - [`fetch`]: HTTP, feed parsing, and finding a site's feed from its address.
//! - [`opml`]: a list of subscriptions from another reader.
//! - [`subs`]: `feeds.toml`, the subscriptions as a file to edit by hand.
//! - [`elsewhere`]: the sites the subscribed blogs link to, counted from their posts.
//! - [`taste`]: what the reader's ratings say about a link not yet read.
//! - [`math`]: an equation's TeX as text a terminal can show.
//! - [`doc`]: a post's HTML as headings, paragraphs, quotes, lists, code and images.

pub mod dict;
pub mod doc;
pub mod elsewhere;
pub mod fetch;
pub mod math;
pub mod opml;
pub mod store;
pub mod subs;
pub mod taste;

/// Seconds since 1970, now.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

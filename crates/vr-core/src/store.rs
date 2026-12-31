//! The SQLite file everything is kept in. One connection, used from the thread that owns the
//! [`Store`]: fetching happens elsewhere and hands its results back to be written here.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::elsewhere::Listed;
use crate::fetch::Fetched;
use crate::taste::Rated;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("couldn't make {0}: {1}")]
    Folder(String, std::io::Error),
}

type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone)]
pub struct Feed {
    pub id: i64,
    pub url: String,
    pub site_url: Option<String>,
    pub title: String,
    /// The address it was subscribed to by, as `feeds.toml` has it: a site's, or the feed's own.
    pub source: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// Why the last fetch failed, if it did.
    pub last_error: Option<String>,
    /// Whether its posts are read from their own pages, when `feeds.toml` says. When it
    /// doesn't, they are if the feed looks to carry summaries.
    pub full_text: Option<bool>,
    pub level: Level,
    /// When its trial began, for one that's on trial.
    pub trial: Option<i64>,
}

/// A post without its text, for lists.
#[derive(Debug, Clone)]
pub struct PostHead {
    pub id: i64,
    pub feed_id: i64,
    pub title: String,
    pub url: Option<String>,
    pub published: i64,
    pub read: bool,
    /// How many words its text has, when the text that's here is all of it or near enough
    /// to say.
    pub words: Option<usize>,
    /// Whether it's cut off in the feed and on its own page too, so the rest can't be read
    /// here: a post for those who pay, or a page that gave no article.
    pub stub: bool,
}

#[derive(Debug, Clone)]
pub struct Post {
    pub head: PostHead,
    pub author: Option<String>,
    pub html: String,
    /// The article from the post's own page, once it has been fetched, for a feed that only
    /// carries a summary.
    pub full_html: Option<String>,
    /// Where the reader was when it was last closed: the number of the block at the window's top,
    /// counted from 0, and in its fraction how far through that block. A place kept this way
    /// holds when the window's width changes and when pictures arrive.
    pub position: f64,
}

pub struct Store {
    conn: Connection,
}

/// How much of a blog reaches the outline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Above everything else, in a fixed order, with every post shown until it's read.
    Pinned,
    /// Sorted by its last post, with its latest few shown.
    #[default]
    Normal,
    /// Under the others, on one line until it's opened.
    Quiet,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Pinned => "pinned",
            Level::Normal => "normal",
            Level::Quiet => "quiet",
        }
    }

    /// The level a name is for. Anything else is the usual one.
    pub fn named(name: &str) -> Self {
        match name.trim().to_lowercase().as_str() {
            "pinned" => Level::Pinned,
            "quiet" => Level::Quiet,
            _ => Level::Normal,
        }
    }

    /// One level up, towards pinned, or one down, towards quiet.
    pub fn moved(self, up: bool) -> Self {
        match (self, up) {
            (Level::Quiet, true) | (Level::Pinned, false) => Level::Normal,
            (_, true) => Level::Pinned,
            (_, false) => Level::Quiet,
        }
    }
}

/// A post a search found.
#[derive(Debug, Clone)]
pub struct Hit {
    pub head: PostHead,
    pub feed_title: String,
    /// The words around the match in the post's text, with `\u{1}` before each matched word
    /// and `\u{2}` after it.
    pub snippet: String,
}

/// How far into a post, in blocks, it has to be left to be on the shelf without being asked:
/// past a glance at how it starts.
pub const SHELF_FROM: f64 = 3.0;

/// A feed whose longest post is shorter than this, in bytes of HTML, carries summaries.
pub const SUMMARY_FEED: usize = 1500;

/// A post as far as what it links to goes.
#[derive(Debug, Clone)]
pub struct Linking {
    pub feed_id: i64,
    pub title: String,
    pub published: i64,
    pub read: bool,
    pub html: String,
}

/// How long a site found to have no feed is taken to have none, in seconds: thirty days.
const CHECK_KEPT: i64 = 30 * 24 * 60 * 60;

/// How long an opened link is remembered, in seconds: a year.
const OPENED_KEPT: i64 = 365 * 24 * 60 * 60;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS feeds (
    id            INTEGER PRIMARY KEY,
    url           TEXT NOT NULL UNIQUE,
    site_url      TEXT,
    title         TEXT NOT NULL,
    etag          TEXT,
    last_modified TEXT,
    last_fetched  INTEGER,
    last_error    TEXT,
    added         INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS posts (
    id        INTEGER PRIMARY KEY,
    feed_id   INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    guid      TEXT NOT NULL,
    url       TEXT,
    title     TEXT NOT NULL,
    author    TEXT,
    published INTEGER NOT NULL,
    html      TEXT NOT NULL,
    read_at   INTEGER,
    position  REAL NOT NULL DEFAULT 0,
    UNIQUE (feed_id, guid)
);
CREATE INDEX IF NOT EXISTS posts_by_feed ON posts (feed_id, published DESC);
CREATE VIRTUAL TABLE IF NOT EXISTS posts_fts USING fts5(
    title, body, tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS posts_unindex AFTER DELETE ON posts BEGIN
    DELETE FROM posts_fts WHERE rowid = old.id;
END;
CREATE TABLE IF NOT EXISTS checked (
    site TEXT PRIMARY KEY,
    feed TEXT NOT NULL,
    at   INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS rolls (
    feed_id INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    url     TEXT NOT NULL,
    feed    TEXT,
    title   TEXT NOT NULL,
    note    TEXT,
    PRIMARY KEY (feed_id, url)
);
CREATE TABLE IF NOT EXISTS rolled (
    feed_id INTEGER PRIMARY KEY REFERENCES feeds(id) ON DELETE CASCADE,
    at      INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS passed (
    site TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS opened (
    url TEXT PRIMARY KEY,
    at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS rated (
    url   TEXT PRIMARY KEY,
    site  TEXT NOT NULL,
    title TEXT NOT NULL,
    liked INTEGER NOT NULL,
    at    INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS settings (
    name  TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| StoreError::Folder(folder.display().to_string(), e))?;
        }
        Self::set_up(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::set_up(Connection::open_in_memory()?)
    }

    fn set_up(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        // Columns added since the first databases were made.
        for (table, column) in [
            ("feeds", "source"),
            ("posts", "full_html"),
            ("feeds", "full_text"),
            ("posts", "full_tried"),
            ("posts", "indexed"),
            ("feeds", "level"),
            ("feeds", "trial"),
            ("posts", "shelved"),
            ("posts", "words"),
            ("posts", "stub"),
        ] {
            let there = conn
                .prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2")?
                .exists([table, column])?;
            if !there {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT"))?;
            }
        }
        Ok(Self { conn })
    }

    /// Subscribes to a feed, or returns the subscription there already is. The flag says whether
    /// it's new. `source` is the address it was asked for by, when that isn't the feed's own.
    pub fn add_feed(
        &self,
        url: &str,
        title: &str,
        site_url: Option<&str>,
        source: Option<&str>,
    ) -> Result<(i64, bool)> {
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT id FROM feeds WHERE url = ?1", [url], |row| {
                row.get(0)
            })
            .optional()?;
        if let Some(id) = existing {
            return Ok((id, false));
        }
        self.conn.execute(
            "INSERT INTO feeds (url, title, site_url, source, added) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![url, title, site_url, source, crate::now()],
        )?;
        Ok((self.conn.last_insert_rowid(), true))
    }

    pub fn remove_feed(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM feeds WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn feeds(&self) -> Result<Vec<Feed>> {
        let mut statement = self.conn.prepare(
            "SELECT id, url, site_url, title, etag, last_modified, last_error, source, full_text,
                    level, trial
             FROM feeds",
        )?;
        let feeds = statement
            .query_map([], |row| {
                Ok(Feed {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    site_url: row.get(2)?,
                    title: row.get(3)?,
                    etag: row.get(4)?,
                    last_modified: row.get(5)?,
                    last_error: row.get(6)?,
                    source: row.get(7)?,
                    full_text: row
                        .get::<_, Option<String>>(8)?
                        .map(|choice| choice == "yes"),
                    level: row
                        .get::<_, Option<String>>(9)?
                        .map_or(Level::Normal, |name| Level::named(&name)),
                    trial: row
                        .get::<_, Option<String>>(10)?
                        .and_then(|began| began.parse().ok()),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(feeds)
    }

    /// Every post's head, newest first.
    pub fn post_heads(&self) -> Result<Vec<PostHead>> {
        self.measure()?;
        let mut statement = self.conn.prepare(
            "SELECT id, feed_id, title, url, published, read_at IS NOT NULL, words, stub
             FROM posts ORDER BY published DESC, id DESC",
        )?;
        let heads = statement
            .query_map([], head_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(heads)
    }

    pub fn post(&self, id: i64) -> Result<Option<Post>> {
        let post = self
            .conn
            .query_row(
                "SELECT id, feed_id, title, url, published, read_at IS NOT NULL,
                        author, html, position, full_html, words, stub
                 FROM posts WHERE id = ?1",
                [id],
                |row| {
                    Ok(Post {
                        head: head_from_row(row)?,
                        author: row.get(6)?,
                        html: row.get(7)?,
                        position: row.get(8)?,
                        full_html: row.get(9)?,
                    })
                },
            )
            .optional()?;
        Ok(post)
    }

    /// Writes what a fetch brought back and returns how many posts are new. A post seen before
    /// has its title and text brought up to date, and keeps whether it was read. A post with no
    /// date, or one in the future, is dated `now`.
    pub fn save_fetch(&mut self, feed_id: i64, fetched: &Fetched, now: i64) -> Result<usize> {
        let transaction = self.conn.transaction()?;
        let mut new = 0;
        {
            let mut known =
                transaction.prepare("SELECT 1 FROM posts WHERE feed_id = ?1 AND guid = ?2")?;
            let mut insert = transaction.prepare(
                "INSERT INTO posts (feed_id, guid, url, title, author, published, html)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            let mut update = transaction.prepare(
                "UPDATE posts SET url = ?3, title = ?4, author = ?5, html = ?6,
                        indexed = CASE WHEN title = ?4 AND html = ?6 THEN indexed END,
                        words = CASE WHEN html = ?6 THEN words END
                 WHERE feed_id = ?1 AND guid = ?2",
            )?;
            for post in &fetched.posts {
                if known.exists(params![feed_id, post.guid])? {
                    update.execute(params![
                        feed_id,
                        post.guid,
                        post.url,
                        post.title,
                        post.author,
                        post.html
                    ])?;
                } else {
                    let published = post.published.filter(|&at| at <= now).unwrap_or(now);
                    insert.execute(params![
                        feed_id,
                        post.guid,
                        post.url,
                        post.title,
                        post.author,
                        published,
                        post.html
                    ])?;
                    new += 1;
                }
            }
            transaction.execute(
                "UPDATE feeds SET etag = ?2, last_modified = ?3, last_fetched = ?4,
                        last_error = NULL, site_url = COALESCE(?5, site_url)
                 WHERE id = ?1",
                params![
                    feed_id,
                    fetched.etag,
                    fetched.last_modified,
                    now,
                    fetched.site_url
                ],
            )?;
        }
        transaction.commit()?;
        Ok(new)
    }

    /// A fetch that found nothing new, or failed with `error`.
    pub fn note_fetch(&self, feed_id: i64, error: Option<&str>, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE feeds SET last_fetched = ?2, last_error = ?3 WHERE id = ?1",
            params![feed_id, now, error],
        )?;
        Ok(())
    }

    pub fn set_title(&self, feed_id: i64, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE feeds SET title = ?2 WHERE id = ?1",
            params![feed_id, title],
        )?;
        Ok(())
    }

    pub fn set_read(&self, post_id: i64, read: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE posts SET read_at = ?2 WHERE id = ?1",
            params![post_id, read.then(crate::now)],
        )?;
        Ok(())
    }

    /// Keeps the article fetched from a post's own page.
    pub fn set_full(&self, post_id: i64, html: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE posts SET full_html = ?2, indexed = NULL, words = NULL WHERE id = ?1",
            params![post_id, html],
        )?;
        Ok(())
    }

    /// Forgets the articles taken from the pages of a feed's posts, and which pages gave
    /// none, so they're read from their pages again. Returns how many posts that is.
    pub fn forget_full(&self, feed_id: i64) -> Result<usize> {
        let forgotten = self.conn.execute(
            "UPDATE posts SET full_html = NULL, full_tried = NULL, indexed = NULL, words = NULL
             WHERE feed_id = ?1 AND (full_html IS NOT NULL OR full_tried IS NOT NULL)",
            [feed_id],
        )?;
        Ok(forgotten)
    }

    /// Notes that a post's page was fetched and no article found on it, so it isn't fetched
    /// ahead again.
    pub fn set_full_tried(&self, post_id: i64, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE posts SET full_tried = ?2, words = NULL WHERE id = ?1",
            params![post_id, now.to_string()],
        )?;
        Ok(())
    }

    /// The posts put aside to read later, the last put there first: those shelved by hand,
    /// and those left part-way down, which are there without being asked. A post taken off
    /// by hand stays off.
    pub fn shelf(&self) -> Result<Vec<PostHead>> {
        let mut statement = self.conn.prepare(
            "SELECT id, feed_id, title, url, published, read_at IS NOT NULL, words, stub
             FROM posts
             WHERE (shelved IS NULL AND position >= ?1)
                OR (shelved IS NOT NULL AND shelved != 'off')
             ORDER BY COALESCE(CAST(NULLIF(shelved, 'off') AS INTEGER), read_at, 0) DESC,
                      id DESC",
        )?;
        let heads = statement
            .query_map([SHELF_FROM], head_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(heads)
    }

    /// Puts a post on the shelf, takes it off to stay off, or with nothing leaves it to
    /// where it was read to.
    pub fn set_shelved(&self, post_id: i64, shelved: Option<bool>, now: i64) -> Result<()> {
        let shelved = shelved.map(|on| if on { now.to_string() } else { "off".into() });
        self.conn.execute(
            "UPDATE posts SET shelved = ?2 WHERE id = ?1",
            params![post_id, shelved],
        )?;
        Ok(())
    }

    pub fn set_level(&self, feed_id: i64, level: Level) -> Result<()> {
        self.conn.execute(
            "UPDATE feeds SET level = ?2 WHERE id = ?1",
            params![feed_id, level.name()],
        )?;
        Ok(())
    }

    /// Puts a feed on trial from a time, or ends its trial with none.
    pub fn set_trial(&self, feed_id: i64, began: Option<i64>) -> Result<()> {
        self.conn.execute(
            "UPDATE feeds SET trial = ?2 WHERE id = ?1",
            params![feed_id, began.map(|began| began.to_string())],
        )?;
        Ok(())
    }

    /// Whether any of a feed's posts was opened after a time.
    pub fn read_since(&self, feed_id: i64, since: i64) -> Result<bool> {
        let read = self
            .conn
            .prepare("SELECT 1 FROM posts WHERE feed_id = ?1 AND read_at > ?2")?
            .exists(params![feed_id, since])?;
        Ok(read)
    }

    /// What `feeds.toml` says of reading a feed's posts from their pages, or that it says
    /// nothing.
    pub fn set_full_text(&self, feed_id: i64, choice: Option<bool>) -> Result<()> {
        let choice = choice.map(|yes| if yes { "yes" } else { "no" });
        self.conn.execute(
            "UPDATE feeds SET full_text = ?2 WHERE id = ?1",
            params![feed_id, choice],
        )?;
        Ok(())
    }

    /// Whether a feed's posts are read from their own pages: as `feeds.toml` says, or else
    /// when the longest text any of them came with is too short to be a post.
    pub fn reads_pages(&self, feed_id: i64) -> Result<bool> {
        let choice: Option<String> = self.conn.query_row(
            "SELECT full_text FROM feeds WHERE id = ?1",
            [feed_id],
            |row| row.get(0),
        )?;
        Ok(match choice.as_deref() {
            Some(choice) => choice == "yes",
            None => self.longest_text(feed_id)? < SUMMARY_FEED,
        })
    }

    /// The newest few of a feed's posts whose pages are worth fetching for their articles and
    /// haven't been: all of them in a feed of summaries, and in a feed of whole posts those
    /// that break off. Each with its page's address.
    pub fn articles_wanted(&self, feed_id: i64, newest: usize) -> Result<Vec<(i64, String)>> {
        let choice: Option<String> = self.conn.query_row(
            "SELECT full_text FROM feeds WHERE id = ?1",
            [feed_id],
            |row| row.get(0),
        )?;
        if choice.as_deref() == Some("no") {
            return Ok(Vec::new());
        }
        let every = self.reads_pages(feed_id)?;
        let mut statement = self.conn.prepare(
            "SELECT id, url, html, full_html IS NULL AND full_tried IS NULL FROM posts
             WHERE feed_id = ?1 ORDER BY published DESC, id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![feed_id, newest as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
            ))
        })?;
        let mut wanted = Vec::new();
        for row in rows {
            let (id, url, html, missing) = row?;
            if let Some(url) = url
                && missing
                && (every || crate::doc::breaks_off(&html))
            {
                wanted.push((id, url));
            }
        }
        Ok(wanted)
    }

    /// Counts the words of every post fetched or changed since it was last done, and says
    /// which are stubs. The first time, that's all of them.
    fn measure(&self) -> Result<()> {
        let mut pending = self.conn.prepare(
            "SELECT id, feed_id, html, full_html, full_tried IS NOT NULL FROM posts
             WHERE words IS NULL",
        )?;
        let rows = pending.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?;
        let rows: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        let mut summaries: std::collections::HashMap<i64, bool> = Default::default();
        for (id, feed_id, html, full, tried) in rows {
            let summary = match summaries.get(&feed_id) {
                Some(&summary) => summary,
                None => {
                    let summary = self.reads_pages(feed_id)?;
                    summaries.insert(feed_id, summary);
                    summary
                }
            };
            let cut = crate::doc::breaks_off(&html);
            let stub = match &full {
                // Its page was read, and stops where the feed did or says who the rest is for.
                Some(full) => {
                    crate::doc::is_paywalled(full) || (cut && crate::doc::breaks_off(full))
                }
                // Its page gave no article, and the feed hasn't the whole of it.
                None => crate::doc::is_paywalled(&html) || (tried && (cut || summary)),
            };
            // What's still to be read from its page isn't counted: the feed's part of it
            // would say a minute for an hour's reading.
            let whole = full.is_some() || !(cut || summary);
            let text = crate::doc::plain_text(full.as_deref().unwrap_or(&html));
            let words = match whole && !stub {
                true => text.split_whitespace().count(),
                false => 0,
            };
            self.conn.execute(
                "UPDATE posts SET words = ?2, stub = ?3 WHERE id = ?1",
                params![id, words.to_string(), if stub { "1" } else { "0" }],
            )?;
        }
        Ok(())
    }

    /// The length of the longest text any of a feed's posts came with. A feed whose longest is
    /// short carries summaries, not articles.
    pub fn longest_text(&self, feed_id: i64) -> Result<usize> {
        let longest: Option<i64> = self.conn.query_row(
            "SELECT max(length(html)) FROM posts WHERE feed_id = ?1",
            [feed_id],
            |row| row.get(0),
        )?;
        Ok(longest.unwrap_or(0) as usize)
    }

    /// Brings the index of every post's words up to date with the posts: those fetched or
    /// changed since it was last done. The first time, that's all of them.
    fn index(&mut self) -> Result<()> {
        let transaction = self.conn.transaction()?;
        {
            let mut pending = transaction.prepare(
                "SELECT id, title, COALESCE(full_html, html) FROM posts WHERE indexed IS NULL",
            )?;
            let mut forget = transaction.prepare("DELETE FROM posts_fts WHERE rowid = ?1")?;
            let mut add = transaction
                .prepare("INSERT INTO posts_fts (rowid, title, body) VALUES (?1, ?2, ?3)")?;
            let mut done = transaction.prepare("UPDATE posts SET indexed = '1' WHERE id = ?1")?;
            let mut rows = pending.query([])?;
            while let Some(row) = rows.next()? {
                let (id, title, html): (i64, String, String) =
                    (row.get(0)?, row.get(1)?, row.get(2)?);
                forget.execute([id])?;
                add.execute(params![id, title, crate::doc::plain_text(&html)])?;
                done.execute([id])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// The posts that have every word asked for, in their title or their text, the best
    /// match first. A word matches the words it starts, so `feed` finds `feeds`.
    pub fn search(&mut self, words: &str, most: usize) -> Result<Vec<Hit>> {
        self.index()?;
        // Each word as a quoted string, so nothing typed is taken for the index's own syntax.
        let query: Vec<String> = words
            .split_whitespace()
            .map(|word| word.replace('"', ""))
            .filter(|word| !word.is_empty())
            .map(|word| format!("\"{word}\"*"))
            .collect();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT p.id, p.feed_id, p.title, p.url, p.published, p.read_at IS NOT NULL,
                    f.title, snippet(posts_fts, 1, char(1), char(2), '…', 24),
                    p.words, p.stub
             FROM posts_fts
             JOIN posts p ON p.id = posts_fts.rowid
             JOIN feeds f ON f.id = p.feed_id
             WHERE posts_fts MATCH ?1
             ORDER BY bm25(posts_fts, 8.0, 1.0), p.published DESC
             LIMIT ?2",
        )?;
        let hits = statement
            .query_map(params![query.join(" "), most as i64], |row| {
                Ok(Hit {
                    head: head_from_row(row)?,
                    feed_title: row.get(6)?,
                    snippet: row.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(hits)
    }

    /// What `:set` was last given for an option, if it ever was.
    pub fn setting(&self, name: &str) -> Result<Option<String>> {
        let mut statement = self
            .conn
            .prepare("SELECT value FROM settings WHERE name = ?1")?;
        let mut rows = statement.query_map([name], |row| row.get(0))?;
        Ok(rows.next().transpose()?)
    }

    pub fn set_setting(&self, name: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (name, value) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            params![name, value],
        )?;
        Ok(())
    }

    /// Every post, as what it links to is counted from: its text, whole where that was fetched.
    pub fn linking(&self) -> Result<Vec<Linking>> {
        let mut statement = self.conn.prepare(
            "SELECT feed_id, title, published, read_at IS NOT NULL,
                    COALESCE(NULLIF(full_html, ''), html)
             FROM posts",
        )?;
        let posts = statement
            .query_map([], |row| {
                Ok(Linking {
                    feed_id: row.get(0)?,
                    title: row.get(1)?,
                    published: row.get(2)?,
                    read: row.get(3)?,
                    html: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(posts)
    }

    /// Notes whether a site was found to have a feed, and where.
    pub fn set_checked(&self, site: &str, feed: Option<&str>, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO checked (site, feed, at) VALUES (?1, ?2, ?3)
             ON CONFLICT (site) DO UPDATE SET feed = excluded.feed, at = excluded.at",
            params![site, feed.unwrap_or(""), now],
        )?;
        Ok(())
    }

    /// The sites looked at for a feed, each with the feed's address or none. One found to
    /// have none is forgotten after a while, and so looked at again: sites change, and a
    /// fetch can fail for a day.
    pub fn checked(&self, now: i64) -> Result<std::collections::HashMap<String, Option<String>>> {
        let mut statement = self
            .conn
            .prepare("SELECT site, feed FROM checked WHERE feed != '' OR at > ?1")?;
        let sites = statement
            .query_map([now - CHECK_KEPT], |row| {
                let feed: String = row.get(1)?;
                Ok((row.get(0)?, (!feed.is_empty()).then_some(feed)))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(sites)
    }

    /// Keeps what a blog's blogroll lists, in place of what it listed before, and notes that
    /// it was looked for: one with no blogroll lists nothing.
    pub fn set_roll(&mut self, feed_id: i64, listed: &[Listed], now: i64) -> Result<()> {
        let transaction = self.conn.transaction()?;
        transaction.execute("DELETE FROM rolls WHERE feed_id = ?1", [feed_id])?;
        for one in listed {
            transaction.execute(
                "INSERT OR IGNORE INTO rolls (feed_id, url, feed, title, note)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![feed_id, one.url, one.feed, one.title, one.note],
            )?;
        }
        transaction.execute(
            "INSERT INTO rolled (feed_id, at) VALUES (?1, ?2)
             ON CONFLICT (feed_id) DO UPDATE SET at = excluded.at",
            params![feed_id, now],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// What every blog's blogroll lists, each with the blog whose it is.
    pub fn rolls(&self) -> Result<Vec<(i64, Listed)>> {
        let mut statement = self
            .conn
            .prepare("SELECT feed_id, url, feed, title, note FROM rolls ORDER BY rowid")?;
        let rolls = statement
            .query_map([], |row| {
                let listed = Listed {
                    url: row.get(1)?,
                    feed: row.get(2)?,
                    title: row.get(3)?,
                    note: row.get(4)?,
                };
                Ok((row.get(0)?, listed))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rolls)
    }

    /// The blogs whose blogrolls were looked for lately, and needn't be again yet.
    pub fn rolled(&self, now: i64) -> Result<std::collections::HashSet<i64>> {
        let mut statement = self
            .conn
            .prepare("SELECT feed_id FROM rolled WHERE at > ?1")?;
        let feeds = statement
            .query_map([now - CHECK_KEPT], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(feeds)
    }

    /// Passes a site over: it's not suggested again.
    pub fn set_passed(&self, site: &str) -> Result<()> {
        self.conn
            .execute("INSERT OR IGNORE INTO passed (site) VALUES (?1)", [site])?;
        Ok(())
    }

    /// The sites passed over.
    pub fn passed(&self) -> Result<std::collections::HashSet<String>> {
        let mut statement = self.conn.prepare("SELECT site FROM passed")?;
        let sites = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(sites)
    }

    /// Notes that a link from a source was opened, so the queue doesn't offer it again. What
    /// was opened long ago is forgotten: no source still lists it.
    pub fn set_opened(&self, url: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO opened (url, at) VALUES (?1, ?2)
             ON CONFLICT (url) DO UPDATE SET at = excluded.at",
            params![url, now],
        )?;
        self.conn
            .execute("DELETE FROM opened WHERE at < ?1", [now - OPENED_KEPT])?;
        Ok(())
    }

    /// The links from sources that have been opened.
    pub fn opened(&self) -> Result<std::collections::HashSet<String>> {
        let mut statement = self.conn.prepare("SELECT url FROM opened")?;
        let urls = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(urls)
    }

    /// Keeps what the reader said of a link, or with `None` forgets it.
    pub fn set_rated(&self, rated: &Rated, liked: Option<bool>, now: i64) -> Result<()> {
        match liked {
            Some(liked) => self.conn.execute(
                "INSERT INTO rated (url, site, title, liked, at) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (url) DO UPDATE SET liked = excluded.liked, at = excluded.at",
                params![rated.url, rated.site, rated.title, liked, now],
            )?,
            None => self
                .conn
                .execute("DELETE FROM rated WHERE url = ?1", [&rated.url])?,
        };
        Ok(())
    }

    /// Every link the reader has rated, the first rated first.
    pub fn rated(&self) -> Result<Vec<Rated>> {
        let mut statement = self
            .conn
            .prepare("SELECT url, site, title, liked FROM rated ORDER BY at, url")?;
        let rated = statement
            .query_map([], |row| {
                Ok(Rated {
                    url: row.get(0)?,
                    site: row.get(1)?,
                    title: row.get(2)?,
                    liked: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rated)
    }

    pub fn set_position(&self, post_id: i64, position: f64) -> Result<()> {
        self.conn.execute(
            "UPDATE posts SET position = ?2 WHERE id = ?1",
            params![post_id, position.max(0.0)],
        )?;
        Ok(())
    }
}

fn head_from_row(row: &rusqlite::Row) -> rusqlite::Result<PostHead> {
    Ok(PostHead {
        id: row.get(0)?,
        feed_id: row.get(1)?,
        title: row.get(2)?,
        url: row.get(3)?,
        published: row.get(4)?,
        read: row.get(5)?,
        words: row
            .get::<_, Option<String>>("words")?
            .and_then(|words| words.parse().ok())
            .filter(|&words| words > 0),
        stub: row.get::<_, Option<String>>("stub")?.as_deref() == Some("1"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{Fetched, NewPost};

    fn post(guid: &str, title: &str, published: Option<i64>) -> NewPost {
        NewPost {
            guid: guid.into(),
            url: None,
            title: title.into(),
            author: None,
            published,
            html: "<p>text</p>".into(),
        }
    }

    #[test]
    fn a_blogroll_is_kept_until_looked_for_again() {
        let mut store = Store::in_memory().unwrap();
        let (feed, _) = store
            .add_feed("https://a.example/f", "A blog", None, None)
            .unwrap();
        let listed = |url: &str| Listed {
            url: url.into(),
            title: "B".into(),
            ..Default::default()
        };
        assert!(store.rolled(100).unwrap().is_empty());
        let both = [listed("https://b.example/"), listed("https://c.example/")];
        store.set_roll(feed, &both, 100).unwrap();
        assert_eq!(store.rolls().unwrap().len(), 2);
        assert!(store.rolled(200).unwrap().contains(&feed));
        assert!(store.rolled(100 + CHECK_KEPT + 1).unwrap().is_empty());
        store.set_roll(feed, &both[..1], 300).unwrap();
        assert_eq!(store.rolls().unwrap(), [(feed, both[0].clone())]);
        store.remove_feed(feed).unwrap();
        assert!(store.rolls().unwrap().is_empty());
    }

    #[test]
    fn a_feed_s_articles_are_forgotten_to_be_read_again() {
        let mut store = Store::in_memory().unwrap();
        let (feed, _) = store
            .add_feed("https://a.example/f", "A blog", None, None)
            .unwrap();
        let fetched = Fetched {
            posts: vec![post("1", "One", Some(1)), post("2", "Two", Some(2))],
            ..Default::default()
        };
        store.save_fetch(feed, &fetched, 10).unwrap();
        let heads = store.post_heads().unwrap();
        store
            .set_full(heads[0].id, "<p>The whole of it.</p>")
            .unwrap();
        store.set_full_tried(heads[1].id, 20).unwrap();
        assert_eq!(store.forget_full(feed).unwrap(), 2);
        assert_eq!(store.post(heads[0].id).unwrap().unwrap().full_html, None);
        assert_eq!(store.forget_full(feed).unwrap(), 0);
    }

    #[test]
    fn a_rating_is_kept_changed_and_forgotten() {
        let store = Store::in_memory().unwrap();
        let mut one = Rated {
            url: "https://a.example/one".into(),
            site: "a.example".into(),
            title: "One".into(),
            liked: true,
        };
        store.set_rated(&one, Some(true), 10).unwrap();
        assert_eq!(store.rated().unwrap(), [one.clone()]);
        store.set_rated(&one, Some(false), 20).unwrap();
        one.liked = false;
        assert_eq!(store.rated().unwrap(), [one.clone()]);
        store.set_rated(&one, None, 30).unwrap();
        assert!(store.rated().unwrap().is_empty());
    }

    #[test]
    fn a_post_s_words_are_counted_and_a_stub_is_known() {
        let mut store = Store::in_memory().unwrap();
        let with = |guid: &str, html: &str| NewPost {
            html: html.into(),
            ..post(guid, guid, Some(1))
        };
        let (feed, _) = store
            .add_feed("https://a.example/f", "A blog", None, None)
            .unwrap();
        let long = format!("<p>{}</p>", "word ".repeat(500));
        let fetched = Fetched {
            posts: vec![
                with("whole", &long),
                with(
                    "cut",
                    &format!("{long}<p>It begins… <a>Continue reading</a></p>"),
                ),
            ],
            ..Default::default()
        };
        store.save_fetch(feed, &fetched, 10).unwrap();
        let head = |store: &Store, title: &str| {
            let heads = store.post_heads().unwrap();
            heads.into_iter().find(|head| head.title == title).unwrap()
        };
        assert_eq!(head(&store, "whole").words, Some(500));
        // The rest is on its page, not yet read: how long it is isn't known.
        let cut = head(&store, "cut");
        assert_eq!((cut.words, cut.stub), (None, false));
        // Its page gave nothing.
        store.set_full_tried(cut.id, 20).unwrap();
        assert!(head(&store, "cut").stub);
        // Its page gave the whole of it.
        store.set_full(cut.id, &format!("{long}{long}")).unwrap();
        let whole = head(&store, "cut");
        assert_eq!((whole.words, whole.stub), (Some(1000), false));
        // Its page stops where the rest is for those who pay.
        let paid = format!("{long}<p>This post is for paid subscribers</p>");
        store.set_full(cut.id, &paid).unwrap();
        let paid = head(&store, "cut");
        assert_eq!((paid.words, paid.stub), (None, true));
        // The feed bringing the same text again changes nothing.
        store.save_fetch(feed, &fetched, 30).unwrap();
        assert!(head(&store, "cut").stub);
    }

    #[test]
    fn every_post_is_searched_by_its_words() {
        let mut store = Store::in_memory().unwrap();
        let with = |guid: &str, title: &str, html: &str| NewPost {
            html: html.into(),
            ..post(guid, title, Some(1))
        };
        let (feed, _) = store
            .add_feed("https://a.example/f", "A blog", None, None)
            .unwrap();
        let posts = vec![
            with(
                "1",
                "On feeds",
                "<p>Why people don't use <b>feed</b> readers, at length.</p>",
            ),
            with(
                "2",
                "Lunch",
                "<p>A sandwich. Nothing about readers of feeds, or \"quotes\".</p>",
            ),
            with("3", "Cafés", "<p>Coffee.</p>"),
        ];
        let fetched = Fetched {
            posts,
            ..Default::default()
        };
        store.save_fetch(feed, &fetched, 100).unwrap();
        let titles = |store: &mut Store, words: &str| -> Vec<String> {
            let hits = store.search(words, 10).unwrap();
            hits.into_iter().map(|hit| hit.head.title).collect()
        };
        // In the title counts for more than in the text.
        assert_eq!(titles(&mut store, "feed"), ["On feeds", "Lunch"]);
        assert_eq!(titles(&mut store, "sandwich read"), ["Lunch"]);
        assert_eq!(titles(&mut store, "cafe"), ["Cafés"]);
        assert!(
            titles(&mut store, "\"quotes\" AND (").len() <= 1,
            "nothing typed is syntax"
        );
        assert!(titles(&mut store, "  ").is_empty());
        let hit = &store.search("sandwich", 10).unwrap()[0];
        assert_eq!(hit.feed_title, "A blog");
        assert!(
            hit.snippet.contains("\u{1}sandwich\u{2}"),
            "{}",
            hit.snippet
        );

        // A post's full text is searched once it's there, and a blog that's gone isn't.
        let lunch = hit.head.id;
        store.set_full(lunch, "<p>With pickles.</p>").unwrap();
        assert_eq!(titles(&mut store, "pickles"), ["Lunch"]);
        assert!(titles(&mut store, "sandwich").is_empty());
        store.remove_feed(feed).unwrap();
        assert!(titles(&mut store, "pickles").is_empty());
    }

    #[test]
    fn the_shelf_is_what_was_put_there_and_what_was_left_part_way() {
        let mut store = Store::in_memory().unwrap();
        let (feed, _) = store
            .add_feed("https://a.example/f", "A", None, None)
            .unwrap();
        let posts = (1..=4)
            .map(|n| post(&n.to_string(), &format!("Post {n}"), Some(n)))
            .collect();
        let fetched = Fetched {
            posts,
            ..Default::default()
        };
        store.save_fetch(feed, &fetched, 100).unwrap();
        let id = |store: &Store, title: &str| {
            let heads = store.post_heads().unwrap();
            heads.iter().find(|head| head.title == title).unwrap().id
        };
        let titles = |store: &Store| -> Vec<String> {
            store
                .shelf()
                .unwrap()
                .into_iter()
                .map(|head| head.title)
                .collect()
        };
        assert!(titles(&store).is_empty());
        // Put there by hand, the last first. Left well into it. Only glanced at.
        store
            .set_shelved(id(&store, "Post 1"), Some(true), 200)
            .unwrap();
        store
            .set_shelved(id(&store, "Post 2"), Some(true), 300)
            .unwrap();
        store.set_position(id(&store, "Post 3"), 7.5).unwrap();
        store.set_position(id(&store, "Post 4"), 1.2).unwrap();
        assert_eq!(titles(&store), ["Post 2", "Post 1", "Post 3"]);
        // Taken off by hand, one left part-way stays off. Left alone again, it's back.
        store
            .set_shelved(id(&store, "Post 3"), Some(false), 400)
            .unwrap();
        store.set_shelved(id(&store, "Post 2"), None, 400).unwrap();
        assert_eq!(titles(&store), ["Post 1"]);
        store.set_shelved(id(&store, "Post 3"), None, 400).unwrap();
        assert_eq!(titles(&store), ["Post 1", "Post 3"]);
    }

    #[test]
    fn the_pages_worth_fetching_ahead() {
        let mut store = Store::in_memory().unwrap();
        let with = |guid: &str, published, html: &str| NewPost {
            url: Some(format!("https://a.example/{guid}")),
            html: html.into(),
            ..post(guid, guid, Some(published))
        };
        let long = "<p>word</p>".repeat(200);
        let fetch = |posts| Fetched {
            posts,
            ..Default::default()
        };
        // A feed of summaries: the newest few, whatever they say.
        let (short, _) = store
            .add_feed("https://a.example/s", "S", None, None)
            .unwrap();
        let posts = (1..=5)
            .map(|n| with(&format!("s{n}"), n, "<p>A teaser.</p>"))
            .collect();
        store.save_fetch(short, &fetch(posts), 100).unwrap();
        assert!(store.reads_pages(short).unwrap());
        let wanted = store.articles_wanted(short, 3).unwrap();
        let addresses: Vec<&str> = wanted.iter().map(|(_, url)| &url[..]).collect();
        assert_eq!(
            addresses,
            [
                "https://a.example/s5",
                "https://a.example/s4",
                "https://a.example/s3"
            ]
        );
        // Not one that has its article, nor one whose page had none.
        store.set_full(wanted[0].0, "<p>All of it.</p>").unwrap();
        store.set_full_tried(wanted[1].0, 100).unwrap();
        assert_eq!(store.articles_wanted(short, 3).unwrap().len(), 1);
        // And none when the file says the feed's own text is to be read.
        store.set_full_text(short, Some(false)).unwrap();
        assert!(store.articles_wanted(short, 3).unwrap().is_empty());
        assert!(!store.reads_pages(short).unwrap());

        // A feed of whole posts: only the one that breaks off, unless the file says all.
        let (whole, _) = store
            .add_feed("https://a.example/w", "W", None, None)
            .unwrap();
        let posts = vec![with("w1", 1, &long), with("w2", 2, "<p>It began […]</p>")];
        store.save_fetch(whole, &fetch(posts), 100).unwrap();
        assert!(!store.reads_pages(whole).unwrap());
        let wanted = store.articles_wanted(whole, 3).unwrap();
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].1, "https://a.example/w2");
        store.set_full_text(whole, Some(true)).unwrap();
        assert_eq!(store.articles_wanted(whole, 3).unwrap().len(), 2);
        let feeds = store.feeds().unwrap();
        let choice = |id| feeds.iter().find(|feed| feed.id == id).unwrap().full_text;
        assert_eq!((choice(short), choice(whole)), (Some(false), Some(true)));
    }

    #[test]
    fn a_second_fetch_keeps_what_was_read() {
        let mut store = Store::in_memory().unwrap();
        let (feed, new) = store
            .add_feed("https://a.example/feed", "A", None, None)
            .unwrap();
        assert!(new);
        assert_eq!(
            store
                .add_feed("https://a.example/feed", "A", None, None)
                .unwrap(),
            (feed, false)
        );

        let mut fetched = Fetched {
            posts: vec![post("1", "One", Some(100))],
            ..Default::default()
        };
        assert_eq!(store.save_fetch(feed, &fetched, 1000).unwrap(), 1);
        let id = store.post_heads().unwrap()[0].id;
        store.set_read(id, true).unwrap();
        store.set_position(id, 0.5).unwrap();

        fetched.posts[0].title = "One, edited".into();
        fetched.posts.push(post("2", "Two", None));
        fetched.posts.push(post("3", "From the future", Some(5000)));
        assert_eq!(store.save_fetch(feed, &fetched, 1000).unwrap(), 2);

        let one = store.post(id).unwrap().unwrap();
        assert_eq!(one.head.title, "One, edited");
        assert!(one.head.read);
        assert_eq!(one.position, 0.5);
        assert_eq!(one.head.published, 100);
        let heads = store.post_heads().unwrap();
        assert_eq!(heads.len(), 3);
        assert!(
            heads
                .iter()
                .filter(|h| h.id != id)
                .all(|h| h.published == 1000 && !h.read)
        );
    }

    #[test]
    fn removing_a_feed_removes_its_posts() {
        let mut store = Store::in_memory().unwrap();
        let (feed, _) = store
            .add_feed("https://a.example/feed", "A", None, None)
            .unwrap();
        let fetched = Fetched {
            posts: vec![post("1", "One", Some(1))],
            ..Default::default()
        };
        store.save_fetch(feed, &fetched, 10).unwrap();
        store.remove_feed(feed).unwrap();
        assert!(store.post_heads().unwrap().is_empty());
    }
}

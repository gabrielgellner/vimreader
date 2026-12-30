//! The SQLite file everything is kept in. One connection, used from the thread that owns the
//! [`Store`]: fetching happens elsewhere and hands its results back to be written here.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::fetch::Fetched;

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
        for (table, column) in [("feeds", "source"), ("posts", "full_html")] {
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
            "SELECT id, url, site_url, title, etag, last_modified, last_error, source FROM feeds",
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
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(feeds)
    }

    /// Every post's head, newest first.
    pub fn post_heads(&self) -> Result<Vec<PostHead>> {
        let mut statement = self.conn.prepare(
            "SELECT id, feed_id, title, url, published, read_at IS NOT NULL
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
                        author, html, position, full_html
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
                "UPDATE posts SET url = ?3, title = ?4, author = ?5, html = ?6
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
            "UPDATE posts SET full_html = ?2 WHERE id = ?1",
            params![post_id, html],
        )?;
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::NewPost;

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

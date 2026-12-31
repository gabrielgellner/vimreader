//! Fetching, off the thread that draws. A job is started here and its result comes back on
//! [`Jobs::done`], for whoever owns the store to write.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use vr_core::dict::Part;
use vr_core::elsewhere::Listed;
use vr_core::fetch::{Article, Client, Fetched, NewPost, Outcome};
use vr_core::store::Feed;

use crate::graphics::{self, Picture};

/// How many feeds are fetched at once.
const WORKERS: usize = 8;

pub enum Done {
    /// A feed already subscribed to was fetched, or wasn't.
    Fetched {
        feed_id: i64,
        outcome: Result<Outcome, String>,
    },
    /// An address someone typed was looked up for its feed.
    Found {
        input: String,
        result: Result<(String, Fetched), String>,
    },
    /// A feed was fetched to look through, with nothing subscribed to.
    Browsed {
        /// What to call it, when the asker has a name for it.
        title: Option<String>,
        input: String,
        result: Result<(String, Fetched), String>,
    },
    /// The list of blogs to choose from was fetched, as OPML.
    Blogs(Result<String, String>),
    /// A site was looked at for a feed: its host, and the feed's address if it has one.
    Checked { site: String, feed: Option<String> },
    /// A blog was looked at for a blogroll: what it lists, which is nothing when it has none.
    Roll { feed_id: i64, listed: Vec<Listed> },
    /// A post's own page was fetched for its article, as HTML.
    Article {
        post_id: i64,
        result: Result<Article, String>,
    },
    /// A word the system's dictionaries don't have was looked up in Wiktionary.
    Defined {
        word: String,
        result: Result<Vec<Part>, String>,
    },
    /// One of a post's pictures was fetched and made ready to send to the terminal.
    Picture {
        post_id: i64,
        src: String,
        result: Result<Picture, String>,
    },
}

pub struct Jobs {
    client: Client,
    sender: Sender<Done>,
    pub done: Receiver<Done>,
    /// The folder fetched pictures are kept in, as their files came.
    cache: Option<PathBuf>,
}

/// How many sites are looked at for a feed at once.
const CHECKING: usize = 4;

/// What the queue is asked for by, in place of an address.
pub const QUEUE: &str = "queue";
/// How many of a source's newest links the queue takes.
const QUEUE_FROM_EACH: usize = 8;

/// One list from several: the first of each, then the second of each, and so on. A link that
/// more than one has is taken once.
fn dealt(lists: Vec<Vec<NewPost>>) -> Fetched {
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut had = std::collections::HashSet::new();
    let mut posts = Vec::new();
    for _ in 0..longest {
        for list in &mut lists {
            if let Some(post) = list.next()
                && had.insert(post.url.clone().unwrap_or_else(|| post.guid.clone()))
            {
                posts.push(post);
            }
        }
    }
    Fetched {
        posts,
        ..Fetched::default()
    }
}

/// A name for an address's file in the cache: FNV-1a, which is the same on every run.
fn cache_name(url: &str) -> String {
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

impl Default for Jobs {
    fn default() -> Self {
        Self::new()
    }
}

impl Jobs {
    pub fn new() -> Self {
        let (sender, done) = channel();
        Self {
            client: Client::new(),
            sender,
            done,
            cache: None,
        }
    }

    /// The way results come back, for a test to send one as a fetch would.
    #[cfg(test)]
    pub(crate) fn done_sender(&self) -> Sender<Done> {
        self.sender.clone()
    }

    /// Fetches each feed, a few at a time. One [`Done::Fetched`] comes back for each.
    pub fn refresh(&self, feeds: Vec<Feed>) {
        let workers = WORKERS.min(feeds.len());
        let queue = Arc::new(Mutex::new(VecDeque::from(feeds)));
        for _ in 0..workers {
            let (queue, client, sender) = (queue.clone(), self.client.clone(), self.sender.clone());
            thread::spawn(move || {
                // The lock is let go before the fetch, so the others can take their feeds.
                let next = || queue.lock().ok().and_then(|mut queue| queue.pop_front());
                while let Some(feed) = next() {
                    let outcome = client
                        .fetch(
                            &feed.url,
                            feed.etag.as_deref(),
                            feed.last_modified.as_deref(),
                        )
                        .map_err(|e| e.to_string());
                    if sender
                        .send(Done::Fetched {
                            feed_id: feed.id,
                            outcome,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
    }

    /// Keeps fetched pictures in a folder, so a post read once shows them at once, and offline.
    pub fn with_cache(mut self, folder: PathBuf) -> Self {
        self.cache = Some(folder);
        self
    }

    /// Fetches a post's pictures, one after another in the post's order, and makes each no
    /// larger than `most` pixels. One [`Done::Picture`] comes back for each.
    pub fn pictures(&self, post_id: i64, sources: Vec<String>, most: (u32, u32)) {
        let (client, sender, cache) =
            (self.client.clone(), self.sender.clone(), self.cache.clone());
        thread::spawn(move || {
            for src in sources {
                let file = cache.as_ref().map(|folder| folder.join(cache_name(&src)));
                let kept = file.as_ref().and_then(|file| std::fs::read(file).ok());
                let bytes = match kept {
                    Some(bytes) => Ok(bytes),
                    None => client
                        .image(&src)
                        .map_err(|e| e.to_string())
                        .inspect(|bytes| {
                            if let Some(file) = &file {
                                let _ = file.parent().map(std::fs::create_dir_all);
                                let _ = std::fs::write(file, bytes);
                            }
                        }),
                };
                let result = bytes.and_then(|bytes| graphics::decode(&bytes, most));
                if sender
                    .send(Done::Picture {
                        post_id,
                        src,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    /// Fetches the article from a post's own page. One [`Done::Article`] comes back.
    /// Looks a word up in Wiktionary.
    pub fn define(&self, word: String) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            let result = client.define(&word).map_err(|e| e.to_string());
            let _ = sender.send(Done::Defined { word, result });
        });
    }

    /// Fetches the articles of several posts of one site, one after another, so the site is
    /// asked for one page at a time.
    pub fn articles(&self, posts: Vec<(i64, String)>) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            for (post_id, url) in posts {
                let result = client.article(&url).map_err(|e| e.to_string());
                if sender.send(Done::Article { post_id, result }).is_err() {
                    break;
                }
            }
        });
    }

    pub fn article(&self, post_id: i64, url: String) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            let result = client.article(&url).map_err(|e| e.to_string());
            let _ = sender.send(Done::Article { post_id, result });
        });
    }

    /// Fetches the feed at an address to look through. One [`Done::Browsed`] comes back.
    pub fn browse(&self, title: Option<String>, input: String) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            // A feed that has moved is looked for again from the front of its site, as a
            // list of blogs gathered a while ago needs.
            let front = input.split_once("://").and_then(|(scheme, rest)| {
                let (host, path) = rest.split_once('/')?;
                (!path.is_empty()).then(|| format!("{scheme}://{host}/"))
            });
            let result = client.find(&input).or_else(|error| match &front {
                Some(front) => client.find(front).map_err(|_| error),
                None => Err(error),
            });
            let result = result.map_err(|e| e.to_string());
            let _ = sender.send(Done::Browsed {
                title,
                input,
                result,
            });
        });
    }

    /// Fetches several sources at once and deals their newest links out in turn, one from each,
    /// so no source crowds the rest. One [`Done::Browsed`] comes back, for [`QUEUE`]; it fails
    /// only when every source does.
    pub fn queue(&self, sources: Vec<String>) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            let fetching: Vec<_> = sources
                .into_iter()
                .map(|url| {
                    let client = client.clone();
                    thread::spawn(move || client.find(&url).map(|(_, fetched)| fetched.posts))
                })
                .collect();
            let mut lists = Vec::new();
            let mut failed = None;
            for fetch in fetching {
                match fetch.join() {
                    Ok(Ok(mut posts)) => {
                        posts.sort_by_key(|post| std::cmp::Reverse(post.published));
                        posts.truncate(QUEUE_FROM_EACH);
                        lists.push(posts);
                    }
                    Ok(Err(error)) => failed = Some(error.to_string()),
                    Err(_) => failed = Some("a fetch stopped short".to_string()),
                }
            }
            let result = match (lists.is_empty(), failed) {
                (true, Some(error)) => Err(error),
                _ => Ok((String::new(), dealt(lists))),
            };
            let _ = sender.send(Done::Browsed {
                title: Some("For you".to_string()),
                input: QUEUE.to_string(),
                result,
            });
        });
    }

    /// Looks at each of these sites for a feed, a few at a time. One [`Done::Checked`] comes
    /// back for each.
    pub fn check(&self, sites: Vec<String>) {
        let sites = Arc::new(Mutex::new(VecDeque::from(sites)));
        for _ in 0..CHECKING {
            let (client, sender, sites) = (self.client.clone(), self.sender.clone(), sites.clone());
            thread::spawn(move || {
                // The lock is let go before the site is fetched.
                let next = || sites.lock().ok().and_then(|mut sites| sites.pop_front());
                while let Some(site) = next() {
                    let found = client.find(&format!("https://{site}/"));
                    let feed = found.ok().map(|(feed, _)| feed);
                    if sender.send(Done::Checked { site, feed }).is_err() {
                        break;
                    }
                }
            });
        }
    }

    /// Looks at each of these blogs' sites for a blogroll, a few at a time. One
    /// [`Done::Roll`] comes back for each.
    pub fn rolls(&self, blogs: Vec<(i64, String)>) {
        let blogs = Arc::new(Mutex::new(VecDeque::from(blogs)));
        for _ in 0..CHECKING {
            let (client, sender, blogs) = (self.client.clone(), self.sender.clone(), blogs.clone());
            thread::spawn(move || {
                let next = || blogs.lock().ok().and_then(|mut blogs| blogs.pop_front());
                while let Some((feed_id, site)) = next() {
                    let listed = client.blogroll(&site).unwrap_or_default();
                    if sender.send(Done::Roll { feed_id, listed }).is_err() {
                        break;
                    }
                }
            });
        }
    }

    /// Fetches a list of blogs, as OPML. One [`Done::Blogs`] comes back.
    pub fn blogs(&self, url: &'static str) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            let result = client.text(url).map_err(|e| e.to_string());
            let _ = sender.send(Done::Blogs(result));
        });
    }

    /// Looks for the feed at an address. One [`Done::Found`] comes back.
    pub fn find(&self, input: String) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            let result = client.find(&input).map_err(|e| e.to_string());
            let _ = sender.send(Done::Found { input, result });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_dealt_in_turn_and_a_link_is_taken_once() {
        let link = |name: &str| NewPost {
            guid: name.to_string(),
            url: Some(format!("https://{name}.example/")),
            title: name.to_string(),
            author: None,
            published: None,
            html: String::new(),
        };
        let lists = vec![
            vec![link("a1"), link("a2"), link("a3")],
            vec![link("b1")],
            vec![link("c1"), link("a2")],
        ];
        let titles: Vec<String> = dealt(lists).posts.into_iter().map(|p| p.title).collect();
        assert_eq!(titles, ["a1", "b1", "c1", "a2", "a3"]);
    }
}

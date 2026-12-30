//! Fetching, off the thread that draws. A job is started here and its result comes back on
//! [`Jobs::done`], for whoever owns the store to write.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use vr_core::fetch::{Client, Fetched, Outcome};
use vr_core::store::Feed;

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
    /// A post's own page was fetched for its article, as HTML.
    Article {
        post_id: i64,
        result: Result<String, String>,
    },
}

pub struct Jobs {
    client: Client,
    sender: Sender<Done>,
    pub done: Receiver<Done>,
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

    /// Fetches the article from a post's own page. One [`Done::Article`] comes back.
    pub fn article(&self, post_id: i64, url: String) {
        let (client, sender) = (self.client.clone(), self.sender.clone());
        thread::spawn(move || {
            let result = client.article(&url).map_err(|e| e.to_string());
            let _ = sender.send(Done::Article { post_id, result });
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

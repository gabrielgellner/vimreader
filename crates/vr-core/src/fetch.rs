//! Getting a feed over HTTP and reading it, and finding a site's feed from whatever address the
//! reader was given. Nothing here touches the store, so it can run on any thread.

use std::time::Duration;

use scraper::{Html, Selector};
use ureq::ResponseExt;
use url::Url;

use crate::{dict, doc};

/// The article taken out of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    pub title: String,
    pub html: String,
}

/// What a feed held when it was fetched.
#[derive(Debug, Clone, Default)]
pub struct Fetched {
    pub title: Option<String>,
    pub site_url: Option<String>,
    pub posts: Vec<NewPost>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewPost {
    pub guid: String,
    pub url: Option<String>,
    pub title: String,
    pub author: Option<String>,
    pub published: Option<i64>,
    pub html: String,
}

#[derive(Debug)]
pub enum Outcome {
    /// The server says nothing changed since the last fetch.
    NotModified,
    Fetched(Fetched),
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("{0}")]
    Http(String),
    #[error("not a feed: {0}")]
    NotAFeed(String),
    #[error("no feed found at {0}")]
    NoFeed(String),
    #[error("not an address: {0}")]
    BadUrl(String),
    #[error("no article found on the page: {0}")]
    NoArticle(String),
    #[error("no dictionary has “{0}”")]
    NoEntry(String),
}

/// The most a feed or a page may weigh.
const BODY_LIMIT: u64 = 20 * 1024 * 1024;
/// What's asked for when a feed is wanted, or a page that names one.
const FEEDS: &str = "application/atom+xml, application/rss+xml, application/feed+json, \
                     application/xml;q=0.9, text/html;q=0.8, */*;q=0.5";
/// Where a site's feed often is when its pages don't say.
const GUESSES: [&str; 6] = [
    "feed",
    "rss",
    "feed.xml",
    "rss.xml",
    "atom.xml",
    "index.xml",
];

#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
}

struct Page {
    bytes: Vec<u8>,
    /// Where it came from in the end, after redirects.
    url: String,
    etag: Option<String>,
    last_modified: Option<String>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(25)))
            .user_agent(concat!("vimreader/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Self { agent }
    }

    fn get(
        &self,
        url: &str,
        accept: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<Option<Page>, FetchError> {
        let mut request = self.agent.get(url).header("Accept", accept);
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        if let Some(last_modified) = last_modified {
            request = request.header("If-Modified-Since", last_modified);
        }
        let mut response = request
            .call()
            .map_err(|e| FetchError::Http(e.to_string()))?;
        if response.status().as_u16() == 304 {
            return Ok(None);
        }
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let (etag, last_modified) = (header("etag"), header("last-modified"));
        let url = response.get_uri().to_string();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(BODY_LIMIT)
            .read_to_vec()
            .map_err(|e| FetchError::Http(e.to_string()))?;
        Ok(Some(Page {
            bytes,
            url,
            etag,
            last_modified,
        }))
    }

    /// Fetches a feed already subscribed to, passing back what the server gave last time so it
    /// can answer that nothing changed.
    pub fn fetch(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<Outcome, FetchError> {
        let Some(page) = self.get(url, FEEDS, etag, last_modified)? else {
            return Ok(Outcome::NotModified);
        };
        let mut fetched = parse_feed(&page.bytes, &page.url)?;
        fetched.etag = page.etag;
        fetched.last_modified = page.last_modified;
        Ok(Outcome::Fetched(fetched))
    }

    /// Fetches a post's own page and takes the article out of it, as HTML, for a feed that only
    /// carries a summary. What surrounds the article on the page is left behind.
    /// What Wiktionary says a word means.
    pub fn define(&self, word: &str) -> Result<Vec<dict::Part>, FetchError> {
        let none = || FetchError::NoEntry(word.to_string());
        let mut url = Url::parse("https://en.wiktionary.org/api/rest_v1/page/definition/")
            .map_err(|_| none())?;
        url.path_segments_mut()
            .map_err(|_| none())?
            .pop_if_empty()
            .push(word);
        // A word it doesn't have is a page that's not found.
        let page = self
            .get(url.as_str(), "application/json", None, None)
            .ok()
            .flatten()
            .ok_or_else(none)?;
        dict::wiktionary(word, &page.bytes).ok_or_else(none)
    }

    pub fn article(&self, url: &str) -> Result<Article, FetchError> {
        let page = self
            .get(url, "text/html, */*;q=0.5", None, None)?
            .ok_or(FetchError::NoArticle(url.to_string()))?;
        extract_article(&String::from_utf8_lossy(&page.bytes), &page.url)
    }

    /// Fetches a picture, as the bytes of its file.
    /// Fetches a file of text, as a list of blogs is.
    pub fn text(&self, url: &str) -> Result<String, FetchError> {
        let page = self.get(url, "*/*", None, None)?;
        let page = page.ok_or_else(|| FetchError::Http("nothing came back".into()))?;
        Ok(String::from_utf8_lossy(&page.bytes).into_owned())
    }

    pub fn image(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let page = self.get(url, "image/*", None, None)?;
        Ok(page
            .ok_or_else(|| FetchError::Http("nothing came back".into()))?
            .bytes)
    }

    /// Finds the feed for an address someone typed: the feed itself, a page that names its feed,
    /// or a site whose feed is in one of the usual places. Returns the feed's address with what
    /// it holds.
    pub fn find(&self, input: &str) -> Result<(String, Fetched), FetchError> {
        let start = normalize(input)?;
        let page = self
            .get(start.as_str(), FEEDS, None, None)?
            .ok_or(FetchError::NoFeed(start.to_string()))?;
        if let Ok(mut fetched) = parse_feed(&page.bytes, &page.url) {
            fetched.etag = page.etag;
            fetched.last_modified = page.last_modified;
            return Ok((page.url, fetched));
        }
        let base = Url::parse(&page.url).unwrap_or(start);
        let mut candidates = discover(&String::from_utf8_lossy(&page.bytes), &base);
        // The guesses are tried beside the page, then at the site's root.
        for guess in GUESSES {
            candidates.extend(base.join(guess).ok());
            candidates.extend(base.join(&format!("/{guess}")).ok());
        }
        let mut tried = std::collections::HashSet::new();
        for candidate in candidates {
            if !tried.insert(candidate.clone()) {
                continue;
            }
            if let Ok(Outcome::Fetched(fetched)) = self.fetch(candidate.as_str(), None, None) {
                return Ok((candidate.to_string(), fetched));
            }
        }
        Err(FetchError::NoFeed(base.to_string()))
    }
}

/// The article in a page, by Readability's rules. `url` is the page's, which relative links are
/// taken from.
pub fn extract_article(html: &str, url: &str) -> Result<Article, FetchError> {
    let none = |error: dom_smoothie::ReadabilityError| FetchError::NoArticle(error.to_string());
    // The classes are kept: they say which words of a code block are keywords and which are
    // strings, and which links are footnotes.
    let config = dom_smoothie::Config {
        keep_classes: true,
        ..Default::default()
    };
    let article = dom_smoothie::Readability::new(html, Some(url), Some(config))
        .map_err(none)?
        .parse()
        .map_err(none)?;
    Ok(Article {
        title: article.title,
        html: article.content.to_string(),
    })
}

/// An address as typed, with `https://` put in front when it has no scheme.
fn normalize(input: &str) -> Result<Url, FetchError> {
    let input = input.trim();
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    Url::parse(&with_scheme)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
        .ok_or_else(|| FetchError::BadUrl(input.to_string()))
}

/// The feeds a page names in its head, in the page's order.
pub fn discover(html: &str, base: &Url) -> Vec<Url> {
    let page = Html::parse_document(html);
    let selector = Selector::parse("link[rel~=alternate][href]").expect("a fixed selector");
    page.select(&selector)
        .filter(|link| {
            let kind = link.value().attr("type").unwrap_or("").to_ascii_lowercase();
            kind.contains("rss") || kind.contains("atom") || kind.contains("feed+json")
        })
        .filter_map(|link| base.join(link.value().attr("href")?).ok())
        .collect()
}

/// Reads RSS, Atom or JSON Feed. `url` is where it came from, which relative links are taken
/// from.
pub fn parse_feed(bytes: &[u8], url: &str) -> Result<Fetched, FetchError> {
    let feed = feed_rs::parser::Builder::new()
        .base_uri(Some(url))
        .build()
        .parse(bytes)
        .map_err(|e| FetchError::NotAFeed(e.to_string()))?;
    let page_link = |links: &[feed_rs::model::Link]| {
        links
            .iter()
            .find(|link| matches!(link.rel.as_deref(), None | Some("alternate")))
            .or(links
                .iter()
                .find(|link| link.rel.as_deref() != Some("self")))
            .map(|link| link.href.clone())
    };
    let posts = feed
        .entries
        .into_iter()
        .map(|entry| {
            let html = entry
                .content
                .and_then(|content| content.body)
                .filter(|body| !body.trim().is_empty())
                .or(entry.summary.map(|summary| summary.content))
                .or_else(|| {
                    entry
                        .media
                        .iter()
                        .find_map(|m| m.description.as_ref().map(|d| d.content.clone()))
                })
                .unwrap_or_default();
            let title = entry
                .title
                .map(|title| clean_title(&title.content))
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| title_from_text(&html));
            NewPost {
                guid: entry.id,
                url: page_link(&entry.links),
                title,
                author: entry.authors.into_iter().find_map(|person| person.name),
                published: entry
                    .published
                    .or(entry.updated)
                    .map(|at| at.timestamp().as_second()),
                html,
            }
        })
        .collect();
    Ok(Fetched {
        title: feed
            .title
            .map(|title| clean_title(&title.content))
            .filter(|t| !t.is_empty()),
        site_url: page_link(&feed.links),
        posts,
        etag: None,
        last_modified: None,
    })
}

/// A title on one line, without the markup some feeds put in theirs.
fn clean_title(title: &str) -> String {
    if title.contains(['<', '&']) {
        doc::plain_text(title)
    } else {
        title.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// A title for a post that has none: how its text starts.
fn title_from_text(html: &str) -> String {
    let text = doc::plain_text(html);
    if text.is_empty() {
        return "(untitled)".to_string();
    }
    let mut title: String = text.chars().take(80).collect();
    if title.len() < text.len() {
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_atom_feed() {
        let atom = r#"<?xml version="1.0" encoding="utf-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom">
              <title>A &amp; B</title>
              <link href="https://a.example/"/>
              <link rel="self" href="https://a.example/feed.xml"/>
              <entry>
                <id>tag:a.example,2026:1</id>
                <title type="html">On &lt;em&gt;things&lt;/em&gt;</title>
                <link href="/posts/1"/>
                <published>2026-12-01T00:00:00Z</published>
                <author><name>Alice</name></author>
                <content type="html">&lt;p&gt;Hello&lt;/p&gt;</content>
              </entry>
              <entry>
                <id>tag:a.example,2026:2</id>
                <updated>2026-12-02T00:00:00Z</updated>
                <summary>A short note with no title at all.</summary>
              </entry>
            </feed>"#;
        let fetched = parse_feed(atom.as_bytes(), "https://a.example/feed.xml").unwrap();
        assert_eq!(fetched.title.as_deref(), Some("A & B"));
        assert_eq!(fetched.site_url.as_deref(), Some("https://a.example/"));
        let [first, second] = &fetched.posts[..] else {
            panic!("two posts")
        };
        assert_eq!(first.title, "On things");
        assert_eq!(first.url.as_deref(), Some("https://a.example/posts/1"));
        assert_eq!(first.author.as_deref(), Some("Alice"));
        assert_eq!(first.published, Some(1_796_083_200));
        assert_eq!(first.html, "<p>Hello</p>");
        assert_eq!(second.title, "A short note with no title at all.");
        assert!(second.published.is_some());
    }

    #[test]
    fn a_page_names_its_feed() {
        let html = r#"<html><head>
            <link rel="stylesheet" href="/style.css">
            <link rel="alternate" type="application/rss+xml" href="/feed.xml">
            <link rel="alternate" hreflang="fr" href="/fr/">
            </head><body></body></html>"#;
        let base = Url::parse("https://a.example/about/").unwrap();
        assert_eq!(
            discover(html, &base),
            [Url::parse("https://a.example/feed.xml").unwrap()]
        );
    }

    #[test]
    fn the_article_out_of_a_page() {
        let paragraph = "<p>This is a sentence of the article, long enough to count, and there are several of them.</p>";
        let page = format!(
            "<html><head><title>A post</title></head><body><nav><a href='/'>Home</a> <a href='/about'>About</a></nav>\
             <article><h1>A post</h1>{}<p>See <a href='/other'>the other one</a>.</p></article>\
             <footer>Copyright, and a newsletter form.</footer></body></html>",
            paragraph.repeat(12)
        );
        let found = extract_article(&page, "https://a.example/posts/1").unwrap();
        assert_eq!(found.title, "A post");
        let article = found.html;
        let text = doc::plain_text(&article);
        assert!(text.contains("long enough to count"));
        assert!(
            !text.contains("newsletter") && !text.contains("About"),
            "{text}"
        );
        assert!(
            article.contains("https://a.example/other"),
            "links are made whole"
        );
    }

    #[test]
    fn an_address_as_typed() {
        assert_eq!(
            normalize(" dynomight.net ").unwrap().as_str(),
            "https://dynomight.net/"
        );
        assert!(normalize("ftp://a.example").is_err());
        assert!(normalize("").is_err());
    }
}

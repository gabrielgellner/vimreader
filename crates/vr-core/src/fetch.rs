//! Getting a feed over HTTP and reading it, and finding a site's feed from whatever address the
//! reader was given. Nothing here touches the store, so it can run on any thread.

use std::time::Duration;

use scraper::{Html, Selector};
use ureq::ResponseExt;
use url::Url;

use crate::elsewhere::{self, Listed};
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
/// Where a WordPress site hands out its posts whole, for a site whose feed can't be had. It asks
/// for no more of each post than is read here.
const WORDPRESS: &str = "/wp-json/wp/v2/posts?per_page=20\
                         &_fields=guid,date_gmt,link,title,content,class_list";
/// A post with fewer words than this around a video is the video's own post.
const VIDEO_WORDS: usize = 200;
/// A WordPress post with fewer words than this has its text somewhere the reader can't get it.
const STUB_WORDS: usize = 40;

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

    /// What a blog's blogroll lists, if it has one: found from its front page, and read from
    /// the page or file that's named there. A page that fills its list in from a file has
    /// the file read too.
    pub fn blogroll(&self, site: &str) -> Result<Vec<Listed>, FetchError> {
        const MOST: usize = 3;
        let front = self
            .get(site, "text/html, */*;q=0.5", None, None)?
            .ok_or_else(|| FetchError::Http("nothing came back".into()))?;
        let base = Url::parse(&front.url).map_err(|_| FetchError::BadUrl(front.url.clone()))?;
        let mut places = elsewhere::roll_links(&String::from_utf8_lossy(&front.bytes), &base);
        places.truncate(MOST);
        let mut listed: Vec<Listed> = Vec::new();
        let mut read = 0;
        while read < places.len() && read < MOST * 2 {
            let place = places[read].clone();
            read += 1;
            let Ok(text) = self.text(place.as_str()) else {
                continue;
            };
            let (found, files) = elsewhere::roll_from(&text, &place);
            listed.extend(found);
            for file in files {
                if !places.contains(&file) {
                    places.push(file);
                }
            }
        }
        // Each blog once, by the first that listed it with the most said.
        let mut seen = std::collections::HashSet::new();
        listed.sort_by_key(|one| (one.feed.is_none(), one.note.is_none()));
        listed.retain(|one| elsewhere::site_of(&one.url).is_some_and(|site| seen.insert(site)));
        Ok(listed)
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
        let (url, mut fetched) = self
            .find_feed(&start)
            .or_else(|error| self.wordpress(&start).ok_or(error))?;
        // WordPress's posts, asked for by their own address, don't say whose they are.
        if fetched.title.is_none() && url.contains("/wp-json/") {
            self.name_site(&start, &mut fetched);
        }
        Ok((url, fetched))
    }

    /// A WordPress site's posts, for one that keeps its feed and pages from the reader but not
    /// these. The site's name is asked for beside them.
    fn wordpress(&self, site: &Url) -> Option<(String, Fetched)> {
        let url = site.join(WORDPRESS).ok()?;
        let page = self
            .get(url.as_str(), "application/json", None, None)
            .ok()??;
        let mut fetched = wordpress_posts(&page.bytes)?;
        self.name_site(site, &mut fetched);
        Some((url.to_string(), fetched))
    }

    /// Asks a WordPress site its name and where its front page is.
    fn name_site(&self, site: &Url, fetched: &mut Fetched) {
        let about = site
            .join("/wp-json/?_fields=name,home")
            .ok()
            .and_then(|about| {
                self.get(about.as_str(), "application/json", None, None)
                    .ok()?
            });
        let about: Option<serde_json::Value> =
            about.and_then(|page| serde_json::from_slice(&page.bytes).ok());
        let said = |key: &str| {
            let value = about.as_ref()?.get(key)?.as_str()?.trim();
            (!value.is_empty()).then(|| value.to_string())
        };
        fetched.title = said("name").map(|name| clean_title(&name));
        fetched.site_url = said("home").or_else(|| site.join("/").ok().map(String::from));
    }

    fn find_feed(&self, start: &Url) -> Result<(String, Fetched), FetchError> {
        let start = start.clone();
        let page = self
            .get(start.as_str(), FEEDS, None, None)?
            .ok_or(FetchError::NoFeed(start.to_string()))?;
        if let Ok(mut fetched) = parse_feed(&page.bytes, &page.url) {
            fetched.etag = page.etag;
            fetched.last_modified = page.last_modified;
            return Ok((page.url, fetched));
        }
        let base = Url::parse(&page.url).unwrap_or(start);
        // The feeds the page names come first. Then, from an article, the ones its site's
        // front page names, and the usual places at the site's root: beside an article the
        // usual places hold the feed of its comments, which is the last thing to try.
        let mut candidates = discover(&String::from_utf8_lossy(&page.bytes), &base);
        let front = base.join("/").ok().filter(|front| *front != base);
        if let Some(front) = &front
            && let Ok(Some(page)) = self.get(front.as_str(), FEEDS, None, None)
        {
            candidates.extend(discover(&String::from_utf8_lossy(&page.bytes), front));
        }
        let at_root = GUESSES.iter().map(|guess| base.join(&format!("/{guess}")));
        let beside = GUESSES.iter().map(|guess| base.join(guess));
        candidates.extend(at_root.chain(beside).flatten());
        let mut tried = std::collections::HashSet::new();
        for candidate in candidates {
            if !tried.insert(candidate.clone()) {
                continue;
            }
            if let Ok(Outcome::Fetched(fetched)) = self.fetch(candidate.as_str(), None, None)
                && !is_comments(fetched.title.as_deref())
            {
                return Ok((candidate.to_string(), fetched));
            }
        }
        Err(FetchError::NoFeed(base.to_string()))
    }
}

/// Whether a feed's title says it's of comments and not of posts, as WordPress names the feed
/// beside each article "Comments on: …" and a site's "… Comments Feed".
fn is_comments(title: Option<&str>) -> bool {
    let title = title.unwrap_or("").trim().to_lowercase();
    title.starts_with("comments on") || title.starts_with("comments for") || {
        title.ends_with("comments feed") || title.ends_with("comments")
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
    let html = &keeping_equations(html);
    let article = dom_smoothie::Readability::new(html.as_str(), Some(url), Some(config.clone()))
        .map_err(none)?
        .parse()
        .map_err(none)?;
    let mut content = article.content.to_string();
    // A page that breaks its article up, with an advertisement between the parts, has only
    // one part taken for it. The parts are put together and the article taken again.
    if let Some(parts) = parts_of(html, &content) {
        let page = format!("<html><body><article>{parts}</article></body></html>");
        let again = dom_smoothie::Readability::new(page, Some(url), Some(config))
            .and_then(|mut readability| readability.parse());
        if let Ok(again) = again
            && words_in(&again.content) > words_in(&content)
        {
            content = again.content.to_string();
        }
    }
    Ok(Article {
        title: article.title,
        html: content,
    })
}

/// A page with its equations where taking the article out won't lose them. A picture of one
/// in an `object`, and one in a script for MathJax, would both be dropped with every other
/// object and script: each is made a `span` that says what it was.
fn keeping_equations(html: &str) -> String {
    let mut kept = html
        .replace("<object ", "<span data-was=\"object\" ")
        .replace("</object>", "</span>");
    let open = "<script type=\"math/tex";
    while let Some(at) = kept.find(open) {
        let rest = &kept[at..];
        let (Some(tag), Some(end)) = (rest.find('>'), rest.find("</script>")) else {
            break;
        };
        if tag > end {
            break;
        }
        let kind = rest[open.len() - "math/tex".len()..tag].trim_end_matches('"');
        // What it holds is text, whatever signs are in it.
        let tex = rest[tag + 1..end]
            .replace("% <![CDATA[", "")
            .replace("%]]>", "")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let span = format!("<span data-was=\"{kind}\">{tex}</span>");
        kept.replace_range(at..at + end + "</script>".len(), &span);
    }
    kept
}

fn words_in(html: &str) -> usize {
    doc::plain_text(html).split_whitespace().count()
}

/// The parts of an article that a page has in several blocks of one kind, of which `content`
/// is only one: every block with that one's classes, in the page's order, when there's more
/// than one and each has paragraphs in it.
fn parts_of(page: &str, content: &str) -> Option<String> {
    let paragraph = Selector::parse("p").expect("a fixed selector");
    let classed = Selector::parse("[class]").expect("a fixed selector");
    // The block that was taken: the first with classes of its own inside the wrapper.
    let taken = Html::parse_fragment(content);
    let classes = taken
        .select(&classed)
        .filter_map(|element| element.value().attr("class"))
        .find(|classes| *classes != "page")?
        .to_string();
    let page = Html::parse_document(page);
    let mut parts: Vec<scraper::ElementRef> = Vec::new();
    for element in page.select(&classed) {
        let same = element.value().attr("class") == Some(classes.as_str());
        let inside = parts
            .iter()
            .any(|part| element.ancestors().any(|above| above.id() == part.id()));
        if same && !inside && element.select(&paragraph).next().is_some() {
            parts.push(element);
        }
    }
    (parts.len() > 1).then(|| parts.iter().map(|part| part.html()).collect())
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
        // A page's comments have a feed too, which isn't the one meant.
        .filter(|link| !is_comments(link.value().attr("title")))
        .filter_map(|link| base.join(link.value().attr("href")?).ok())
        .collect()
}

/// Reads RSS, Atom or JSON Feed. `url` is where it came from, which relative links are taken
/// from.
pub fn parse_feed(bytes: &[u8], url: &str) -> Result<Fetched, FetchError> {
    // A WordPress site's posts are a list, which no feed is.
    if bytes.trim_ascii_start().starts_with(b"[")
        && let Some(fetched) = wordpress_posts(bytes)
    {
        return Ok(fetched);
    }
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
        .filter(|post: &NewPost| !is_video(&post.html))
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

/// Whether a post is a video or a recording with a few words beside it, which is nothing to read.
pub fn is_video(html: &str) -> bool {
    const PLAYERS: [&str; 4] = ["<iframe", "<video", "<audio", "<embed"];
    let lower = html.to_ascii_lowercase();
    PLAYERS.iter().any(|player| lower.contains(player))
        && doc::plain_text(html).split_whitespace().count() < VIDEO_WORDS
}

/// The posts a WordPress site hands out, as a feed's. Its videos and recordings are left out, by
/// what the site files them under, and so are posts with next to no text of their own.
fn wordpress_posts(bytes: &[u8]) -> Option<Fetched> {
    const WATCHED: [&str; 8] = [
        "format-video",
        "format-audio",
        "category-video",
        "category-videos",
        "category-podcast",
        "category-podcasts",
        "category-audio",
        "tag-video",
    ];
    let listed: Vec<serde_json::Value> = serde_json::from_slice(bytes).ok()?;
    let mut posts = Vec::new();
    for post in &listed {
        let rendered = |key: &str| post.get(key)?.get("rendered")?.as_str();
        let link = post.get("link").and_then(|link| link.as_str());
        // What isn't a post has neither, and then this isn't WordPress's list.
        let (Some(html), Some(guid)) = (rendered("content"), rendered("guid").or(link)) else {
            return None;
        };
        let watched = post
            .get("class_list")
            .and_then(|classes| classes.as_array())
            .is_some_and(|classes| {
                classes
                    .iter()
                    .filter_map(|class| class.as_str())
                    .any(|class| WATCHED.contains(&class))
            });
        let words = doc::plain_text(html).split_whitespace().count();
        if watched || words < STUB_WORDS || is_video(html) {
            continue;
        }
        let title = rendered("title").map(clean_title).unwrap_or_default();
        posts.push(NewPost {
            guid: guid.to_string(),
            url: link.map(str::to_string),
            title: if title.is_empty() {
                title_from_text(html)
            } else {
                title
            },
            author: None,
            published: post
                .get("date_gmt")
                .and_then(|date| date.as_str())
                .and_then(seconds_of),
            html: html.to_string(),
        });
    }
    Some(Fetched {
        posts,
        ..Fetched::default()
    })
}

/// A time as WordPress writes it, `2026-12-30T10:00:47` in UTC, as seconds since 1970.
fn seconds_of(date: &str) -> Option<i64> {
    let mut parts = date
        .split(|c: char| !c.is_ascii_digit())
        .map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // The days since 1970 of a date, counting years from March so a leap day ends one.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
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
    fn a_wordpress_sites_posts() {
        let long = "word ".repeat(60);
        let json = format!(
            r#"[
              {{"guid": {{"rendered": "https://w.example/?p=1"}}, "date_gmt": "2026-12-30T10:00:47",
                "link": "https://w.example/one/", "title": {{"rendered": "Jews &#038; the Year"}},
                "content": {{"rendered": "<p>{long}</p>"}}, "class_list": ["category-life"]}},
              {{"guid": {{"rendered": "https://w.example/?p=2"}}, "date_gmt": "2026-12-30T10:00:47",
                "link": "https://w.example/two/", "title": {{"rendered": "Filed as a video"}},
                "content": {{"rendered": "<p>{long}</p>"}}, "class_list": ["category-video"]}},
              {{"guid": {{"rendered": "https://w.example/?p=3"}}, "date_gmt": "2026-12-30T10:00:47",
                "link": "https://w.example/three/", "title": {{"rendered": "A stub"}},
                "content": {{"rendered": "<p>Only a question.</p>"}}, "class_list": []}},
              {{"guid": {{"rendered": "https://w.example/?p=4"}}, "date_gmt": "2026-12-30T10:00:47",
                "link": "https://w.example/four/", "title": {{"rendered": "A player"}},
                "content": {{"rendered": "<p><iframe src=\"https://v.example/1\"></iframe></p><p>{long}</p>"}},
                "class_list": []}}
            ]"#
        );
        let fetched = parse_feed(json.as_bytes(), "https://w.example/wp-json/wp/v2/posts").unwrap();
        assert_eq!(fetched.posts.len(), 1);
        let post = &fetched.posts[0];
        assert_eq!(post.title, "Jews & the Year");
        assert_eq!(post.guid, "https://w.example/?p=1");
        assert_eq!(post.url.as_deref(), Some("https://w.example/one/"));
        assert_eq!(post.published, Some(1_798_624_847));
        // A list of something else is no feed.
        assert!(parse_feed(br#"[{"name": "x"}]"#, "https://w.example/").is_err());
    }

    #[test]
    fn a_time_from_wordpress() {
        assert_eq!(seconds_of("1970-01-01T00:00:00"), Some(0));
        assert_eq!(seconds_of("2024-02-29T12:00:00"), Some(1_709_208_000));
        assert_eq!(seconds_of("2026-13-01T00:00:00"), None);
        assert_eq!(seconds_of("soon"), None);
    }

    #[test]
    fn a_video_is_no_post() {
        let words = "word ".repeat(300);
        assert!(is_video(
            "<p>Watch.</p><iframe src=\"https://v.example/1\"></iframe>"
        ));
        assert!(!is_video(&format!(
            "<iframe src=\"x\"></iframe><p>{words}</p>"
        )));
        assert!(!is_video("<p>Short, with nothing to watch.</p>"));
    }

    #[test]
    fn an_article_in_several_parts_is_put_together() {
        let part = |text: &str| {
            let paragraphs: String = (0..6)
                .map(|n| {
                    format!("<p>{text} sentence {n}, which goes on for a while, as they do.</p>")
                })
                .collect();
            format!("<div class=\"post-content double\">{paragraphs}</div>")
        };
        let page = format!(
            "<html><head><title>A post</title></head><body><nav><a href=\"/\">Home</a></nav>
             <main>{}<div class=\"ad\"><p>Buy things.</p></div>{}</main></body></html>",
            part("First"),
            part("Second, a longer part with more words in each of its")
        );
        let article = extract_article(&page, "https://a.example/post").unwrap();
        let text = doc::plain_text(&article.html);
        assert!(text.contains("First sentence 0"), "{text}");
        assert!(text.contains("Second, a longer part"), "{text}");
        // One block is left as it was taken.
        let one = "<div class=\"post\"><p>Only this.</p></div>";
        assert_eq!(parts_of(one, one), None);
    }

    #[test]
    fn an_article_keeps_its_equations() {
        let words = "Words enough for this to be taken for the article of the page it is on. ";
        let page = format!(
            "<html><head><title>A post</title></head><body><article><p>{}</p>
             <p>We have <object class=\"latex-math\" data=\"/a.svg\" type=\"image/svg+xml\">N</object>
             samples, and <script type=\"math/tex\">a < b</script> holds. {}</p>
             <p>{}</p></article></body></html>",
            words.repeat(4),
            words.repeat(4),
            words.repeat(4)
        );
        let article = extract_article(&page, "https://a.example/post").unwrap();
        let doc = doc::parse(&article.html, None);
        let text: String = doc
            .blocks
            .iter()
            .filter_map(|block| match block {
                doc::Block::Paragraph(inlines) => Some(inlines),
                _ => None,
            })
            .flatten()
            .filter(|inline| inline.style.math)
            .map(|inline| format!("[{}]", inline.text))
            .collect();
        assert_eq!(text, "[N][a < b]");
    }

    #[test]
    fn a_feed_of_comments_is_not_the_one_meant() {
        let base = Url::parse("https://w.example/2026/an-article/").unwrap();
        let html = r#"<head>
            <link rel="alternate" type="application/rss+xml" title="W &raquo; An Article Comments Feed" href="feed/">
            <link rel="alternate" type="application/rss+xml" title="W &raquo; Feed" href="/feed/">
            </head>"#;
        let found: Vec<String> = discover(html, &base).iter().map(Url::to_string).collect();
        assert_eq!(found, ["https://w.example/feed/"]);
        assert!(is_comments(Some("Comments on: An Article")));
        assert!(is_comments(Some("Comments for W")));
        assert!(!is_comments(Some("W")));
        assert!(!is_comments(None));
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

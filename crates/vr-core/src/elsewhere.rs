//! The sites the subscribed blogs link to, counted from the posts already fetched: where the
//! next blog is likeliest to be. Nothing here goes out to the network.

use std::collections::{HashMap, HashSet};

use scraper::{Html, Selector};
use url::Url;

use crate::store::{Feed, Linking};

/// A site that posts link to, with what linked to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// Its host, without a leading `www.`.
    pub host: String,
    /// Its feed, once it's been looked for and found.
    pub feed: Option<String>,
    /// How many of the subscribed blogs have linked to it.
    pub blogs: usize,
    /// How many of the posts that link to it have been read.
    pub read: usize,
    /// The links to it, one for each post that has any, the newest post's first.
    pub cites: Vec<Cite>,
    /// The blogs that have it on their blogroll, each with what it says of it.
    pub listed: Vec<Listing>,
}

/// A blog on another's blogroll: a recommendation made on purpose.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listed {
    /// The blog's own address.
    pub url: String,
    /// Its feed, when the blogroll gives it.
    pub feed: Option<String>,
    pub title: String,
    /// What the one who lists it says of it.
    pub note: Option<String>,
}

/// A blogroll's entry with whose blogroll it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The subscribed blog that lists it: its id and title.
    pub feed_id: i64,
    pub blog: String,
    pub listed: Listed,
}

/// One post's link to a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cite {
    /// What the post links to there.
    pub url: String,
    /// The post's title, and its blog's.
    pub post: String,
    pub blog: String,
    pub published: i64,
}

/// Sites that are linked to all the time and are nobody's blog: reference works, shops, code
/// hosts, social networks, places to pay. A host is one of these or under one.
const NOT_BLOGS: [&str; 62] = [
    "wikipedia.org",
    "wikimedia.org",
    "wiktionary.org",
    "wikiquote.org",
    "wikisource.org",
    "archive.org",
    "archive.is",
    "archive.ph",
    "github.com",
    "github.io/",
    "gitlab.com",
    "codeberg.org",
    "sr.ht",
    "stackoverflow.com",
    "stackexchange.com",
    "docs.rs",
    "crates.io",
    "pypi.org",
    "npmjs.com",
    "huggingface.co",
    "youtube.com",
    "youtu.be",
    "vimeo.com",
    "twitch.tv",
    "spotify.com",
    "twitter.com",
    "x.com",
    "t.co",
    "bsky.app",
    "threads.net",
    "facebook.com",
    "instagram.com",
    "linkedin.com",
    "reddit.com",
    "tiktok.com",
    "discord.com",
    "discord.gg",
    "news.ycombinator.com",
    "lobste.rs",
    "google.com",
    "goo.gl",
    "bit.ly",
    "apple.com",
    "microsoft.com",
    "amazon.com",
    "amzn.to",
    "ebay.com",
    "etsy.com",
    "myshopify.com",
    "drivethrurpg.com",
    "itch.io",
    "kickstarter.com",
    "backerkit.com",
    "patreon.com",
    "subscribestar.com",
    "ko-fi.com",
    "paypal.com",
    "doi.org",
    "arxiv.org",
    "nih.gov",
    "jstor.org",
    "goodreads.com",
];

/// A site's name for an address: its host in small letters, without a leading `www.`.
pub fn site_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_lowercase();
    Some(host.strip_prefix("www.").unwrap_or(&host).to_string())
}

/// Whether a host might be somebody's blog, going by its name alone.
fn might_be_a_blog(host: &str) -> bool {
    let under = |known: &str| {
        let known = known.trim_end_matches('/');
        host == known || host.ends_with(&format!(".{known}"))
    };
    // A page on github.io is somebody's; the bare name isn't.
    let known = NOT_BLOGS
        .iter()
        .filter(|known| !known.ends_with('/') || host == known.trim_end_matches('/'))
        .any(|known| under(known));
    !known && !host.ends_with(".gov") && host.contains('.')
}

/// The first link to each other site in a post's HTML.
fn links(html: &str) -> Vec<(String, String)> {
    let anchors = Selector::parse("a[href]").expect("a selector that parses");
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for anchor in Html::parse_fragment(html).select(&anchors) {
        let Some(url) = anchor.value().attr("href") else {
            continue;
        };
        if let Some(site) = site_of(url)
            && seen.insert(site.clone())
        {
            found.push((site, url.to_string()));
        }
    }
    found
}

/// Where a blog's front page says its blogroll is: what it names as one in its head, and the
/// links on it called one. The page may be a list to read or a file of feeds.
pub fn roll_links(page: &str, base: &Url) -> Vec<Url> {
    let page = Html::parse_document(page);
    let named = Selector::parse("link[rel~=blogroll][href]").expect("a selector that parses");
    let anchors = Selector::parse("a[href]").expect("a selector that parses");
    let mut found: Vec<Url> = Vec::new();
    let mut add = |href: &str| {
        if let Ok(url) = base.join(href)
            && !found.contains(&url)
        {
            found.push(url);
        }
    };
    for link in page.select(&named) {
        add(link.value().attr("href").unwrap_or_default());
    }
    for anchor in page.select(&anchors) {
        let href = anchor.value().attr("href").unwrap_or_default();
        let text: String = anchor.text().collect();
        let text = text.trim().to_lowercase();
        let own = base.join(href).is_ok_and(|url| url.host() == base.host());
        let path = href.split(['?', '#']).next().unwrap_or_default();
        if own && (path.to_lowercase().contains("blogroll") || text == "blogroll") {
            add(href);
        }
    }
    found
}

/// What a blogroll lists, from its text: a file of feeds as OPML or JSON, or a page of
/// links. With them, the files the page says the list is in, for a page that draws its list
/// from one.
pub fn roll_from(text: &str, base: &Url) -> (Vec<Listed>, Vec<Url>) {
    if let Ok(outlines) = crate::opml::parse(text)
        && !outlines.is_empty()
    {
        let listed = outlines.into_iter().map(|outline| Listed {
            url: outline.site_url.unwrap_or_else(|| outline.feed_url.clone()),
            title: outline.title.unwrap_or_default(),
            feed: Some(outline.feed_url),
            note: None,
        });
        return (listed.collect(), Vec::new());
    }
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(text) {
        let mut listed = Vec::new();
        listed_in(&json, &mut listed);
        return (listed, Vec::new());
    }
    let page = Html::parse_document(text);
    let anchors = Selector::parse("a[href]").expect("a selector that parses");
    let within = Selector::parse("main a[href], article a[href]").expect("a selector that parses");
    // The links of the page's own text, where it says which part that is.
    let mut links: Vec<_> = page.select(&within).collect();
    if links.is_empty() {
        links = page.select(&anchors).collect();
    }
    let mine = site_of(base.as_str());
    let mut seen = HashSet::new();
    let mut listed = Vec::new();
    for anchor in links {
        let Some(url) = anchor.value().attr("href") else {
            continue;
        };
        if let Some(site) = site_of(url)
            && Some(&site) != mine.as_ref()
            && might_be_a_blog(&site)
            && seen.insert(site)
        {
            let title: String = anchor.text().collect();
            listed.push(Listed {
                url: url.to_string(),
                title: title.split_whitespace().collect::<Vec<_>>().join(" "),
                ..Default::default()
            });
        }
    }
    // A file the page names in passing, as a script that fills the list in does.
    let mut files = Vec::new();
    for word in text.split(['"', '\'', '`']) {
        let path = word
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let file = path.ends_with(".json") || path.ends_with(".opml") || path.ends_with(".xml");
        if file
            && path.contains("blogroll")
            && !word.contains(char::is_whitespace)
            && let Ok(url) = base.join(word)
            && !files.contains(&url)
        {
            files.push(url);
        }
    }
    (listed, files)
}

/// The blogs a JSON file lists: every object in it with a site's address under one of the
/// usual names.
fn listed_in(json: &serde_json::Value, listed: &mut Vec<Listed>) {
    let text = |object: &serde_json::Map<String, serde_json::Value>, names: &[&str]| {
        let found = names.iter().find_map(|name| object.get(*name)?.as_str());
        found
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    match json {
        serde_json::Value::Array(items) => items.iter().for_each(|item| listed_in(item, listed)),
        serde_json::Value::Object(object) => {
            let feed = text(object, &["xmlUrl", "feedUrl", "feed_url", "feed", "rss"]);
            let url = text(object, &["htmlUrl", "url", "site", "link", "href"]);
            match url
                .or_else(|| feed.clone())
                .filter(|url| url.starts_with("http"))
            {
                Some(url) => listed.push(Listed {
                    url,
                    feed: feed.filter(|feed| feed.starts_with("http")),
                    title: text(object, &["name", "title", "text"]).unwrap_or_default(),
                    note: text(object, &["description", "note", "about"]),
                }),
                None => object.values().for_each(|value| listed_in(value, listed)),
            }
        }
        _ => {}
    }
}

/// The sites these posts link to, and those the blogs list on their blogrolls, that aren't
/// subscribed to, passed over, plainly not a blog, or found to have no feed. First those
/// most blogs point to, then those most blogrolls list, then those known to have a feed,
/// then those linked from most posts that were read, then from most posts, then most lately.
pub fn sites(
    feeds: &[Feed],
    posts: &[Linking],
    rolls: &[(i64, Listed)],
    passed: &HashSet<String>,
    checked: &HashMap<String, Option<String>>,
) -> Vec<Site> {
    let mine: HashSet<String> = feeds
        .iter()
        .flat_map(|feed| [Some(feed.url.as_str()), feed.site_url.as_deref()])
        .flatten()
        .filter_map(site_of)
        .collect();
    let titles: HashMap<i64, &str> = feeds
        .iter()
        .map(|feed| (feed.id, feed.title.as_str()))
        .collect();
    type Found = (HashSet<i64>, usize, Vec<Cite>, Vec<Listing>);
    let mut found: HashMap<String, Found> = HashMap::new();
    for (feed_id, listed) in rolls {
        // A blog unsubscribed from no longer speaks for what it listed.
        let (Some(blog), Some(site)) = (titles.get(feed_id), site_of(&listed.url)) else {
            continue;
        };
        let no_feed = listed.feed.is_none() && matches!(checked.get(&site), Some(None));
        if mine.contains(&site) || passed.contains(&site) || no_feed || !might_be_a_blog(&site) {
            continue;
        }
        let (blogs, _, _, listings) = found.entry(site).or_default();
        blogs.insert(*feed_id);
        listings.push(Listing {
            feed_id: *feed_id,
            blog: blog.to_string(),
            listed: listed.clone(),
        });
    }
    for post in posts {
        for (site, url) in links(&post.html) {
            let no_feed = matches!(checked.get(&site), Some(None));
            if mine.contains(&site) || passed.contains(&site) || no_feed || !might_be_a_blog(&site)
            {
                continue;
            }
            let (blogs, read, cites, _) = found.entry(site).or_default();
            blogs.insert(post.feed_id);
            *read += usize::from(post.read);
            cites.push(Cite {
                url,
                post: post.title.clone(),
                blog: titles.get(&post.feed_id).copied().unwrap_or("").to_string(),
                published: post.published,
            });
        }
    }
    let mut sites: Vec<Site> = found
        .into_iter()
        .map(|(host, (blogs, read, mut cites, listed))| {
            cites.sort_by_key(|cite| std::cmp::Reverse(cite.published));
            let given = listed
                .iter()
                .find_map(|listing| listing.listed.feed.clone());
            Site {
                feed: checked.get(&host).cloned().flatten().or(given),
                listed,
                host,
                blogs: blogs.len(),
                read,
                cites,
            }
        })
        .collect();
    sites.sort_by(|a, b| {
        let latest = |site: &Site| site.cites.first().map_or(0, |cite| cite.published);
        let weight = |site: &Site| {
            let (cites, feed) = (site.cites.len(), site.feed.is_some());
            let listed = site.listed.len();
            (site.blogs, listed, feed, site.read, cites, latest(site))
        };
        weight(b).cmp(&weight(a)).then_with(|| a.host.cmp(&b.host))
    });
    sites
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Level;

    fn feed(id: i64, host: &str) -> Feed {
        Feed {
            id,
            url: format!("https://{host}/feed"),
            site_url: Some(format!("https://www.{host}/")),
            title: host.to_string(),
            source: None,
            etag: None,
            last_modified: None,
            last_error: None,
            full_text: None,
            level: Level::Normal,
            trial: None,
        }
    }

    fn post(feed_id: i64, title: &str, published: i64, read: bool, links: &[&str]) -> Linking {
        let html = links
            .iter()
            .map(|link| format!("<p>See <a href=\"{link}\">this</a>.</p>"))
            .collect();
        Linking {
            feed_id,
            title: title.to_string(),
            published,
            read,
            html,
        }
    }

    #[test]
    fn sites_are_counted_by_blog_and_what_isnt_a_blog_is_left_out() {
        let feeds = [feed(1, "one.example"), feed(2, "two.example")];
        let posts = [
            post(
                1,
                "First",
                10,
                false,
                &[
                    "https://www.far.example/a",
                    "https://far.example/b",
                    "https://en.wikipedia.org/wiki/X",
                    "https://two.example/hello",
                    "https://near.example/",
                    "mailto:someone@far.example",
                    "#top",
                ],
            ),
            post(1, "Second", 20, true, &["https://near.example/post"]),
            post(2, "Third", 30, false, &["https://far.example/c"]),
            post(2, "Fourth", 5, false, &["https://passed.example/"]),
        ];
        let passed = HashSet::from(["passed.example".to_string()]);
        let all = sites(&feeds, &posts, &[], &passed, &HashMap::new());
        // One found to have no feed is left out, and one with a feed has its address.
        let checked = HashMap::from([
            ("near.example".to_string(), None),
            (
                "far.example".to_string(),
                Some("https://far.example/feed".to_string()),
            ),
        ]);
        let known = sites(&feeds, &posts, &[], &passed, &checked);
        assert_eq!(known.len(), 1);
        assert_eq!(known[0].feed.as_deref(), Some("https://far.example/feed"));
        let sites = all;
        let hosts: Vec<&str> = sites.iter().map(|site| site.host.as_str()).collect();
        // Far has two blogs behind it, and near only one, though one who read it.
        assert_eq!(hosts, ["far.example", "near.example"]);
        assert_eq!((sites[0].blogs, sites[0].read), (2, 0));
        assert_eq!(
            sites[0].cites.len(),
            2,
            "a post's links to a site count once"
        );
        assert_eq!(sites[0].cites[0].url, "https://far.example/c");
        assert_eq!(sites[0].cites[0].post, "Third");
        assert_eq!(sites[0].cites[0].blog, "two.example");
        assert_eq!((sites[1].blogs, sites[1].read), (1, 1));
    }

    #[test]
    fn a_blogroll_is_found_and_read_in_each_of_its_shapes() {
        let base = Url::parse("https://one.example/").unwrap();
        let front = r#"<html><head><link rel="blogroll" href="/roll.opml"></head><body>
            <a href="/blogroll/">blogroll</a> <a href="https://else.example/blogroll">theirs</a>
            <a href="/about">About</a></body></html>"#;
        let links: Vec<String> = roll_links(front, &base)
            .iter()
            .map(Url::to_string)
            .collect();
        assert_eq!(
            links,
            [
                "https://one.example/roll.opml",
                "https://one.example/blogroll/"
            ]
        );

        let opml = r#"<opml version="2.0"><body>
            <outline text="A" xmlUrl="https://a.example/feed" htmlUrl="https://a.example"/>
            </body></opml>"#;
        let (listed, files) = roll_from(opml, &base);
        assert!(files.is_empty());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].url, "https://a.example");
        assert_eq!(listed[0].feed.as_deref(), Some("https://a.example/feed"));

        let json = r#"[{"name": "B", "htmlUrl": "https://b.example/",
            "xmlUrl": "https://b.example/rss", "description": "Good."}]"#;
        let (listed, _) = roll_from(json, &base);
        assert_eq!(listed[0].title, "B");
        assert_eq!(listed[0].note.as_deref(), Some("Good."));
        assert_eq!(listed[0].feed.as_deref(), Some("https://b.example/rss"));

        // A page of links: those of its text to other sites, each site once.
        let page = r#"<html><body><nav><a href="https://nav.example/">Nav</a></nav><main>
            <a href="https://c.example/">C's   blog</a> <a href="https://c.example/about">again</a>
            <a href="/about">me</a> <a href="https://github.com/c">code</a></main>
            <script>fetch('/assets/blogroll.json?v=1')</script></body></html>"#;
        let (listed, files) = roll_from(page, &base);
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].url.as_str(), listed[0].title.as_str()),
            ("https://c.example/", "C's blog")
        );
        let files: Vec<String> = files.iter().map(Url::to_string).collect();
        assert_eq!(files, ["https://one.example/assets/blogroll.json?v=1"]);
    }

    #[test]
    fn a_blog_on_a_blogroll_is_a_site_with_its_reason() {
        let feeds = [feed(1, "one.example"), feed(2, "two.example")];
        let posts = [post(2, "Third", 30, false, &["https://far.example/c"])];
        let listed = |url: &str, feed: Option<&str>| Listed {
            url: url.to_string(),
            feed: feed.map(str::to_string),
            title: "Far".to_string(),
            note: Some("Worth it.".to_string()),
        };
        let rolls = [
            (
                1,
                listed("https://www.far.example/", Some("https://far.example/feed")),
            ),
            (1, listed("https://only.example/", None)),
            (1, listed("https://two.example/", None)),
            (9, listed("https://gone.example/", None)),
        ];
        let sites = sites(&feeds, &posts, &rolls, &HashSet::new(), &HashMap::new());
        let hosts: Vec<&str> = sites.iter().map(|site| site.host.as_str()).collect();
        assert_eq!(hosts, ["far.example", "only.example"]);
        // Listed by one and linked to by another: two blogs, and the feed the list gave.
        assert_eq!(sites[0].blogs, 2);
        assert_eq!(sites[0].feed.as_deref(), Some("https://far.example/feed"));
        assert_eq!(sites[0].listed[0].blog, "one.example");
        assert!(sites[1].cites.is_empty());
    }

    #[test]
    fn a_host_that_might_be_a_blog() {
        assert!(might_be_a_blog("gwern.net"));
        assert!(might_be_a_blog("mitsuhiko.github.io"));
        assert!(!might_be_a_blog("github.io"));
        assert!(!might_be_a_blog("gist.github.com"));
        assert!(!might_be_a_blog("pmc.ncbi.nlm.nih.gov"));
        assert!(!might_be_a_blog("ssa.gov"));
        assert!(!might_be_a_blog("localhost"));
        assert_eq!(
            site_of("https://WWW.Example.com/a?b").as_deref(),
            Some("example.com")
        );
        assert_eq!(site_of("mailto:a@example.com"), None);
    }
}

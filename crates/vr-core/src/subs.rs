//! The subscriptions as a file to edit by hand, `feeds.toml`:
//!
//! ```toml
//! [[feed]]
//! url = "dynomight.net"        # a site, or its feed's own address
//!
//! [[feed]]
//! url = "https://simonwillison.net/atom/everything/"
//! title = "Simon Willison"     # shown in place of the feed's own title
//!
//! [[feed]]
//! url = "theangrygm.com"
//! full_text = true             # read its posts from their own pages; false for never
//! level = "pinned"             # above the rest, every post shown until read; or "quiet"
//!
//! [[source]]                   # somewhere to look through with :browse, not subscribed to
//! name = "hn"                  # :browse hn. Hacker News and Lobsters are there unasked
//! url = "https://news.ycombinator.com/rss"
//! ```
//!
//! The program subscribes to whatever the file lists that the database doesn't have, so a fresh
//! database fills itself. Subscribing and unsubscribing in the program edit the file, keeping its
//! comments and layout.

use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, value};

use crate::store::Level;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The address as written: a site or a feed.
    pub url: String,
    pub title: Option<String>,
    /// Whether to read its posts from their own pages, when the file says: `true` for a feed
    /// of summaries the program takes for whole posts, `false` for the other mistake.
    pub full_text: Option<bool>,
    /// How much of it reaches the outline: `"pinned"` or `"quiet"`, and the usual when the
    /// file doesn't say.
    pub level: Level,
    /// Whether it's on trial: `trial = true`, which the program takes out when it stays.
    pub trial: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum SubsError {
    #[error("{0}: {1}")]
    Io(String, std::io::Error),
    #[error("{0}: {1}")]
    Toml(String, String),
}

/// A place to look through for things to read, and not a subscription: an aggregator's feed.
/// It's fetched when it's asked for, and nothing of it is kept or put in the outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// What's typed after `:browse` for it.
    pub name: String,
    pub title: String,
    pub url: String,
    /// What it's about, for one that keeps to a subject.
    pub topic: Option<String>,
}

/// The fewest points a Hacker News story found by a search needs, with nothing said.
const POINTS: i64 = 30;

impl Source {
    fn new(name: &str, title: &str, url: &str) -> Self {
        let (name, title, url) = (name.to_string(), title.to_string(), url.to_string());
        let topic = None;
        Self {
            name,
            title,
            url,
            topic,
        }
    }

    fn about(topic: &str, name: &str, title: &str, url: &str) -> Self {
        let mut source = Self::new(name, title, url);
        source.topic = Some(topic.to_string());
        source
    }

    /// Of these, the ones the queue takes with nothing said: those that keep to a subject.
    pub fn in_queue(sources: Vec<Source>) -> Vec<Source> {
        let about = |source: &Source| source.topic.is_some();
        sources.into_iter().filter(about).collect()
    }

    /// Where Lobsters keeps the stories under these tags, which commas or spaces part.
    pub fn lobsters(tags: &str) -> String {
        let tags: Vec<&str> = tags
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|tag| !tag.is_empty())
            .collect();
        format!("https://lobste.rs/t/{}.rss", tags.join(","))
    }

    /// Where the Hacker News stories a search finds are, those with this many points or more.
    pub fn hacker_news(query: &str, points: i64) -> String {
        let points = points.to_string();
        let search = [("q", query.trim()), ("points", points.as_str())];
        url::Url::parse_with_params("https://hnrss.org/newest", search)
            .map_or_else(|_| "https://hnrss.org/newest".to_string(), String::from)
    }

    /// The sources there are with nothing said: aggregators and streams of posts from people's
    /// own blogs, and then the ones that keep to a subject.
    pub fn usual() -> Vec<Source> {
        let kagi =
            |category: &str| format!("https://kagi.com/api/v1/smallweb/feed/?cat={category}");
        vec![
            Source::new("hn", "Hacker News", "https://news.ycombinator.com/rss"),
            Source::new(
                "best",
                "Hacker News: the best of late",
                "https://hnrss.org/best",
            ),
            Source::new("lobsters", "Lobsters", "https://lobste.rs/rss"),
            Source::new(
                "smallweb",
                "Kagi Small Web",
                "https://kagi.com/api/v1/smallweb/feed/",
            ),
            Source::new(
                "bear",
                "Bear Blog: trending",
                "https://bearblog.dev/discover/feed/",
            ),
            Source::new("rpg", "RPG Planet", "https://campaignwiki.org/rpg/feed.xml"),
            Source::new(
                "blogroll",
                "blogroll.org: newly listed",
                "https://blogroll.org/feed",
            ),
            Source::about(
                "programming",
                "programming",
                "Lobsters: programming",
                &Source::lobsters("programming, plt, compilers"),
            ),
            Source::about(
                "programming",
                "small-programming",
                "Kagi Small Web: programming",
                &kagi("programming"),
            ),
            Source::about("tech", "small-tech", "Kagi Small Web: tech", &kagi("tech")),
            Source::about("ai", "ai", "Lobsters: AI", &Source::lobsters("ai")),
            Source::about(
                "ai",
                "hn-ai",
                "Hacker News: AI",
                &Source::hacker_news("AI OR LLM", 150),
            ),
            Source::about("ai", "small-ai", "Kagi Small Web: AI", &kagi("ai")),
            Source::about(
                "philosophy",
                "philosophy",
                "Lobsters: philosophy",
                &Source::lobsters("philosophy"),
            ),
            Source::about("philosophy", "aeon", "Aeon", "https://aeon.co/feed.rss"),
            Source::about(
                "philosophy",
                "dailynous",
                "Daily Nous",
                "https://dailynous.com/feed/",
            ),
            Source::about(
                "philosophy",
                "3qd",
                "3 Quarks Daily",
                "https://3quarksdaily.com/feed",
            ),
            Source::about(
                "philosophy",
                "small-essays",
                "Kagi Small Web: essays",
                &kagi("essays"),
            ),
            Source::about(
                "jewish",
                "lehrhaus",
                "The Lehrhaus",
                "https://thelehrhaus.com/feed/",
            ),
            Source::about(
                "jewish",
                "jrb",
                "Jewish Review of Books",
                "https://jewishreviewofbooks.com/feed/",
            ),
        ]
    }
}

/// Whether a title has one of the muted words or phrases in it, as whole words in any case:
/// "trump" mutes "Trump's tariffs" and leaves "A trumpet lesson".
pub fn is_muted(title: &str, muted: &[String]) -> bool {
    let words = |text: &str| -> String {
        let lower = text.to_lowercase();
        let words = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty());
        format!(" {} ", words.collect::<Vec<_>>().join(" "))
    };
    let title = words(title);
    muted
        .iter()
        .map(|phrase| words(phrase))
        .any(|phrase| phrase.trim() != "" && title.contains(&phrase))
}

#[derive(Debug, Clone)]
pub struct FeedsFile {
    path: PathBuf,
}

const HEADER: &str = "# vimreader's subscriptions. Each is a site or its feed's address, and may have a title\n\
                      # to show in place of the feed's own. Edit it freely: what's listed here and not yet\n\
                      # subscribed to is subscribed to at start, or with :sync.\n";

impl FeedsFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn name(&self) -> String {
        self.path.display().to_string()
    }

    /// The file as a document. One that isn't there yet is empty but for its heading.
    fn document(&self) -> Result<DocumentMut, SubsError> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => HEADER.to_string(),
            Err(error) => return Err(SubsError::Io(self.name(), error)),
        };
        let document: DocumentMut = text
            .parse()
            .map_err(|e: toml_edit::TomlError| SubsError::Toml(self.name(), e.to_string()))?;
        match document.get("feed") {
            None | Some(Item::ArrayOfTables(_)) => Ok(document),
            Some(_) => Err(SubsError::Toml(
                self.name(),
                "feed must be written as [[feed]]".into(),
            )),
        }
    }

    fn write(&self, document: &DocumentMut) -> Result<(), SubsError> {
        let io = |error| SubsError::Io(self.name(), error);
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(io)?;
        }
        std::fs::write(&self.path, document.to_string()).map_err(io)
    }

    /// What the file lists, in its order. Nothing when there's no file.
    pub fn read(&self) -> Result<Vec<Entry>, SubsError> {
        let document = self.document()?;
        let Some(feeds) = document.get("feed").and_then(Item::as_array_of_tables) else {
            return Ok(Vec::new());
        };
        feeds
            .iter()
            .enumerate()
            .map(|(index, table)| {
                let text = |key: &str| {
                    table
                        .get(key)
                        .and_then(Item::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                };
                let url = text("url").ok_or_else(|| {
                    SubsError::Toml(
                        self.name(),
                        format!("[[feed]] number {} has no url", index + 1),
                    )
                })?;
                Ok(Entry {
                    url: url.to_string(),
                    title: text("title").map(str::to_string),
                    full_text: table.get("full_text").and_then(Item::as_bool),
                    level: text("level").map_or(Level::Normal, Level::named),
                    trial: table.get("trial").and_then(Item::as_bool) == Some(true),
                })
            })
            .collect()
    }

    /// The sources: the file's `[[source]]` entries first, then the usual ones the file
    /// doesn't name again. An entry with no name is named by its title, in small letters.
    pub fn sources(&self) -> Result<Vec<Source>, SubsError> {
        let document = self.document()?;
        let mut sources = Vec::new();
        let listed = document.get("source").and_then(Item::as_array_of_tables);
        for (index, table) in listed.into_iter().flatten().enumerate() {
            let text = |key: &str| {
                let value = table.get(key).and_then(Item::as_str).map(str::trim);
                value.filter(|s| !s.is_empty())
            };
            // An address, or what to ask Lobsters or Hacker News for.
            let points = table.get("points").and_then(Item::as_integer);
            let (url, made) = match (text("url"), text("lobsters"), text("hn")) {
                (Some(url), _, _) => (url.to_string(), None),
                (None, Some(tags), _) => {
                    (Source::lobsters(tags), Some(format!("Lobsters: {tags}")))
                }
                (None, None, Some(query)) => (
                    Source::hacker_news(query, points.unwrap_or(POINTS)),
                    Some(format!("Hacker News: {query}")),
                ),
                (None, None, None) => {
                    let what = format!("[[source]] number {} has no url", index + 1);
                    return Err(SubsError::Toml(self.name(), what));
                }
            };
            let title = text("title")
                .or(text("name"))
                .map(str::to_string)
                .or(made)
                .unwrap_or_else(|| url.clone());
            let name = text("name").map_or_else(|| title.to_lowercase(), str::to_lowercase);
            let mut source = Source::new(&name, &title, &url);
            source.topic = text("topic").map(str::to_lowercase);
            sources.push(source);
        }
        for usual in Source::usual() {
            if sources.iter().all(|source| source.name != usual.name) {
                sources.push(usual);
            }
        }
        Ok(sources)
    }

    /// The words and phrases of `[browse] mute`: a link with one in its title is left out of
    /// what a source lists.
    pub fn muted(&self) -> Result<Vec<String>, SubsError> {
        let document = self.document()?;
        let listed = document
            .get("browse")
            .and_then(|browse| browse.get("mute"))
            .and_then(Item::as_array);
        Ok(listed
            .into_iter()
            .flatten()
            .filter_map(|word| word.as_str())
            .map(|word| word.trim().to_string())
            .filter(|word| !word.is_empty())
            .collect())
    }

    /// The sources the queue is made from: those `[browse] queue` names, or with nothing said,
    /// every one that keeps to a subject.
    pub fn queue(&self) -> Result<Vec<Source>, SubsError> {
        let document = self.document()?;
        let sources = self.sources()?;
        let named = document
            .get("browse")
            .and_then(|browse| browse.get("queue"))
            .and_then(Item::as_array);
        let Some(named) = named else {
            return Ok(Source::in_queue(sources));
        };
        let mut chosen = Vec::new();
        for name in named.iter().filter_map(|name| name.as_str()) {
            let name = name.trim().to_lowercase();
            // A subject stands for all its sources.
            let fits = |source: &&Source| {
                source.name == name || source.topic.as_deref() == Some(name.as_str())
            };
            let found: Vec<Source> = sources.iter().filter(fits).cloned().collect();
            if found.is_empty() {
                let what = format!("[browse] queue names {name}, which is no source or subject");
                return Err(SubsError::Toml(self.name(), what));
            }
            for source in found {
                if chosen.iter().all(|had: &Source| had.name != source.name) {
                    chosen.push(source);
                }
            }
        }
        Ok(chosen)
    }

    /// Writes a feed's level into its entry, the first whose address is one of these, or takes
    /// the line out for the usual level. False when the file has no such entry.
    pub fn set_level(&self, urls: &[&str], level: Level) -> Result<bool, SubsError> {
        let mut document = self.document()?;
        let entry = document
            .get_mut("feed")
            .and_then(Item::as_array_of_tables_mut)
            .and_then(|feeds| {
                feeds.iter_mut().find(|table| {
                    let url = table.get("url").and_then(Item::as_str);
                    url.is_some_and(|url| urls.contains(&url.trim()))
                })
            });
        let Some(entry) = entry else {
            return Ok(false);
        };
        match level {
            Level::Normal => {
                entry.remove("level");
            }
            level => entry["level"] = value(level.name()),
        }
        self.write(&document)?;
        Ok(true)
    }

    /// Marks a feed's entry as on trial, or takes the mark out. False when the file has no
    /// such entry.
    pub fn set_trial(&self, urls: &[&str], trial: bool) -> Result<bool, SubsError> {
        let mut document = self.document()?;
        let entry = document
            .get_mut("feed")
            .and_then(Item::as_array_of_tables_mut)
            .and_then(|feeds| {
                feeds.iter_mut().find(|table| {
                    let url = table.get("url").and_then(Item::as_str);
                    url.is_some_and(|url| urls.contains(&url.trim()))
                })
            });
        let Some(entry) = entry else {
            return Ok(false);
        };
        match trial {
            true => entry["trial"] = value(true),
            false => {
                entry.remove("trial");
            }
        }
        self.write(&document)?;
        Ok(true)
    }

    /// Lists a feed, at the end, unless an entry with that address is there. True when it was
    /// added.
    pub fn add(&self, url: &str, title: Option<&str>) -> Result<bool, SubsError> {
        if self.read()?.iter().any(|entry| entry.url == url) {
            return Ok(false);
        }
        // Written onto the file's end as text, so nothing above it moves.
        let mut text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => HEADER.to_string(),
            Err(error) => return Err(SubsError::Io(self.name(), error)),
        };
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("\n[[feed]]\nurl = {}\n", value(url)));
        if let Some(title) = title {
            text.push_str(&format!("title = {}\n", value(title)));
        }
        let io = |error| SubsError::Io(self.name(), error);
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(io)?;
        }
        std::fs::write(&self.path, text).map_err(io)?;
        Ok(true)
    }

    /// Takes out every entry with one of these addresses. Returns how many went.
    pub fn remove(&self, urls: &[&str]) -> Result<usize, SubsError> {
        let mut document = self.document()?;
        let Some(feeds) = document
            .get_mut("feed")
            .and_then(Item::as_array_of_tables_mut)
        else {
            return Ok(0);
        };
        // A comment straight above an entry goes with it. One set apart by a blank line, as the
        // file's heading is, stays: it's handed to the entry after, or to the file's end.
        let mut kept = Vec::new();
        let mut carried = String::new();
        let mut removed = 0;
        for mut table in feeds.iter().cloned() {
            let prefix = table
                .decor()
                .prefix()
                .and_then(|prefix| prefix.as_str())
                .unwrap_or("");
            let listed = table
                .get("url")
                .and_then(Item::as_str)
                .is_some_and(|url| urls.contains(&url.trim()));
            if listed {
                let apart = prefix.rfind("\n\n").map_or(0, |at| at + 2);
                carried.push_str(&prefix[..apart]);
                removed += 1;
            } else {
                if !carried.is_empty() {
                    // The blank line that set the comment apart is already in what's carried.
                    let prefix = format!(
                        "{}{}",
                        std::mem::take(&mut carried),
                        prefix.trim_start_matches('\n')
                    );
                    table.decor_mut().set_prefix(prefix);
                }
                kept.push(table);
            }
        }
        feeds.clear();
        kept.into_iter().for_each(|table| feeds.push(table));
        if !carried.is_empty() {
            let trailing = document.trailing().as_str().unwrap_or("").to_string();
            document.set_trailing(format!("{}\n{trailing}", carried.trim_end_matches('\n')));
        }
        if removed > 0 {
            self.write(&document)?;
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, text: Option<&str>) -> FeedsFile {
        let folder =
            std::env::temp_dir().join(format!("vimreader-subs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let file = FeedsFile::new(folder.join("nested/feeds.toml"));
        if let Some(text) = text {
            std::fs::create_dir_all(file.path().parent().unwrap()).unwrap();
            std::fs::write(file.path(), text).unwrap();
        }
        file
    }

    #[test]
    fn reads_the_choice_of_full_text() {
        let file = file(
            "full-text",
            Some(
                "[[feed]]\nurl = \"a.example\"\nfull_text = true\n\n[[feed]]\nurl = \"b.example\"\nfull_text = false\n\n[[feed]]\nurl = \"c.example\"\n",
            ),
        );
        let choices: Vec<Option<bool>> = file
            .read()
            .unwrap()
            .iter()
            .map(|entry| entry.full_text)
            .collect();
        assert_eq!(choices, [Some(true), Some(false), None]);
    }

    #[test]
    fn a_level_is_read_written_and_taken_out() {
        let file = file(
            "level",
            Some(
                "# mine\n[[feed]]\nurl = \"a.example\"\n\n[[feed]]\nurl = \"b.example\" # b\nlevel = \"quiet\"\n",
            ),
        );
        let levels = |file: &FeedsFile| -> Vec<Level> {
            file.read()
                .unwrap()
                .iter()
                .map(|entry| entry.level)
                .collect()
        };
        assert_eq!(levels(&file), [Level::Normal, Level::Quiet]);
        assert!(
            file.set_level(&["https://a.example/feed", "a.example"], Level::Pinned)
                .unwrap()
        );
        assert!(file.set_level(&["b.example"], Level::Normal).unwrap());
        assert!(!file.set_level(&["c.example"], Level::Quiet).unwrap());
        assert_eq!(levels(&file), [Level::Pinned, Level::Normal]);
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert_eq!(
            text,
            "# mine\n[[feed]]\nurl = \"a.example\"\nlevel = \"pinned\"\n\n[[feed]]\nurl = \"b.example\" # b\n"
        );
    }

    #[test]
    fn sources_are_the_file_s_and_then_the_usual() {
        let file = file(
            "sources",
            Some(
                "[[feed]]\nurl = \"a.example\"\n\n[[source]]\ntitle = \"Small Web\"\nurl = \"https://kagi.com/smallweb/feed\"\n\n[[source]]\nname = \"HN\"\ntitle = \"Best of HN\"\nurl = \"https://news.ycombinator.com/best/rss\"\n",
            ),
        );
        let sources = file.sources().unwrap();
        let names: Vec<(&str, &str)> = sources
            .iter()
            .map(|source| (source.name.as_str(), source.title.as_str()))
            .collect();
        assert_eq!(
            names[..3],
            [
                ("small web", "Small Web"),
                ("hn", "Best of HN"),
                ("best", "Hacker News: the best of late")
            ]
        );
        assert_eq!(names.len(), Source::usual().len() + 1);
        assert_eq!(
            file.read().unwrap().len(),
            1,
            "a source isn't a subscription"
        );
    }

    #[test]
    fn a_source_by_what_to_ask_for() {
        let file = file(
            "asked",
            Some(
                "[[source]]\nlobsters = \"rust, zig\"\ntopic = \"Programming\"\n\n\
             [[source]]\nname = \"torah\"\nhn = \"talmud OR torah\"\npoints = 5\n\n\
             [[source]]\nhn = \"stoicism\"\n\n\
             [browse]\nmute = [\"trump\", \" White House \", \"\"]\n",
            ),
        );
        let sources = file.sources().unwrap();
        assert_eq!(sources[0].title, "Lobsters: rust, zig");
        assert_eq!(sources[0].url, "https://lobste.rs/t/rust,zig.rss");
        assert_eq!(sources[0].topic.as_deref(), Some("programming"));
        assert_eq!(sources[1].name, "torah");
        assert_eq!(
            sources[1].url,
            "https://hnrss.org/newest?q=talmud+OR+torah&points=5"
        );
        assert_eq!(
            sources[2].url,
            "https://hnrss.org/newest?q=stoicism&points=30"
        );
        assert!(sources.iter().any(|source| source.name == "aeon"));
        assert_eq!(file.muted().unwrap(), ["trump", "White House"]);
    }

    #[test]
    fn the_queue_is_the_subjects_or_what_is_named() {
        let usual = file("queue-usual", Some("[[feed]]\nurl = \"a.example\"\n"));
        let queue = usual.queue().unwrap();
        assert!(queue.iter().all(|source| source.topic.is_some()));
        assert!(queue.iter().any(|source| source.name == "aeon"));
        let named = file(
            "queue-named",
            Some("[browse]\nqueue = [\"Jewish\", \"hn\", \"lehrhaus\"]\n"),
        );
        let names: Vec<String> = named.queue().unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["lehrhaus", "jrb", "hn"]);
        let wrong = file("queue-wrong", Some("[browse]\nqueue = [\"nowhere\"]\n"));
        assert!(wrong.queue().is_err());
    }

    #[test]
    fn a_trial_is_marked_and_the_mark_taken_out() {
        let file = file("trial", Some("[[feed]]\nurl = \"a.example\"\n"));
        assert!(!file.read().unwrap()[0].trial);
        assert!(file.set_trial(&["a.example"], true).unwrap());
        assert!(file.read().unwrap()[0].trial);
        assert!(file.set_trial(&["a.example"], false).unwrap());
        assert!(!file.read().unwrap()[0].trial);
        assert!(!file.set_trial(&["b.example"], true).unwrap());
    }

    #[test]
    fn muting_is_by_whole_words() {
        let muted = ["trump".to_string(), "white house".to_string()];
        assert!(is_muted("Trump's tariffs, explained", &muted));
        assert!(is_muted("What the White-House said", &muted));
        assert!(!is_muted("A trumpet lesson", &muted));
        assert!(!is_muted("A white horse in the house", &muted));
        assert!(!is_muted("Anything", &[]));
    }

    #[test]
    fn reads_what_is_listed() {
        let file = file(
            "reads",
            Some(
                "# mine\n[[feed]]\nurl = \" dynomight.net \"\n\n[[feed]]\nurl = \"https://a.example/feed\"\ntitle = \"A\"\n",
            ),
        );
        assert_eq!(
            file.read().unwrap(),
            [
                Entry {
                    url: "dynomight.net".into(),
                    title: None,
                    full_text: None,
                    level: Level::Normal,
                    trial: false,
                },
                Entry {
                    url: "https://a.example/feed".into(),
                    title: Some("A".into()),
                    full_text: None,
                    level: Level::Normal,
                    trial: false,
                },
            ]
        );
    }

    #[test]
    fn no_file_is_no_feeds_and_adding_makes_one() {
        let file = file("adds", None);
        assert!(file.read().unwrap().is_empty());
        assert!(file.add("https://a.example/feed", None).unwrap());
        assert!(!file.add("https://a.example/feed", None).unwrap());
        assert!(file.add("b.example", Some("B")).unwrap());
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(text.starts_with("# vimreader's subscriptions"), "{text}");
        assert!(text.ends_with(":sync.\n\n[[feed]]\nurl = \"https://a.example/feed\"\n\n[[feed]]\nurl = \"b.example\"\ntitle = \"B\"\n"), "{text}");
        assert_eq!(file.read().unwrap().len(), 2);
    }

    #[test]
    fn removing_keeps_the_comments() {
        let file = file(
            "removes",
            Some(
                "# mine\n\n# the good one\n[[feed]]\nurl = \"a.example\" # a note\n\n[[feed]]\nurl = \"b.example\"\n",
            ),
        );
        assert_eq!(file.remove(&["b.example", "c.example"]).unwrap(), 1);
        let left = "# mine\n\n# the good one\n[[feed]]\nurl = \"a.example\" # a note\n";
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), left);
        // The first entry's own comment goes with it, and the file's heading stays.
        file.add("c.example", None).unwrap();
        assert_eq!(file.remove(&["a.example"]).unwrap(), 1);
        assert_eq!(
            std::fs::read_to_string(file.path()).unwrap(),
            "# mine\n\n[[feed]]\nurl = \"c.example\"\n"
        );
        assert_eq!(file.remove(&["c.example"]).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), "# mine\n");
    }

    #[test]
    fn mistakes_are_named() {
        let no_url = file("no-url", Some("[[feed]]\ntitle = \"A\"\n"));
        assert!(
            no_url
                .read()
                .unwrap_err()
                .to_string()
                .ends_with("[[feed]] number 1 has no url")
        );
        let wrong = file("wrong", Some("feed = [\"a.example\"]\n"));
        assert!(
            wrong
                .read()
                .unwrap_err()
                .to_string()
                .ends_with("feed must be written as [[feed]]")
        );
        assert!(file("broken", Some("[[feed\n")).read().is_err());
    }
}

//! The program's state, what each key does to it, and how it's drawn.
//!
//! Home is an outline: every subscription, the one that published last on top, with its latest
//! posts folded under it. There are no unread counts, and a post that has been read looks as
//! one that hasn't. Opening a post puts the reader over the outline.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Padding, Paragraph};
use unicode_width::UnicodeWidthStr;
use vr_core::dict::{self, Kind, Part};
use vr_core::doc::{self, Doc, Inline};
use vr_core::elsewhere::{self, Site};
use vr_core::fetch::{Fetched, NewPost, Outcome};
use vr_core::opml;
use vr_core::store::{Feed, Hit, Level, PostHead, Store, StoreError};
use vr_core::subs::{Entry, FeedsFile, Source, is_muted};
use vr_core::taste::{self, Rated, Taste};

use crate::graphics;
use crate::hints::{self, Menu, Place as KeyPlace};
use crate::jobs::{Done, Jobs, QUEUE};
use crate::jump::Jump;
use crate::layout::{Pictures, Target, fit, lay_out, wrap};
use crate::picker::{Item, Picker};
use crate::reader::{Reader, Shown, View};
use crate::theme;

type Result<T> = std::result::Result<T, StoreError>;

/// How many posts an open subscription shows before it's opened all the way.
const RECENT: usize = 3;
/// A day, in seconds.
const DAY: i64 = 86_400;
/// How long after the last fetch of every subscription the next one starts by itself, in
/// seconds: the reader may be left running for days, hidden and shown again.
const REFRESH_EVERY: i64 = 30 * 60;
/// How fast a post is taken to be read, for the minutes beside it.
const WORDS_A_MINUTE: usize = 230;
/// How long a trial runs: three weeks.
const TRIAL: i64 = 21 * DAY;
/// A list of personal blogs to choose from: those that have done well on Hacker News.
const BLOGS: &str =
    "https://raw.githubusercontent.com/outcoldman/hackernews-personal-blogs/master/list.opml";
/// How long the list is kept before it's fetched again, in seconds: a month.
const BLOGS_KEPT: i64 = 30 * 24 * 60 * 60;
/// How many places the outline's cursor has jumped from are kept to go back to.
const JUMPS: usize = 50;
/// The id the shelf has where a blog has its own: no blog's.
const SHELF: i64 = 0;
/// How far down a pinned blog's posts are looked through for ones not yet read.
const PINNED_MOST: usize = 10;
/// The widest the outline and a post's text are drawn.
const OUTLINE_WIDTH: u16 = 100;
const TEXT_WIDTH: u16 = 76;
/// The lines kept between the cursor and the window's edge.
const SCROLL_OFF: usize = 3;
/// The most columns a dictionary entry's text is wrapped to.
const ENTRY_WIDTH: usize = 68;
/// The most posts a search of every post lists.
const MOST_HITS: usize = 200;

const HELP: &[(&str, &str)] = &[
    ("", "In the outline"),
    ("j k  J K", "down, up; next, previous subscription"),
    ("gg G  C-d C-u", "top, bottom; half a page down, up"),
    (
        "H M L",
        "to the top, middle, bottom of what the window shows",
    ),
    ("Enter", "read the post"),
    (
        "l h",
        "show more of the blog the cursor is in, or less: its name, its latest posts, all",
    ),
    ("za zo zc zO", "fold: toggle, open, close, show all posts"),
    ("zM zR", "close every fold, open every fold"),
    (
        "Space e",
        "the sites your blogs link to: Enter what a site has, p the page linked, a add, d pass",
    ),
    (
        "Space f",
        "find a blog by typing, in a list of those Hacker News has liked, to look through it",
    ),
    (
        "Space b",
        "choose what to look through by typing: a source, or the blog of the page being read",
    ),
    (
        ":browse hn",
        "look through Hacker News, another source, or any site: nothing is subscribed",
    ),
    (
        ":queue",
        "the newest from each source that keeps to a subject, less what's muted or was opened",
    ),
    (
        ":browse",
        "in a page a link led to: what else its blog has, before :add subscribes",
    ),
    (
        "C-o C-i",
        "back to where the cursor was before gg, G or a line's number; forward",
    ),
    ("< >", "the blog a level up, to pinned; down, to quiet"),
    (
        "S",
        "put the post on the shelf to read later, or take it off; in a post too",
    ),
    (
        "+ -",
        "like the post, or not, or take it back: the queue is ordered by these; :why says how",
    ),
    ("m  o", "mark read or not; open in the browser"),
    ("r  /", "fetch every subscription; search, Esc to clear"),
    ("", ""),
    ("", "In a post"),
    (
        "h j k l  w b e",
        "the cursor: by character and line; by word",
    ),
    ("0 ^ $  { }", "the line's start, first word, end; by block"),
    ("gg G  C-d C-u", "top, bottom; half a page down, up"),
    (
        "H M L",
        "to the top, middle, bottom of what the window shows",
    ),
    ("Space Space  C-f C-b", "a page down, down, up"),
    ("]] [[", "the next, the previous heading"),
    ("C-e C-y", "the window alone, a line down, up"),
    ("Tab S-Tab", "the next, the previous link or footnote"),
    (
        "Enter",
        "read the link under the cursor here, or open the line's footnote",
    ),
    (
        "gl",
        "the page's links as a list: Enter reads one here, o opens it, y copies it, a subscribes",
    ),
    (
        "gy",
        "copy the address of the link under the cursor, or of the page",
    ),
    (
        "gx",
        "open the link or picture under the cursor in the browser",
    ),
    (
        "3j 2w 5G",
        "a count before a key does it that many times, or goes to the line",
    ),
    ("s", "jump: type what you see, then the letter beside it"),
    (
        "/  n N",
        "search the post, with letters to jump by; the next, the previous",
    ),
    (
        "zt zz zb",
        "the cursor's line to the window's top, middle, bottom",
    ),
    ("za Enter", "open or shut the box on the cursor's line"),
    ("K", "what the word under the cursor means"),
    ("C-o C-i", "back from a link, and forward again"),
    ("]b [b", "the next, the previous post from the same blog"),
    (
        "f  o  m",
        "full text or the feed's; the post in the browser; not read",
    ),
    ("", ""),
    (
        ":add <address>",
        "subscribe to a site or a feed, or with no address to the link",
    ),
    (
        ":try <address>",
        "subscribe for three weeks: it stays if its posts are opened, and goes if not; t in a list",
    ),
    (
        ":keep",
        "end the trial of the blog under the cursor: it stays",
    ),
    (":import <file>", "subscribe to an OPML file's feeds"),
    (
        ":sync",
        "subscribe to what feeds.toml lists and isn't here yet",
    ),
    (":unsubscribe", "drop the subscription under the cursor"),
    (
        ":set nu rnu",
        "line numbers, from the cursor; nonu, nornu for off",
    ),
    (
        ":search <words>",
        "every post with the words, the best match first",
    ),
    ("q Esc", "back"),
    (":q", "quit"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fold {
    Closed,
    Recent,
    All,
}

struct FeedView {
    feed: Feed,
    /// Newest first.
    posts: Vec<PostHead>,
}

/// A line of the outline, as indices into `feeds` and a feed's `posts`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    Feed(usize),
    Post(usize, usize),
}

/// What the cursor is on, by id, to find it again after the outline is rebuilt.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Under {
    Feed(i64),
    Post(i64),
    /// A post where it is on the shelf, and not under its blog.
    Shelved(i64),
}

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Normal,
    Command(String),
    Search,
}

pub struct App {
    store: Store,
    jobs: Jobs,
    feeds: Vec<FeedView>,
    folds: HashMap<i64, Fold>,
    rows: Vec<Row>,
    cursor: usize,
    top: usize,
    height: usize,
    mode: Mode,
    filter: String,
    reader: Option<Reader>,
    status: String,
    /// Fetches asked for and not yet back, out of how many, and the posts they've brought.
    pending: usize,
    asked: usize,
    new_posts: usize,
    /// When every subscription was last asked for, by the clock on the wall: one that stops
    /// while the machine sleeps would leave the morning with last night's posts.
    refreshed: i64,
    /// Whether the fetch under way started by itself, which says nothing when it brings nothing.
    timed: bool,
    /// `g` or `z`, waiting for its second key.
    prefix: Option<char>,
    /// Since when it has waited, and whether what can follow it is shown yet.
    prefix_since: Option<Instant>,
    prefix_shown: bool,
    /// What the word being typed on the `:` line could be.
    menu: Menu,
    /// Whether lines are numbered down the left, and whether from the cursor: Vim's `number`
    /// and `relativenumber`.
    number: bool,
    relative: bool,
    /// Whether `relativenumber` was ever set either way. Until it is, the outline's lines
    /// are numbered from the cursor and a post's aren't.
    relative_said: bool,
    /// Whether the post being read was opened from the shelf, to come back to it there.
    from_shelf: bool,
    /// The count typed before a key: `3` in `3j`.
    count: Option<usize>,
    /// The jump to text in sight that `s` started, while it's being typed.
    jump: Option<Jump>,
    /// What `:search` found in every post, as a list over the outline.
    results: Option<Results>,
    /// The sites the subscribed blogs link to, as a list over the outline.
    elsewhere: Option<Elsewhere>,
    /// A source's links being looked through, under whatever is being read from it.
    /// A list to choose from by typing, over everything else.
    picker: Option<Picker<Pick>>,
    browsing: Option<Browsing>,
    /// Whether the list of blogs was asked for and is to open when it comes.
    wants_blogs: bool,
    /// The lists the one being looked through was reached from, to come back to.
    browsed: Vec<Browsing>,
    /// What the outline's cursor was on before each jump, to go back through, and what it
    /// went back from, to go forward through.
    been: Vec<Under>,
    ahead: Vec<Under>,
    /// The list of the page's links, when it's open over the page.
    links: Option<Links>,
    /// What was last copied, until the terminal has been handed it.
    copied: Option<String>,
    /// A search of the post with `/`, while it's being typed.
    finding: Option<Finding>,
    help: bool,
    /// A word's entry in the dictionary, in a window over the text, and the word last asked of
    /// Wiktionary, whose answer is shown if it's still wanted when it comes.
    lookup: Option<Lookup>,
    asking: Option<String>,
    /// `feeds.toml`, when the program keeps one, and the entries of it being looked up, by address.
    feeds_file: Option<FeedsFile>,
    syncing: HashMap<String, Entry>,
    /// The addresses being looked up to try and not to subscribe to for good.
    trying: HashSet<String>,
    /// What was said of each link that has been rated, by address, and what the ratings say
    /// of one that hasn't.
    rated: HashMap<String, bool>,
    taste: Taste,
    /// The entries of this sync that no feed was found for.
    not_found: Vec<String>,
    /// The posts whose pages are being fetched, and those whose pages gave no article.
    fetching: std::collections::HashSet<i64>,
    no_article: std::collections::HashSet<i64>,
    /// A character's size in pixels, which pictures are sized by.
    cell: (u32, u32),
    /// Commands for the terminal's graphics, to be written before the next drawing.
    graphics: Vec<u8>,
    /// The id the next picture is sent under.
    next_picture: u32,
    /// The texts a link was followed from, to come back to, and those come back from.
    back: Vec<Reader>,
    forward: Vec<Reader>,
    /// The id the next page reached by a link takes. They count down from -1.
    next_page: i64,
    pub quit: bool,
    now: i64,
}

/// Subscribes to a feed that was just fetched, and keeps its posts. `entry` is the line of
/// `feeds.toml` it was looked up for, if it was, whose address is remembered and whose title is
/// used. Returns the feed's id, its title, and how many posts are new.
pub fn subscribe(
    store: &mut Store,
    url: &str,
    fetched: &Fetched,
    entry: Option<&Entry>,
) -> Result<(i64, String, usize)> {
    let title = entry
        .and_then(|entry| entry.title.clone())
        .or_else(|| fetched.title.clone())
        .unwrap_or_else(|| host_of(url));
    let source = entry.map(|entry| entry.url.as_str());
    let (id, _) = store.add_feed(url, &title, fetched.site_url.as_deref(), source)?;
    if let Some(entry) = entry {
        store.set_full_text(id, entry.full_text)?;
        store.set_level(id, entry.level)?;
        // A trial the file lists and the database doesn't know begins now.
        if entry.trial {
            store.set_trial(id, Some(vr_core::now()))?;
        }
    }
    let new = store.save_fetch(id, fetched, vr_core::now())?;
    Ok((id, title, new))
}

/// What `feeds.toml` lists that isn't subscribed to. An entry is subscribed to when a feed was
/// found from its address before, or has that address itself, and such a feed takes the entry's
/// title if it gives one.
pub fn not_subscribed(
    store: &Store,
    file: &FeedsFile,
) -> std::result::Result<Vec<Entry>, Box<dyn std::error::Error>> {
    let feeds = store.feeds()?;
    let mut missing = Vec::new();
    for entry in file.read()? {
        let known = feeds
            .iter()
            .find(|feed| feed.source.as_deref() == Some(&entry.url) || feed.url == entry.url);
        // What the file says of a feed there already is may have changed.
        let Some(feed) = known else {
            missing.push(entry);
            continue;
        };
        if let Some(title) = entry.title.as_ref().filter(|title| feed.title != **title) {
            store.set_title(feed.id, title)?;
        }
        if feed.full_text != entry.full_text {
            store.set_full_text(feed.id, entry.full_text)?;
        }
        if feed.level != entry.level {
            store.set_level(feed.id, entry.level)?;
        }
    }
    Ok(missing)
}

/// Writes what a fetch came to. The inner result is the fetch's own: how many posts are new, or
/// why it failed.
pub fn save_outcome(
    store: &mut Store,
    feed_id: i64,
    outcome: std::result::Result<Outcome, String>,
) -> Result<std::result::Result<usize, String>> {
    let now = vr_core::now();
    Ok(match outcome {
        Ok(Outcome::Fetched(fetched)) => Ok(store.save_fetch(feed_id, &fetched, now)?),
        Ok(Outcome::NotModified) => {
            store.note_fetch(feed_id, None, now)?;
            Ok(0)
        }
        Err(error) => {
            store.note_fetch(feed_id, Some(&error), now)?;
            Err(error)
        }
    })
}

/// Subscribes to every feed in an OPML file, without fetching, and lists them in `feeds.toml`.
/// Returns how many are new.
pub fn import(
    store: &Store,
    feeds_file: Option<&FeedsFile>,
    file: &Path,
) -> std::result::Result<usize, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut added = 0;
    for outline in opml::parse(&text)? {
        let title = outline.title.unwrap_or_else(|| host_of(&outline.feed_url));
        let (_, new) =
            store.add_feed(&outline.feed_url, &title, outline.site_url.as_deref(), None)?;
        if let Some(feeds_file) = feeds_file {
            feeds_file.add(&outline.feed_url, None)?;
        }
        added += usize::from(new);
    }
    Ok(added)
}

/// A blog by its site, for a list: the host, with the path where the host is a feed
/// service's and says nothing.
fn site_of(feed: &str) -> String {
    let host = host_of(feed);
    match host.contains("feedburner.") || host == "medium.com" || host.ends_with("substack.com") {
        true => {
            let rest = feed.split_once("://").map_or(feed, |(_, rest)| rest);
            rest.trim_start_matches("www.")
                .trim_end_matches('/')
                .to_string()
        }
        false => host,
    }
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/')
        .next()
        .unwrap_or(rest)
        .trim_start_matches("www.")
        .to_string()
}

/// How long ago, in the shortest way to say it.
fn age(now: i64, then: i64) -> String {
    let seconds = (now - then).max(0);
    match seconds {
        0..3_600 => format!("{}m", (seconds / 60).max(1)),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        86_400..2_592_000 => format!("{}d", seconds / 86_400),
        2_592_000..31_536_000 => format!("{}mo", seconds / 2_592_000),
        _ => format!("{}y", seconds / 31_536_000),
    }
}

/// A day as `3 Dec 2026`, in UTC.
fn date(at: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // Days to a civil date, after Howard Hinnant's `civil_from_days`.
    let days = at.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{day} {} {year}", MONTHS[(month - 1) as usize])
}

fn open_in_browser(url: &str) -> bool {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

impl App {
    pub fn new(store: Store, jobs: Jobs) -> Result<Self> {
        let mut app = Self {
            store,
            jobs,
            feeds: Vec::new(),
            folds: HashMap::new(),
            rows: Vec::new(),
            cursor: 0,
            top: 0,
            height: 0,
            mode: Mode::Normal,
            filter: String::new(),
            reader: None,
            status: String::new(),
            pending: 0,
            asked: 0,
            new_posts: 0,
            refreshed: vr_core::now(),
            timed: false,
            prefix: None,
            prefix_since: None,
            prefix_shown: false,
            menu: Menu::default(),
            number: false,
            relative: false,
            relative_said: false,
            from_shelf: false,
            count: None,
            jump: None,
            finding: None,
            results: None,
            elsewhere: None,
            picker: None,
            browsing: None,
            wants_blogs: false,
            browsed: Vec::new(),
            been: Vec::new(),
            ahead: Vec::new(),
            links: None,
            copied: None,
            help: false,
            lookup: None,
            asking: None,
            feeds_file: None,
            syncing: HashMap::new(),
            trying: HashSet::new(),
            rated: HashMap::new(),
            taste: Taste::default(),
            not_found: Vec::new(),
            fetching: Default::default(),
            no_article: Default::default(),
            cell: graphics::DEFAULT_CELL,
            graphics: Vec::new(),
            next_picture: 1,
            back: Vec::new(),
            forward: Vec::new(),
            next_page: -1,
            quit: false,
            now: vr_core::now(),
        };
        let on = |name| {
            app.store
                .setting(name)
                .map(|value| value.as_deref() == Some("on"))
        };
        (app.number, app.relative) = (on("number")?, on("relativenumber")?);
        app.relative_said = app.store.setting("relativenumber")?.is_some();
        app.learn()?;
        app.reload()?;
        app.restore()?;
        Ok(app)
    }

    /// Keeps the subscriptions in a `feeds.toml` as well.
    pub fn with_feeds_file(mut self, file: FeedsFile) -> Self {
        self.feeds_file = Some(file);
        self
    }

    /// Looks up, in the background, every feed `feeds.toml` lists that isn't subscribed to.
    pub fn sync(&mut self) -> Result<()> {
        self.end_trials()?;
        let Some(file) = &self.feeds_file else {
            return Ok(());
        };
        match not_subscribed(&self.store, file) {
            Ok(missing) => {
                self.status = match missing.len() {
                    0 => "feeds.toml: nothing new to subscribe to".to_string(),
                    count => format!("feeds.toml: subscribing to {count}"),
                };
                for entry in missing {
                    if !self.syncing.contains_key(&entry.url) {
                        self.jobs.find(entry.url.clone());
                        self.syncing.insert(entry.url.clone(), entry);
                    }
                }
                // A title the file gives may have changed.
                self.reload()?;
            }
            Err(error) => self.status = error.to_string(),
        }
        Ok(())
    }

    /// Ends the trials that have run their time. A blog whose posts were opened along the way
    /// stays, as any subscription. One whose posts weren't goes, without a word: it can be
    /// found again where it was found.
    fn end_trials(&mut self) -> Result<()> {
        let mut ended = false;
        for feed in self.store.feeds()? {
            let Some(began) = feed.trial.filter(|began| self.now - began >= TRIAL) else {
                continue;
            };
            ended = true;
            let listed = [Some(feed.url.as_str()), feed.source.as_deref()];
            let listed: Vec<&str> = listed.into_iter().flatten().collect();
            // The day it began doesn't count: that's the look that led to the trial.
            let file = self.feeds_file.as_ref();
            let written = if self.store.read_since(feed.id, began + DAY)? {
                self.store.set_trial(feed.id, None)?;
                file.map(|file| file.set_trial(&listed, false).map(|_| ()))
            } else {
                self.store.remove_feed(feed.id)?;
                file.map(|file| file.remove(&listed).map(|_| ()))
            };
            if let Some(Err(error)) = written {
                self.status = error.to_string();
            }
        }
        if ended {
            self.reload()?;
        }
        Ok(())
    }

    /// Looks for a feed at an address, to subscribe to it on trial.
    fn try_out(&mut self, address: String) {
        self.status = format!("looking for a feed at {address}");
        self.trying.insert(address.clone());
        self.jobs.find(address);
    }

    /// What `:add` and `:try` mean with no address: the link under the cursor or the page a
    /// link led to, or in a source's list, the blog its link is on.
    fn address_here(&self) -> Option<String> {
        let here = self
            .reader
            .as_ref()
            .and_then(|reader| match reader.target() {
                Some(Target::Link(link)) => reader.link(*link).map(str::to_string),
                _ if !reader.is_post() => reader.post.head.url.clone(),
                _ => None,
            });
        let listed = self.browsing.as_ref().filter(|_| self.reader.is_none());
        let listed = listed
            .and_then(|list| list.items.get(list.cursor))
            .and_then(|item| item.url.clone());
        here.or(listed)
    }

    /// Sets the time ages are counted from, for the tests.
    pub fn set_now(&mut self, now: i64) {
        self.now = now;
    }

    // --- The outline ---

    fn under(&self) -> Option<Under> {
        Some(match *self.rows.get(self.cursor)? {
            Row::Feed(feed) => Under::Feed(self.feeds[feed].feed.id),
            Row::Post(feed, post) if self.feeds[feed].feed.id == SHELF => {
                Under::Shelved(self.feeds[feed].posts[post].id)
            }
            Row::Post(feed, post) => Under::Post(self.feeds[feed].posts[post].id),
        })
    }

    fn fold(&self, feed: usize) -> Fold {
        let feed = &self.feeds[feed].feed;
        // A quiet blog is one line until it's opened.
        let usual = match feed.level {
            Level::Quiet => Fold::Closed,
            _ => Fold::Recent,
        };
        self.folds.get(&feed.id).copied().unwrap_or(usual)
    }

    /// Moves the blog under the cursor a level up, towards pinned, or down, towards quiet,
    /// at once and with nothing to confirm, and writes it into `feeds.toml`.
    fn move_level(&mut self, up: bool) -> Result<()> {
        let Some(feed) = self.feed_under() else {
            return Ok(());
        };
        let feed = self.feeds[feed].feed.clone();
        if feed.id == SHELF {
            self.status = "the shelf stays where it is".to_string();
            return Ok(());
        }
        let level = feed.level.moved(up);
        if level == feed.level {
            self.status = format!("{} is {} already", feed.title, level.name());
            return Ok(());
        }
        self.store.set_level(feed.id, level)?;
        // Its fold goes back to what the level starts with.
        self.folds.remove(&feed.id);
        self.status = format!("{}: {}", feed.title, level.name());
        let listed = [Some(feed.url.as_str()), feed.source.as_deref()];
        let listed: Vec<&str> = listed.into_iter().flatten().collect();
        match self
            .feeds_file
            .as_ref()
            .map(|file| file.set_level(&listed, level))
        {
            Some(Err(error)) => self.status = error.to_string(),
            Some(Ok(false)) => {
                self.status
                    .push_str(", here only: feeds.toml doesn't list it");
            }
            _ => {}
        }
        // The cursor goes with the blog to where it now is.
        self.reload()?;
        self.rebuild(Some(Under::Feed(feed.id)));
        Ok(())
    }

    /// Puts the shelf at the top of the outline as it now is, like a blog of the posts put
    /// aside, or takes it away when nothing is. The outline's lines are to be made again
    /// after.
    fn put_shelf(&mut self) -> Result<()> {
        self.feeds.retain(|view| view.feed.id != SHELF);
        let posts = self.store.shelf()?;
        if !posts.is_empty() {
            let feed = Feed {
                id: SHELF,
                url: String::new(),
                site_url: None,
                title: "Shelf".to_string(),
                source: None,
                etag: None,
                last_modified: None,
                last_error: None,
                full_text: None,
                level: Level::Normal,
                trial: None,
            };
            self.feeds.insert(0, FeedView { feed, posts });
        }
        Ok(())
    }

    /// Puts a post on the shelf to read later, or takes it off. Put there, it counts as read
    /// under its blog, so a pinned blog doesn't keep it in sight as one still to be read.
    fn toggle_shelved(&mut self, id: i64) -> Result<()> {
        let on = self.store.shelf()?.iter().any(|head| head.id == id);
        self.store.set_shelved(id, Some(!on), self.now)?;
        if !on {
            self.store.set_read(id, true)?;
        }
        self.status = match on {
            true => "off the shelf".to_string(),
            false => "on the shelf".to_string(),
        };
        Ok(())
    }

    /// Reads the subscriptions and their posts again, and keeps the cursor on what it was on.
    fn reload(&mut self) -> Result<()> {
        let under = self.under();
        let mut by_feed: HashMap<i64, Vec<PostHead>> = HashMap::new();
        for head in self.store.post_heads()? {
            by_feed.entry(head.feed_id).or_default().push(head);
        }
        self.feeds = self
            .store
            .feeds()?
            .into_iter()
            .map(|feed| FeedView {
                posts: by_feed.remove(&feed.id).unwrap_or_default(),
                feed,
            })
            .collect();
        // Pinned, then the usual, then quiet. The pinned keep a fixed order, by name. Among
        // the others the one that published last comes first, and those with nothing yet last.
        self.feeds.sort_by(|a, b| {
            let latest = |view: &FeedView| match view.feed.level {
                Level::Pinned => None,
                _ => view.posts.first().map(|post| post.published),
            };
            a.feed
                .level
                .cmp(&b.feed.level)
                .then_with(|| latest(b).cmp(&latest(a)))
                .then_with(|| {
                    a.feed
                        .title
                        .to_lowercase()
                        .cmp(&b.feed.title.to_lowercase())
                })
        });
        self.put_shelf()?;
        self.rebuild(under);
        Ok(())
    }

    /// Makes the outline's lines from the folds and the search, and puts the cursor on `under`,
    /// or on the subscription of a post that's no longer shown.
    fn rebuild(&mut self, under: Option<Under>) {
        // A search is words, each of which must be somewhere in a subscription's title, or in
        // it and a post's title together, whatever the case.
        let words: Vec<String> = self
            .filter
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let hit = |text: &str| {
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        let searching = !words.is_empty();

        self.rows.clear();
        for (index, view) in self.feeds.iter().enumerate() {
            let fold = self.fold(index);
            let shown: Vec<usize> = if searching && !hit(&view.feed.title) {
                let hits: Vec<usize> = (0..view.posts.len())
                    .filter(|&post| hit(&format!("{} {}", view.feed.title, view.posts[post].title)))
                    .collect();
                if hits.is_empty() {
                    continue;
                }
                hits
            } else {
                // A pinned blog shows every post down to the last not yet read, among its
                // newest, and never fewer than another blog shows.
                let newest = &view.posts[..view.posts.len().min(PINNED_MOST)];
                let waiting = newest
                    .iter()
                    .rposition(|post| !post.read)
                    .map_or(0, |at| at + 1);
                let count = match (fold, view.feed.level) {
                    (Fold::Closed, _) => 0,
                    (Fold::Recent, Level::Pinned) => waiting.max(RECENT.min(view.posts.len())),
                    (Fold::Recent, _) => RECENT.min(view.posts.len()),
                    (Fold::All, _) => view.posts.len(),
                };
                (0..count).collect()
            };
            self.rows.push(Row::Feed(index));
            self.rows
                .extend(shown.into_iter().map(|post| Row::Post(index, post)));
        }

        let find = |rows: &[Row], feeds: &[FeedView], wanted: Under| {
            rows.iter().position(|&row| match (row, wanted) {
                (Row::Feed(feed), Under::Feed(id)) => feeds[feed].feed.id == id,
                (Row::Post(feed, post), Under::Post(id)) => {
                    feeds[feed].feed.id != SHELF && feeds[feed].posts[post].id == id
                }
                (Row::Post(feed, post), Under::Shelved(id)) => {
                    feeds[feed].feed.id == SHELF && feeds[feed].posts[post].id == id
                }
                _ => false,
            })
        };
        let found = under.and_then(|under| {
            find(&self.rows, &self.feeds, under).or_else(|| {
                let Under::Post(id) = under else { return None };
                let feed = self
                    .feeds
                    .iter()
                    .find(|view| view.feed.id != SHELF && view.posts.iter().any(|p| p.id == id))?;
                find(&self.rows, &self.feeds, Under::Feed(feed.feed.id))
            })
        });
        self.cursor = found
            .unwrap_or(self.cursor)
            .min(self.rows.len().saturating_sub(1));
    }

    fn move_to(&mut self, row: usize) {
        self.cursor = row.min(self.rows.len().saturating_sub(1));
    }

    fn move_by(&mut self, by: isize) {
        self.move_to(self.cursor.saturating_add_signed(by));
    }

    /// A move far enough to want a way back: where the cursor was is kept for C-o.
    fn jump_to(&mut self, row: usize) {
        let from = self.under();
        self.move_to(row);
        if let Some(from) = from.filter(|&from| Some(from) != self.under()) {
            self.been.push(from);
            self.been.drain(..self.been.len().saturating_sub(JUMPS));
            self.ahead.clear();
        }
    }

    /// Back to where the cursor was before the last jump, or forward again. A place that's
    /// gone, as a post taken off the shelf is, is passed over.
    fn jump_back(&mut self, back: bool) {
        loop {
            let places = match back {
                true => &mut self.been,
                false => &mut self.ahead,
            };
            let Some(place) = places.pop() else {
                self.status = match back {
                    true => "nowhere further back".to_string(),
                    false => "nowhere further forward".to_string(),
                };
                return;
            };
            let from = self.under();
            self.rebuild(Some(place));
            if self.under() == Some(place) {
                let other = match back {
                    true => &mut self.ahead,
                    false => &mut self.been,
                };
                other.extend(from);
                return;
            }
            // Not there any more: the cursor goes back to where it was, and the next is tried.
            self.rebuild(from);
        }
    }

    /// To the next subscription's line, or the previous one's.
    fn move_feed(&mut self, forward: bool) {
        let is_feed = |row: &Row| matches!(row, Row::Feed(_));
        let target = if forward {
            self.rows
                .iter()
                .skip(self.cursor + 1)
                .position(is_feed)
                .map(|at| self.cursor + 1 + at)
        } else {
            self.rows[..self.cursor].iter().rposition(is_feed)
        };
        if let Some(target) = target {
            self.cursor = target;
        }
    }

    fn feed_under(&self) -> Option<usize> {
        self.rows.get(self.cursor).map(|&row| match row {
            Row::Feed(feed) | Row::Post(feed, _) => feed,
        })
    }

    fn set_fold(&mut self, fold: Fold) {
        if let Some(feed) = self.feed_under() {
            let id = self.feeds[feed].feed.id;
            self.folds.insert(id, fold);
            // Closing a fold from one of its posts leaves the cursor on the subscription.
            self.rebuild(self.under().or(Some(Under::Feed(id))));
        }
    }

    fn set_every_fold(&mut self, fold: Fold) {
        let under = self.under();
        self.folds = self.feeds.iter().map(|view| (view.feed.id, fold)).collect();
        self.rebuild(under);
    }

    // --- Fetching ---

    /// Fetches every subscription, in the background.
    pub fn refresh(&mut self) {
        self.refreshed = vr_core::now();
        let subscribed = self.feeds.iter().filter(|view| view.feed.id != SHELF);
        let feeds: Vec<Feed> = subscribed.map(|view| view.feed.clone()).collect();
        if feeds.is_empty() || self.pending > 0 {
            return;
        }
        self.pending = feeds.len();
        self.asked = feeds.len();
        self.new_posts = 0;
        self.timed = false;
        self.jobs.refresh(feeds);
    }

    /// Whether it's time to fetch every subscription unasked.
    fn refresh_due(&self, now: i64) -> bool {
        self.pending == 0 && now - self.refreshed >= REFRESH_EVERY
    }

    /// Takes in the fetches that have finished. True when something changed on screen.
    pub fn tick(&mut self) -> Result<bool> {
        let mut changed = false;
        while let Ok(done) = self.jobs.done.try_recv() {
            changed = true;
            match done {
                Done::Fetched { feed_id, outcome } => {
                    if let Ok(new) = save_outcome(&mut self.store, feed_id, outcome)? {
                        self.new_posts += new;
                        self.fetch_ahead(feed_id)?;
                    }
                    self.pending = self.pending.saturating_sub(1);
                    if self.pending == 0 {
                        self.status = match self.new_posts {
                            // Nobody asked, so there's nobody to tell, and what the line
                            // says already is left on it.
                            0 if self.timed => std::mem::take(&mut self.status),
                            0 => "nothing new".to_string(),
                            1 => "1 new post".to_string(),
                            new => format!("{new} new posts"),
                        };
                    }
                }
                Done::Picture {
                    post_id,
                    src,
                    result,
                } => {
                    // A picture that can't be read stays as its line of words.
                    let id = self.next_picture;
                    if let (Some(reader), Ok(picture)) = (self.reader_mut(post_id), result) {
                        let shown = Shown {
                            id,
                            picture,
                            cells: None,
                        };
                        reader.pictures.insert(src, shown);
                        reader.stale = true;
                        // An id is three bytes, as the colour that carries it is.
                        self.next_picture = id % 0xFF_FFFF + 1;
                    }
                }
                Done::Article { post_id, result } => {
                    self.fetching.remove(&post_id);
                    let reading = self.reader.as_ref().map(|r| r.post.head.id) == Some(post_id);
                    match result {
                        Ok(article) => {
                            if post_id > 0 {
                                self.store.set_full(post_id, &article.html)?;
                            }
                            if let Some(reader) = self.reader_mut(post_id) {
                                if !reader.is_post() && !article.title.is_empty() {
                                    reader.post.head.title = article.title;
                                }
                                reader.post.full_html = Some(article.html);
                                reader.show(true);
                            }
                            if reading {
                                self.status = "the full text, from its page".to_string();
                                self.fetch_pictures();
                            }
                        }
                        Err(error) => {
                            self.no_article.insert(post_id);
                            if post_id > 0 {
                                self.store.set_full_tried(post_id, self.now)?;
                            }
                            if let Some(page) = self.reader_mut(post_id).filter(|r| !r.is_post()) {
                                page.note = format!("{error}. C-o goes back.");
                                page.stale = true;
                            }
                            if reading {
                                self.status = error;
                            }
                        }
                    }
                }
                Done::Defined { word, result } => {
                    if self.asking.as_ref() == Some(&word) {
                        self.asking = None;
                        match result {
                            Ok(parts) => {
                                self.status.clear();
                                self.lookup = Some(Lookup::new(word, parts));
                            }
                            Err(error) => self.status = error,
                        }
                    }
                }
                Done::Browsed {
                    title,
                    input,
                    result,
                } => match result {
                    Ok((_, mut fetched)) => {
                        self.results = None;
                        self.status.clear();
                        // A source's links are a mix, and the muted ones are left out. A blog
                        // asked for by its address is shown whole.
                        if title.is_some() {
                            let muted = self.feeds_file.as_ref().map(FeedsFile::muted);
                            let muted = muted.and_then(|muted| muted.ok()).unwrap_or_default();
                            let all = fetched.posts.len();
                            fetched.posts.retain(|post| !is_muted(&post.title, &muted));
                            match all - fetched.posts.len() {
                                0 => {}
                                gone => self.status = format!("{gone} muted"),
                            }
                        }
                        // The queue is for what's new to the reader: not what was opened
                        // from a source before, nor what a subscription brings anyway.
                        if input == QUEUE {
                            let opened = self.store.opened()?;
                            let mine: HashSet<String> = self
                                .feeds
                                .iter()
                                .flat_map(|feed| {
                                    let site = feed.feed.site_url.as_deref();
                                    [Some(feed.feed.url.as_str()), site]
                                })
                                .flatten()
                                .map(host_of)
                                .collect();
                            fetched.posts.retain(|post| {
                                post.url.as_deref().is_none_or(|url| {
                                    !opened.contains(url)
                                        && !mine.contains(&host_of(url))
                                        && self.rated.get(url) != Some(&false)
                                })
                            });
                            // With ratings enough, what they speak for comes first and what
                            // they speak against last. The rest keeps its order.
                            if self.taste.has_a_say() {
                                let score = |post: &NewPost| {
                                    let site = post.url.as_deref().map(host_of);
                                    let site = site.unwrap_or_default();
                                    self.taste.score(&site, &post.title)
                                };
                                fetched.posts.sort_by(|a, b| score(b).total_cmp(&score(a)));
                            }
                        }
                        let title = title.or(fetched.title).unwrap_or_else(|| host_of(&input));
                        // What was being read is put by, with the way back from it, for q in
                        // the list to come back to.
                        let mut held = self.reader.take().map(|reader| Held {
                            reader,
                            back: std::mem::take(&mut self.back),
                            forward: std::mem::take(&mut self.forward),
                        });
                        // A list reached from another has that one to come back to. The same
                        // one fetched again takes its own place, and keeps what it had put by.
                        match self.browsing.take() {
                            Some(same) if same.input == input => held = held.or(same.held),
                            Some(from) => self.browsed.push(from),
                            None => {}
                        }
                        self.browsing = Some(Browsing {
                            title,
                            input,
                            items: fetched.posts,
                            seen: HashSet::new(),
                            cursor: 0,
                            top: 0,
                            height: 1,
                            held,
                        });
                    }
                    Err(error) => self.status = format!("{input}: {error}"),
                },
                Done::Roll { feed_id, listed } => {
                    let found = !listed.is_empty();
                    self.store.set_roll(feed_id, &listed, self.now)?;
                    // The list is made again with what the blogroll adds, and the cursor
                    // kept on the site it was on.
                    if found && self.elsewhere.is_some() {
                        let feeds: Vec<Feed> = self.feeds.iter().map(|f| f.feed.clone()).collect();
                        let feeds: Vec<Feed> =
                            feeds.into_iter().filter(|feed| feed.id != SHELF).collect();
                        let checked = self.store.checked(self.now)?;
                        let sites = self.elsewhere_sites(&feeds, &checked)?;
                        if let Some(list) = &mut self.elsewhere {
                            let on = list.sites.get(list.cursor).map(|site| site.host.clone());
                            let at = sites
                                .iter()
                                .position(|site| Some(&site.host) == on.as_ref());
                            list.sites = sites;
                            list.move_to(at.unwrap_or(0));
                        }
                    }
                }
                Done::Checked { site, feed } => {
                    self.store.set_checked(&site, feed.as_deref(), self.now)?;
                    if let Some(list) = &mut self.elsewhere {
                        list.checked(&site, feed);
                    }
                }
                Done::Blogs(result) => match result {
                    Ok(text) => {
                        self.store.set_setting("blogs", &text)?;
                        self.store.set_setting("blogs_at", &self.now.to_string())?;
                        // Asked for by hand, it opens. Fetched again because it was old, it's
                        // only kept.
                        if std::mem::take(&mut self.wants_blogs) {
                            self.status.clear();
                            self.pick_blog(&text);
                        }
                    }
                    Err(error) if std::mem::take(&mut self.wants_blogs) => {
                        self.status = format!("the list of blogs: {error}");
                    }
                    Err(_) => {}
                },
                Done::Found { input, result } => {
                    let entry = self.syncing.remove(&input);
                    let trial = self.trying.remove(&input);
                    match result {
                        Ok((url, fetched)) => {
                            let (id, title, _) =
                                subscribe(&mut self.store, &url, &fetched, entry.as_ref())?;
                            self.status = format!("subscribed to {title}");
                            // Only a blog that's new is put on trial: one subscribed to
                            // already stays as it is.
                            let new = self.feeds.iter().all(|view| view.feed.id != id);
                            if trial && new {
                                self.store.set_trial(id, Some(self.now))?;
                                self.status = format!("trying {title} for three weeks");
                            }
                            // One of several from the file leaves the cursor where it is. One
                            // asked for here goes into the file, and the cursor goes to it.
                            if entry.is_none() {
                                let written = self.feeds_file.as_ref().map(|file| {
                                    let added = file.add(&url, None)?;
                                    match trial && new && added {
                                        true => file.set_trial(&[url.as_str()], true),
                                        false => Ok(added),
                                    }
                                });
                                if let Some(Err(error)) = written {
                                    self.status = error.to_string();
                                }
                                self.filter.clear();
                                self.folds.insert(id, Fold::Recent);
                                self.reload()?;
                                self.rebuild(Some(Under::Feed(id)));
                            }
                        }
                        Err(_) if entry.is_some() => self.not_found.push(input),
                        Err(error) => self.status = format!("{input}: {error}"),
                    }
                    // A later success mustn't hide the entries that failed.
                    if entry.is_some() && self.syncing.is_empty() && !self.not_found.is_empty() {
                        let failed = std::mem::take(&mut self.not_found);
                        self.status =
                            format!("feeds.toml: no feed found for {}", failed.join(", "));
                    }
                }
            }
        }
        if changed {
            self.now = vr_core::now();
            self.reload()?;
        }
        // A first key that has waited long enough is shown what can follow it.
        match (self.prefix, self.prefix_since) {
            (None, _) => (self.prefix_since, self.prefix_shown) = (None, false),
            (Some(_), None) => self.prefix_since = Some(Instant::now()),
            (Some(_), Some(since)) if !self.prefix_shown && since.elapsed() >= hints::DELAY => {
                self.prefix_shown = true;
                changed = true;
            }
            (Some(_), Some(_)) => {}
        }
        if self.refresh_due(vr_core::now()) {
            self.refresh();
            self.timed = true;
            changed = true;
        }
        Ok(changed)
    }

    // --- The reader ---

    fn open_post(&mut self, id: i64) -> Result<()> {
        self.close_reader()?;
        let Some(post) = self.store.post(id)? else {
            return Ok(());
        };
        self.store.set_read(id, true)?;
        let mut feed_title = String::new();
        for view in &mut self.feeds {
            if let Some(head) = view.posts.iter_mut().find(|head| head.id == id) {
                head.read = true;
                feed_title = view.feed.title.clone();
            }
        }
        // A feed of summaries, or a post that breaks off: the article is on the post's page.
        let choice = self
            .feeds
            .iter()
            .find(|view| view.feed.id == post.head.feed_id)
            .and_then(|view| view.feed.full_text);
        let summary = post.full_html.is_none()
            && !self.no_article.contains(&id)
            && choice != Some(false)
            && (self.store.reads_pages(post.head.feed_id)? || doc::breaks_off(&post.html));
        let mut about = vec![feed_title.clone()];
        about.extend(post.author.clone().filter(|author| *author != feed_title));
        about.push(date(post.head.published));
        self.reader = Some(Reader::new(post, feed_title, about.join(" · ")));
        self.fetch_pictures();
        if summary {
            self.fetch_full();
        }
        Ok(())
    }

    /// Fetches the pictures of the text being shown that haven't arrived, in the background.
    fn fetch_pictures(&mut self) {
        let Some(reader) = &self.reader else { return };
        let mut sources = reader.picture_sources();
        sources.retain(|src| !reader.pictures.contains_key(src));
        if !sources.is_empty() {
            // No larger than the column is wide, nor much taller than a window.
            let most = (u32::from(TEXT_WIDTH) * self.cell.0, 60 * self.cell.1);
            self.jobs.pictures(reader.post.head.id, sources, most);
        }
    }

    /// A character's size in pixels, as the terminal gives it.
    pub fn set_cell(&mut self, cell: (u32, u32)) {
        if cell.0 > 0 && cell.1 > 0 && cell != self.cell {
            self.cell = cell;
            if let Some(reader) = &mut self.reader {
                reader.stale = true;
            }
        }
    }

    /// Lays out what's about to be drawn in a window of this size, so the pictures it needs can
    /// be sent ahead of the placeholders that show them.
    pub fn prepare(&mut self, area: Rect) {
        let [body, _] = Self::split(area);
        self.lay_out_reader(body);
    }

    /// The commands for the terminal's graphics since the last call, to write before drawing.
    /// What's been copied since this was last asked, for the terminal's clipboard.
    pub fn take_copied(&mut self) -> Option<String> {
        self.copied.take()
    }

    fn copy(&mut self, address: Option<String>) {
        self.status = match &address {
            Some(address) => format!("copied {address}"),
            None => "no address to copy".to_string(),
        };
        self.copied = address.or(self.copied.take());
    }

    pub fn take_graphics(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.graphics)
    }

    fn split(area: Rect) -> [Rect; 2] {
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area)
    }

    /// Lays the post being read out for the body of the window, and returns its column.
    fn lay_out_reader(&mut self, body: Rect) -> Option<Rect> {
        let gutter = self.gutter(self.reader.as_ref()?.line_count(), self.relative);
        let reader = self.reader.as_mut()?;
        let width = body.width.saturating_sub(4 + gutter).min(TEXT_WIDTH);
        reader.height = body.height as usize;
        // In the middle, or as far left as leaves room for the line numbers.
        let x = ((body.width - width) / 2).max(gutter + u16::from(gutter > 0));
        // A table too wide for the text's column has the window to its right edge.
        let wide = body.width.saturating_sub(x + 1).max(width);
        reader.lay_out(width as usize, wide as usize, self.cell, &mut self.graphics);
        reader.scroll(0);
        Some(Rect {
            x: body.x + x,
            width: wide,
            ..body
        })
    }

    /// Fetches the articles of a feed's newest posts ahead of their being opened, when the
    /// feed carries summaries or the posts break off, so opening one shows it at once.
    fn fetch_ahead(&mut self, feed_id: i64) -> Result<()> {
        let mut wanted = self.store.articles_wanted(feed_id, RECENT)?;
        wanted.retain(|(id, _)| self.fetching.insert(*id));
        if !wanted.is_empty() {
            self.jobs.articles(wanted);
        }
        Ok(())
    }

    /// Reads pages again for what was taken from them before: the post being read, the
    /// post under the cursor, or every post of the subscription under it. What a page gives
    /// changes as the program learns to read more of it.
    fn refetch(&mut self) -> Result<()> {
        if self.reader.is_some() {
            self.fetch_full();
            return Ok(());
        }
        match self.rows.get(self.cursor) {
            Some(&Row::Post(feed, post)) => {
                let head = &self.feeds[feed].posts[post];
                match head.url.clone() {
                    Some(url) => {
                        if self.fetching.insert(head.id) {
                            self.jobs.article(head.id, url);
                        }
                        self.status = "fetching the full text".to_string();
                    }
                    None => self.status = "the post has no page to fetch".to_string(),
                }
            }
            Some(&Row::Feed(feed)) if self.feeds[feed].feed.id != SHELF => {
                let (id, title) = (
                    self.feeds[feed].feed.id,
                    self.feeds[feed].feed.title.clone(),
                );
                // The newest are fetched now, and the rest as each is opened.
                let forgotten = self.store.forget_full(id)?;
                self.no_article.clear();
                self.fetch_ahead(id)?;
                self.reload()?;
                self.status = match forgotten {
                    0 => format!("no post of {title} was read from its page"),
                    1 => format!("1 post of {title} will be read from its page again"),
                    posts => {
                        format!("{posts} posts of {title} will be read from their pages again")
                    }
                };
            }
            _ => self.status = "refetch a post or a subscription".to_string(),
        }
        Ok(())
    }

    /// Fetches the article from the page of the post being read, in the background.
    fn fetch_full(&mut self) {
        let Some(reader) = &self.reader else { return };
        let id = reader.post.head.id;
        match &reader.post.head.url {
            Some(url) => {
                if self.fetching.insert(id) {
                    self.jobs.article(id, url.clone());
                }
                self.status = "fetching the full text".to_string();
            }
            None => self.status = "the post has no page to fetch".to_string(),
        }
    }

    /// Leaves the post, remembering how far down it was read, and puts the outline's cursor on it.
    fn close_reader(&mut self) -> Result<()> {
        let stacked: Vec<Reader> = self.back.drain(..).chain(self.forward.drain(..)).collect();
        let mut under = None;
        for reader in stacked.into_iter().chain(self.reader.take()) {
            if reader.is_post() {
                let id = reader.post.head.id;
                if reader.width > 0 {
                    self.store.set_position(id, reader.position())?;
                    if reader.at_end() {
                        // Read through: off the shelf, by itself.
                        self.store.set_shelved(id, None, self.now)?;
                    }
                }
                // The post it all started from is the first here, where it was opened from.
                let from = match std::mem::take(&mut self.from_shelf) {
                    true => Under::Shelved(id),
                    false => Under::Post(id),
                };
                under = under.or(Some(from));
            }
            Self::forget_pictures(&mut self.graphics, &reader);
        }
        if under.is_some() {
            // What was read part-way is on the shelf now, and what was finished is off it.
            self.put_shelf()?;
            self.rebuild(under);
        }
        Ok(())
    }

    /// Has the terminal forget a text's pictures.
    fn forget_pictures(out: &mut Vec<u8>, reader: &Reader) {
        for shown in reader
            .pictures
            .values()
            .filter(|shown| shown.cells.is_some())
        {
            let _ = graphics::forget(out, shown.id);
        }
    }

    /// The text being read, or one a link was followed from or come back from, by its id.
    fn reader_mut(&mut self, id: i64) -> Option<&mut Reader> {
        self.reader
            .iter_mut()
            .chain(&mut self.back)
            .chain(&mut self.forward)
            .find(|reader| reader.post.head.id == id)
    }

    /// Follows a link: the page's article is fetched and read here, and what was being read is
    /// kept to come back to.
    fn open_page(&mut self, url: String) {
        let id = self.next_page;
        self.next_page -= 1;
        let page = Reader::linked(id, url.clone(), host_of(&url));
        if let Some(from) = self.reader.replace(page) {
            self.back.push(from);
        }
        // Forward is from the text that was left, and this is a new way on from it.
        for reader in self.forward.drain(..) {
            Self::forget_pictures(&mut self.graphics, &reader);
        }
        self.status = format!("fetching {url}");
        self.fetching.insert(id);
        self.jobs.article(id, url);
    }

    /// Back to the text a link was followed from, or out to the outline from the first.
    fn go_back(&mut self) -> Result<()> {
        let Some(mut before) = self.back.pop() else {
            return self.close_reader();
        };
        // Its pictures are still with the terminal, and the window may have changed.
        before.stale = true;
        if let Some(from) = self.reader.replace(before) {
            self.forward.push(from);
        }
        Ok(())
    }

    /// Forward again to the text come back from.
    fn go_forward(&mut self) {
        match self.forward.pop() {
            Some(mut after) => {
                after.stale = true;
                if let Some(from) = self.reader.replace(after) {
                    self.back.push(from);
                }
            }
            None => self.status = "nothing to go forward to".to_string(),
        }
    }

    /// Opens what the cursor is on in the browser: a link's page, or a picture.
    fn browse_target(&mut self) {
        let url = self
            .reader
            .as_ref()
            .and_then(|reader| match reader.target()? {
                Target::Link(link) => reader.link(*link).map(str::to_string),
                Target::Picture(src) => Some(src.clone()),
                Target::Note(_) | Target::Details(_) => None,
            });
        match url {
            Some(url) => self.browse(Some(url)),
            None => self.status = "no link or picture under the cursor".to_string(),
        }
    }

    /// The post after this one in its subscription's list, or the one before.
    fn open_neighbour(&mut self, forward: bool) -> Result<()> {
        let Some(reader) = self.back.first().or(self.reader.as_ref()) else {
            return Ok(());
        };
        let id = reader.post.head.id;
        let blogs = self.feeds.iter().filter(|view| view.feed.id != SHELF);
        let neighbour = blogs.into_iter().find_map(|view| {
            let at = view.posts.iter().position(|head| head.id == id)?;
            let next = if forward {
                at.checked_add(1)?
            } else {
                at.checked_sub(1)?
            };
            view.posts.get(next).map(|head| head.id)
        });
        match neighbour {
            Some(next) => self.open_post(next),
            None => {
                self.status = if forward {
                    "the oldest post"
                } else {
                    "the newest post"
                }
                .to_string();
                Ok(())
            }
        }
    }

    /// Saves what quitting would lose.
    pub fn leave(&mut self) -> Result<()> {
        // A post put by under a list is the one being read, and its place is kept as if the
        // list had been left first.
        let lists = self
            .browsing
            .take()
            .into_iter()
            .chain(self.browsed.drain(..).rev());
        let held = lists.filter_map(|list| list.held).next();
        if let (None, Some(held)) = (&self.reader, held) {
            self.reader = Some(held.reader);
            self.back = held.back;
            self.forward = held.forward;
        }
        // The post being read, or the one a link was followed from, to open again at start.
        let reading = self
            .back
            .first()
            .or(self.reader.as_ref())
            .filter(|reader| reader.is_post())
            .map_or(String::new(), |reader| reader.post.head.id.to_string());
        self.close_reader()?;
        self.store.set_setting("reading", &reading)?;
        // Every fold that's been set, and what the cursor is on. One set to how blogs usually
        // start is kept too, as a quiet blog that's been opened isn't as it starts.
        let folds: Vec<String> = self
            .folds
            .iter()
            .map(|(id, fold)| match fold {
                Fold::Closed => format!("{id}:closed"),
                Fold::All => format!("{id}:all"),
                Fold::Recent => format!("{id}:recent"),
            })
            .collect();
        self.store.set_setting("folds", &folds.join(","))?;
        let under = match self.under() {
            Some(Under::Feed(id)) => format!("feed:{id}"),
            Some(Under::Post(id)) => format!("post:{id}"),
            Some(Under::Shelved(id)) => format!("shelf:{id}"),
            None => String::new(),
        };
        self.store.set_setting("filter", &self.filter)?;
        self.store.set_setting("under", &under)
    }

    /// Puts the outline as it was when the program was last left: its folds, the cursor, and
    /// the post that was being read, at its line.
    fn restore(&mut self) -> Result<()> {
        let kept = |name| self.store.setting(name).map(Option::unwrap_or_default);
        let (folds, under, reading) = (kept("folds")?, kept("under")?, kept("reading")?);
        self.filter = kept("filter")?;
        for fold in folds.split(',') {
            let Some((id, fold)) = fold.split_once(':') else {
                continue;
            };
            let fold = match fold {
                "closed" => Fold::Closed,
                "all" => Fold::All,
                "recent" => Fold::Recent,
                _ => continue,
            };
            if let Ok(id) = id.parse() {
                self.folds.insert(id, fold);
            }
        }
        let under = under.split_once(':').and_then(|(kind, id)| {
            let id = id.parse().ok()?;
            Some(match kind {
                "feed" => Under::Feed(id),
                "shelf" => Under::Shelved(id),
                _ => Under::Post(id),
            })
        });
        self.rebuild(under);
        if let Ok(id) = reading.parse() {
            self.open_post(id)?;
        }
        Ok(())
    }

    // --- Keys ---

    pub fn key(&mut self, key: KeyEvent) -> Result<()> {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        // The kitty protocol can send a shifted key as the plain one with Shift held, which is
        // taken as its shifted character on a US layout, as vimtracker takes it.
        let code = match key.code {
            KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::SHIFT) => {
                KeyCode::Char(match c {
                    '/' => '?',
                    '=' => '+',
                    ';' => ':',
                    '[' => '{',
                    ',' => '<',
                    '.' => '>',
                    '4' => '$',
                    '6' => '^',
                    ']' => '}',
                    other => other.to_ascii_uppercase(),
                })
            }
            code => code,
        };
        if control && code == KeyCode::Char('c') {
            self.quit = true;
            return Ok(());
        }
        // A first key that's still waiting after this one starts its wait again.
        (self.prefix_since, self.prefix_shown) = (None, false);
        if self.help {
            self.help = false;
            return Ok(());
        }
        if let Some(lookup) = &mut self.lookup {
            // The window scrolls, and any other key puts it away.
            let page = lookup.height.max(1);
            match code {
                KeyCode::Char('d') if control => lookup.top += (page / 2).max(1),
                KeyCode::Char('u') if control => {
                    lookup.top = lookup.top.saturating_sub((page / 2).max(1));
                }
                KeyCode::Char('j') | KeyCode::Down => lookup.top += 1,
                KeyCode::Char('k') | KeyCode::Up => lookup.top = lookup.top.saturating_sub(1),
                KeyCode::Char(' ') | KeyCode::PageDown => lookup.top += page,
                KeyCode::PageUp => lookup.top = lookup.top.saturating_sub(page),
                KeyCode::Char('g') => lookup.top = 0,
                KeyCode::Char('G') => lookup.top = usize::MAX / 2,
                // In a footnote: a link of its by its number, and the line's next footnote.
                KeyCode::Char(digit @ '1'..='9') if !lookup.links.is_empty() => {
                    let url = lookup.links.get(digit as usize - '1' as usize).cloned();
                    if let Some(url) = url {
                        self.lookup = None;
                        self.open_page(url);
                    }
                }
                KeyCode::Enter => {
                    let next = lookup.note_at.take();
                    self.lookup = None;
                    if let Some((line, after)) = next {
                        self.open_note(line, after);
                    }
                }
                _ => self.lookup = None,
            }
            return Ok(());
        }
        if self.mode != Mode::Normal {
            return self.key_in_prompt(code, control);
        }
        self.status.clear();
        self.asking = None;
        if self.picker.is_some() {
            self.key_in_picker(code, control);
            return Ok(());
        }
        if self.jump.is_some() {
            self.key_in_jump(code);
            return Ok(());
        }
        if self.finding.is_some() {
            self.key_in_find(code);
            return Ok(());
        }
        // A count: digits before a key, where 0 is one only after another.
        if let KeyCode::Char(digit) = code
            && let Some(value) = digit.to_digit(10)
            && !control
            && self.prefix.is_none()
            && (value > 0 || self.count.is_some())
        {
            let count = self.count.unwrap_or(0) * 10 + value as usize;
            self.count = Some(count.min(99_999));
            return Ok(());
        }
        let count = self.count.take();
        if count.is_some() && code == KeyCode::Esc {
            return Ok(());
        }
        let prefix = self.prefix.take();
        // With a count, G and gg go to that line.
        let to_line = matches!(
            (prefix, code),
            (None, KeyCode::Char('G')) | (Some('g'), KeyCode::Char('g'))
        );
        if let (Some(line), true) = (count, to_line) {
            match (&mut self.reader, &mut self.results) {
                _ if self.links.is_some() => {
                    let links = self.links.as_mut().expect("checked");
                    links.move_to(line.saturating_sub(1));
                }
                (Some(reader), _) => reader.put(line.saturating_sub(1), 0),
                (None, _) if self.browsing.is_some() => {
                    let browsing = self.browsing.as_mut().expect("checked");
                    browsing.move_to(line.saturating_sub(1));
                }
                (None, _) if self.elsewhere.is_some() => {
                    let elsewhere = self.elsewhere.as_mut().expect("checked");
                    elsewhere.move_to(line.saturating_sub(1));
                }
                (None, Some(results)) => results.move_to(line.saturating_sub(1)),
                (None, None) => self.jump_to(line.saturating_sub(1)),
            }
            return Ok(());
        }
        // H, M and L put the cursor at the top, middle and bottom of what the window shows.
        // With a count, H and L go that many lines in from the edge.
        let place = match (prefix, control, code) {
            (None, false, KeyCode::Char('H')) => Some(Place::High),
            (None, false, KeyCode::Char('M')) => Some(Place::Middle),
            (None, false, KeyCode::Char('L')) => Some(Place::Low),
            _ => None,
        };
        if let Some(place) = place {
            let line = |top: usize, height: usize, lines: usize| {
                place.line(top, height, lines, count.unwrap_or(1))
            };
            if let Some(links) = &mut self.links {
                links.move_to(line(links.top, links.height, links.items.len()));
            } else if let Some(reader) = &mut self.reader {
                reader.put(line(reader.top, reader.height, reader.line_count()), 0);
            } else if let Some(browsing) = &mut self.browsing {
                browsing.move_to(line(browsing.top, browsing.height, browsing.items.len()));
            } else if let Some(sites) = &mut self.elsewhere {
                sites.move_to(line(sites.top, sites.height, sites.sites.len()));
            } else if let Some(results) = &mut self.results {
                results.move_to(line(results.top, results.height, results.hits.len()));
            } else {
                self.jump_to(line(self.top, self.height, self.rows.len()));
            }
            return Ok(());
        }
        // A key that's pressed twice, or a bracket and its letter, repeats as one key does.
        let pair = matches!(
            (prefix, code),
            (Some(' '), KeyCode::Char(' '))
                | (Some(']'), KeyCode::Char(']' | 'b'))
                | (Some('['), KeyCode::Char('[' | 'b'))
        );
        let times = match prefix {
            None if repeats(code, control) => count.unwrap_or(1),
            Some(_) if pair => count.unwrap_or(1),
            _ => 1,
        };
        for _ in 0..times {
            match code {
                KeyCode::Char(':') => {
                    self.mode = Mode::Command(String::new());
                    self.menu = Menu::of("", &self.source_names());
                }
                KeyCode::Char('?') => self.help = true,
                // Space is the leader everywhere but in a page's list of links.
                KeyCode::Char('b') if prefix == Some(' ') && !control => self.pick_source(),
                KeyCode::Char('f') if prefix == Some(' ') && !control => self.find_blog()?,
                KeyCode::Char('e') if prefix == Some(' ') && !control => self.open_elsewhere()?,
                KeyCode::Char(' ') if prefix.is_none() && !control && self.links.is_none() => {
                    self.prefix = Some(' ');
                }
                _ if self.links.is_some() => self.key_in_links(code, control, prefix),
                _ if self.reader.is_some() => self.key_in_reader(code, control, prefix)?,
                _ if self.browsing.is_some() => self.key_in_browsing(code, control, prefix)?,
                _ if self.elsewhere.is_some() => self.key_in_elsewhere(code, control, prefix)?,
                _ if self.results.is_some() => self.key_in_results(code, control, prefix)?,
                _ => self.key_in_outline(code, control, prefix)?,
            }
        }
        if self.prefix.is_some() {
            // The count is for the key the prefix is waiting on.
            self.count = count;
        }
        Ok(())
    }

    /// Opens the first footnote cited on a line at or after a column, in a window over the
    /// text. False when there's none.
    fn open_note(&mut self, line: usize, from: usize) -> bool {
        let Some(reader) = &self.reader else {
            return false;
        };
        // On the mark itself the cursor may be past its first column.
        let found = match reader.target() {
            Some(Target::Note(note)) if reader.cursor == (line, from) => Some((*note, from + 1)),
            _ => reader.note_on_line(line, from),
        };
        let Some((note, after)) = found else {
            return false;
        };
        let Some(doc) = reader.note(note) else {
            return false;
        };
        self.lookup = Some(Lookup::note(note, doc, (line, after)));
        true
    }

    /// `:set`, for the options Vim has that mean something here: `number` and
    /// `relativenumber`, as `nu` and `rnu` too, with `no` before to turn one off and `!` after
    /// to turn it over. What's set is kept for next time.
    fn set_options(&mut self, argument: &str) -> Result<()> {
        if argument.is_empty() {
            let on = |on: bool| if on { "" } else { "no" };
            self.status = format!(
                "{}number {}relativenumber",
                on(self.number),
                on(self.relative)
            );
        }
        for option in argument.split_whitespace() {
            let (name, toggle) = match option.strip_suffix('!') {
                Some(name) => (name, true),
                None => (option, false),
            };
            let (name, on) = match name.strip_prefix("no") {
                Some(name) if matches!(name, "nu" | "number" | "rnu" | "relativenumber") => {
                    (name, false)
                }
                _ => (name, true),
            };
            let (setting, value) = match name {
                "nu" | "number" => ("number", &mut self.number),
                "rnu" | "relativenumber" => ("relativenumber", &mut self.relative),
                _ => {
                    self.status = format!("no option called {option}: number, relativenumber");
                    continue;
                }
            };
            *value = if toggle { !*value } else { on };
            self.relative_said |= setting == "relativenumber";
            self.store
                .set_setting(setting, if *value { "on" } else { "off" })?;
        }
        Ok(())
    }

    /// How many columns the line numbers take beside so many lines, with none when they're
    /// off: three digits at least, as in Vim, so the text doesn't shift as a post grows.
    fn gutter(&self, lines: usize, relative: bool) -> u16 {
        match self.number || relative {
            true => lines.to_string().len().max(3) as u16,
            false => 0,
        }
    }

    /// The numbers beside a window's lines. With `relativenumber` each is how far the line is
    /// from the cursor's, which then has its own number at the left with `number`, or 0.
    fn numbers(
        &self,
        top: usize,
        cursor: usize,
        lines: usize,
        height: usize,
        relative: bool,
    ) -> Vec<Line<'static>> {
        self.numbers_as(self.number, top, cursor, lines, height, relative)
    }

    /// The numbers, with `number` as it's given and not as it's set.
    fn numbers_as(
        &self,
        number: bool,
        top: usize,
        cursor: usize,
        lines: usize,
        height: usize,
        relative: bool,
    ) -> Vec<Line<'static>> {
        let width = self.gutter(lines, relative || number) as usize;
        if width == 0 {
            return Vec::new();
        }
        (top..lines.min(top + height))
            .map(|line| {
                let here = Style::new().fg(theme::LAVENDER);
                match (line == cursor, relative, number) {
                    (true, true, true) => Line::styled(format!("{:<width$}", line + 1), here),
                    (true, true, false) => Line::styled(format!("{:>width$}", 0), here),
                    (true, false, _) => Line::styled(format!("{:>width$}", line + 1), here),
                    (false, true, _) => {
                        Line::styled(format!("{:>width$}", line.abs_diff(cursor)), theme::read())
                    }
                    (false, false, _) => {
                        Line::styled(format!("{:>width$}", line + 1), theme::read())
                    }
                }
            })
            .collect()
    }

    /// A key in the list of what a search of every post found.
    /// The sources there are, from the file and the usual ones.
    fn sources(&mut self) -> Option<Vec<Source>> {
        match self.feeds_file.as_ref().map(FeedsFile::sources) {
            Some(Ok(sources)) => Some(sources),
            Some(Err(error)) => {
                self.status = error.to_string();
                None
            }
            None => Some(Source::usual()),
        }
    }

    /// The names `:browse` takes, each with its source's title, for the `:` line to list.
    fn source_names(&self) -> Vec<(String, String)> {
        let sources = match &self.feeds_file {
            Some(file) => file.sources().unwrap_or_else(|_| Source::usual()),
            None => Source::usual(),
        };
        let named = sources
            .into_iter()
            .map(|source| (source.name, source.title));
        [(QUEUE.to_string(), "For you".to_string())]
            .into_iter()
            .chain(named)
            .collect()
    }

    /// Where keys are being pressed, as far as what they mean goes.
    fn key_place(&self) -> KeyPlace {
        if self.links.is_some() {
            KeyPlace::List
        } else if self.reader.is_some() {
            KeyPlace::Post
        } else if self.browsing.is_some() || self.elsewhere.is_some() {
            KeyPlace::List
        } else if self.results.is_some() {
            KeyPlace::Hits
        } else {
            KeyPlace::Outline
        }
    }

    /// What `:browse` with nothing said looks through while reading: the site of the link
    /// under the cursor, or of the page a link led to.
    fn browsable_here(&self) -> Option<String> {
        let reader = self.reader.as_ref()?;
        match reader.target() {
            Some(Target::Link(link)) => reader.link(*link).map(str::to_string),
            _ if !reader.is_post() => reader.post.head.url.clone(),
            _ => None,
        }
    }

    /// Opens the list of what there is to look through, to choose from by typing: the blog
    /// of the page being read first, when there is one, then the sources.
    fn pick_source(&mut self) {
        let Some(sources) = self.sources() else {
            return;
        };
        let here = self.browsable_here().map(|address| Item {
            label: format!("What else {} has", host_of(&address)),
            detail: "this page's blog".to_string(),
            pick: Pick::Browse(None, address),
        });
        let sources = sources.into_iter().map(|source| Item {
            // Its subject is there to type, to see only what's about it.
            detail: match &source.topic {
                Some(topic) => format!("{topic} · {}", host_of(&source.url)),
                None => host_of(&source.url),
            },
            pick: Pick::Browse(Some(source.title.clone()), source.url),
            label: source.title,
        });
        // And the way to the long list, which is a list of its own.
        let blogs = Item {
            label: "A blog, from a list of those Hacker News has liked".to_string(),
            detail: "Space f".to_string(),
            pick: Pick::Blogs,
        };
        let queue = Item {
            label: "For you".to_string(),
            detail: "the newest from each subject, as one list".to_string(),
            pick: Pick::Queue,
        };
        let cited = Item {
            label: "Elsewhere".to_string(),
            detail: "the sites your blogs link to · Space e".to_string(),
            pick: Pick::Elsewhere,
        };
        let items = here
            .into_iter()
            .chain([queue, cited])
            .chain(sources)
            .chain([blogs])
            .collect();
        self.picker = Some(Picker::new("Browse", items));
    }

    /// Opens the list of blogs to choose one from: the one kept, or fetched first when
    /// there's none. One kept a month is fetched again behind it.
    fn find_blog(&mut self) -> Result<()> {
        let kept = self.store.setting("blogs")?.filter(|text| !text.is_empty());
        let at = self
            .store
            .setting("blogs_at")?
            .and_then(|at| at.parse::<i64>().ok());
        let old = at.is_none_or(|at| self.now - at > BLOGS_KEPT);
        match kept {
            Some(text) => {
                self.pick_blog(&text);
                if old {
                    self.jobs.blogs(BLOGS);
                }
            }
            None => {
                self.status = "fetching the list of blogs".to_string();
                self.wants_blogs = true;
                self.jobs.blogs(BLOGS);
            }
        }
        Ok(())
    }

    /// The list of blogs as lines to choose from: each by its site, with the name it has in
    /// the list beside it, and those already subscribed to left out.
    fn pick_blog(&mut self, opml: &str) {
        let outlines = match opml::parse(opml) {
            Ok(outlines) => outlines,
            Err(error) => {
                self.status = format!("the list of blogs: {error}");
                return;
            }
        };
        let subscribed: HashSet<&str> = self.feeds.iter().map(|view| &view.feed.url[..]).collect();
        let items = outlines
            .into_iter()
            .filter(|outline| !subscribed.contains(&outline.feed_url[..]))
            .map(|outline| Item {
                label: site_of(&outline.feed_url),
                detail: outline.title.unwrap_or_default(),
                pick: Pick::Browse(None, outline.feed_url),
            })
            .collect();
        self.picker = Some(Picker::new("Blogs", items));
    }

    /// Keys in the list to choose from: what's typed narrows it.
    fn key_in_picker(&mut self, code: KeyCode, control: bool) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        match code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Char('c' | 'g') if control => self.picker = None,
            KeyCode::Down | KeyCode::Tab => picker.move_by(1),
            KeyCode::Up | KeyCode::BackTab => picker.move_by(-1),
            KeyCode::Char('n' | 'j') if control => picker.move_by(1),
            KeyCode::Char('p' | 'k') if control => picker.move_by(-1),
            KeyCode::Char('u') if control => {
                while !picker.query.is_empty() {
                    picker.pop();
                }
            }
            KeyCode::Backspace => picker.pop(),
            KeyCode::Char(character) if !control => picker.push(character),
            KeyCode::Enter => {
                // What's chosen, or with nothing by that name, what was typed as an address.
                let typed = picker.query.trim().to_string();
                let pick = match picker.chosen() {
                    Some(item) => Some(item.pick.clone()),
                    None if typed.contains('.') => Some(Pick::Browse(None, typed)),
                    None => None,
                };
                self.picker = None;
                match pick {
                    Some(Pick::Browse(title, address)) => {
                        self.status = format!("fetching {}", title.as_deref().unwrap_or(&address));
                        self.jobs.browse(title, address);
                    }
                    Some(Pick::Queue) => self.browse_queue(),
                    Some(Pick::Elsewhere) => {
                        if let Err(error) = self.open_elsewhere() {
                            self.status = error.to_string();
                        }
                    }
                    Some(Pick::Blogs) => {
                        if let Err(error) = self.find_blog() {
                            self.status = error.to_string();
                        }
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Notes a link from a source as opened. Failing to is no reason not to open it.
    /// Reads the ratings, and makes of them what's asked about links not yet rated.
    fn learn(&mut self) -> Result<()> {
        let rated = self.store.rated()?;
        self.taste = Taste::learned(&rated);
        self.rated = rated.into_iter().map(|one| (one.url, one.liked)).collect();
        Ok(())
    }

    /// The address and title of what the cursor is on, where that's something to read: the
    /// page being read, or a link in a source, or a post in the outline.
    fn link_here(&self) -> Option<(String, String)> {
        let post = |head: &PostHead| Some((head.url.clone()?, head.title.clone()));
        if let Some(reader) = &self.reader {
            return post(&reader.post.head);
        }
        if let Some(browsing) = &self.browsing {
            let item = browsing.items.get(browsing.cursor)?;
            return Some((item.url.clone()?, item.title.clone()));
        }
        match self.rows.get(self.cursor) {
            Some(&Row::Post(feed, at)) => post(&self.feeds[feed].posts[at]),
            _ => None,
        }
    }

    /// Rates what the cursor is on. The same said twice takes it back.
    fn rate(&mut self, liked: bool) -> Result<()> {
        let Some((url, title)) = self.link_here() else {
            self.status = "nothing here to rate".to_string();
            return Ok(());
        };
        let rated = Rated {
            site: host_of(&url),
            url,
            title,
            liked,
        };
        let said = match self.rated.get(&rated.url) {
            Some(&was) if was == liked => None,
            _ => Some(liked),
        };
        self.store.set_rated(&rated, said, self.now)?;
        self.learn()?;
        let what = match said {
            Some(true) => "liked",
            Some(false) => "not liked",
            None => "rating taken back",
        };
        // Until there are enough, it says how far off they are from being used.
        self.status = match self.taste.has_a_say() {
            true => what.to_string(),
            false if self.taste.ratings() >= taste::ENOUGH => {
                format!("{what}; the queue is ordered once there's one of each kind")
            }
            false => {
                let more = taste::ENOUGH - self.taste.ratings();
                format!("{what}; {more} more before the queue is ordered by them")
            }
        };
        Ok(())
    }

    /// Says what the ratings make of what the cursor is on.
    fn why(&mut self) {
        let Some((url, title)) = self.link_here() else {
            self.status = "nothing here to ask about".to_string();
            return;
        };
        let said = match self.rated.get(&url) {
            Some(true) => "you liked it; ",
            Some(false) => "you didn't like it; ",
            None => "",
        };
        self.status = format!("{said}{}", self.taste.why(&host_of(&url), &title));
    }

    fn store_opened(&mut self, address: &str) {
        if let Err(error) = self.store.set_opened(address, self.now) {
            self.status = error.to_string();
        }
    }

    /// Fetches the queue: the newest from each source that keeps to a subject, or from those
    /// the file names, as one list.
    fn browse_queue(&mut self) {
        let sources = match &self.feeds_file {
            Some(file) => file.queue(),
            None => Ok(Source::in_queue(Source::usual())),
        };
        match sources {
            Ok(sources) if sources.is_empty() => {
                self.status = "the queue has no sources".to_string();
            }
            Ok(sources) => {
                self.status = format!("fetching the newest from {} sources", sources.len());
                self.jobs
                    .queue(sources.into_iter().map(|source| source.url).collect());
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    /// Fetches a source to look through: one by its name, the only one there is when nothing
    /// is said, or any site or feed by its address.
    fn browse_source(&mut self, what: &str) {
        // With nothing said while reading: what else the page's blog has, before subscribing.
        if let (true, Some(address)) = (what.trim().is_empty(), self.browsable_here()) {
            self.status = format!("looking for a feed at {address}");
            self.jobs.browse(None, address);
            return;
        }
        let Some(sources) = self.sources() else {
            return;
        };
        let asked = what.trim().to_lowercase();
        if asked == QUEUE {
            return self.browse_queue();
        }
        let named = sources.iter().find(|source| source.name == asked);
        let begun = sources
            .iter()
            .find(|source| !asked.is_empty() && source.title.to_lowercase().starts_with(&asked));
        let (title, address) = match named.or(begun) {
            Some(source) => (Some(source.title.clone()), source.url.clone()),
            None if asked.contains('.') => (None, what.trim().to_string()),
            None => {
                self.status = ":browse a source's name or an address; Space b lists them".into();
                return;
            }
        };
        self.status = format!("fetching {}", title.as_deref().unwrap_or(&address));
        self.jobs.browse(title, address);
    }

    /// Keys in a source's list of links.
    #[allow(
        clippy::match_same_arms,
        reason = "a prefix's stray second key is dropped before the plain keys are tried"
    )]
    fn key_in_browsing(
        &mut self,
        code: KeyCode,
        control: bool,
        prefix: Option<char>,
    ) -> Result<()> {
        let Some(browsing) = &mut self.browsing else {
            return Ok(());
        };
        let half = (browsing.height / 2).max(1) as isize;
        let at = browsing.cursor;
        let address = browsing.items.get(at).and_then(|item| item.url.clone());
        match (prefix, code) {
            (Some('g'), KeyCode::Char('g')) => browsing.move_to(0),
            (Some('g'), KeyCode::Char('x')) => self.browse(address),
            (Some('g'), KeyCode::Char('y')) => self.copy(address),
            (Some(_), _) => {}
            (None, KeyCode::Char('d')) if control => browsing.move_by(half),
            (None, KeyCode::Char('u')) if control => browsing.move_by(-half),
            (None, KeyCode::Char('f')) if control => browsing.move_by(half * 2),
            (None, KeyCode::Char('b')) if control => browsing.move_by(-half * 2),
            (None, _) if control => {}
            (None, KeyCode::Char('g')) => self.prefix = Some('g'),
            (None, KeyCode::Char('j') | KeyCode::Down) => browsing.move_by(1),
            (None, KeyCode::Char('k') | KeyCode::Up) => browsing.move_by(-1),
            (None, KeyCode::Char('G')) => browsing.move_to(usize::MAX),
            (None, KeyCode::Char('l') | KeyCode::Enter | KeyCode::Right) => match address {
                // Read here, from its own page. q comes back to the list.
                Some(address) => {
                    browsing.seen.insert(at);
                    self.store_opened(&address);
                    self.open_page(address);
                }
                None => self.status = "it has no address".to_string(),
            },
            (None, KeyCode::Char('o')) => {
                browsing.seen.insert(at);
                if let Some(address) = &address {
                    self.store_opened(address);
                }
                self.browse(address);
            }
            (None, KeyCode::Char('y')) => self.copy(address),
            (None, KeyCode::Char('a')) => {
                // The blog the link is on, found from the page as :add finds it.
                if let Some(address) = address {
                    self.status = format!("looking for a feed at {address}");
                    self.jobs.find(address);
                }
            }
            (None, KeyCode::Char('t')) => {
                if let Some(address) = address {
                    self.try_out(address);
                }
            }
            (None, KeyCode::Char('+')) => self.rate(true)?,
            (None, KeyCode::Char('-')) => self.rate(false)?,
            (None, KeyCode::Char('r')) if browsing.input == QUEUE => self.browse_queue(),
            (None, KeyCode::Char('r')) => {
                let (title, input) = (browsing.title.clone(), browsing.input.clone());
                self.status = format!("fetching {title}");
                self.jobs.browse(Some(title), input);
            }
            (
                None,
                KeyCode::Char('q' | 'h') | KeyCode::Esc | KeyCode::Left | KeyCode::Backspace,
            ) => {
                // Back to what was being read when the list was asked for, over the list
                // it was opened from; or with nothing put by, to that list.
                let held = self.browsing.take().and_then(|list| list.held);
                self.browsing = self.browsed.pop();
                if let Some(mut held) = held {
                    // Its pictures are still with the terminal, and the window may have changed.
                    held.reader.stale = true;
                    self.reader = Some(held.reader);
                    self.back = held.back;
                    self.forward = held.forward;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Keys in the list of a page's links.
    #[allow(
        clippy::match_same_arms,
        reason = "a prefix's stray second key is dropped before the plain keys are tried"
    )]
    fn key_in_links(&mut self, code: KeyCode, control: bool, prefix: Option<char>) {
        let Some(links) = &mut self.links else {
            return;
        };
        let half = (links.height / 2).max(1) as isize;
        let address = links
            .items
            .get(links.cursor)
            .map(|(_, address)| address.clone());
        match (prefix, code) {
            (Some('g'), KeyCode::Char('g')) => links.move_to(0),
            (Some('g'), KeyCode::Char('x')) => self.browse(address),
            (Some('g'), KeyCode::Char('y')) => self.copy(address),
            (Some(_), _) => {}
            (None, KeyCode::Char('d')) if control => links.move_by(half),
            (None, KeyCode::Char('u')) if control => links.move_by(-half),
            (None, KeyCode::Char('f')) if control => links.move_by(half * 2),
            (None, KeyCode::Char('b')) if control => links.move_by(-half * 2),
            (None, _) if control => {}
            (None, KeyCode::Char('g')) => self.prefix = Some('g'),
            (None, KeyCode::Char('j') | KeyCode::Down) => links.move_by(1),
            (None, KeyCode::Char('k') | KeyCode::Up) => links.move_by(-1),
            (None, KeyCode::Char('G')) => links.move_to(usize::MAX),
            (None, KeyCode::Char('l') | KeyCode::Enter | KeyCode::Right) => {
                // Read here, with the list shut: C-o comes back to the page it was on.
                self.links = None;
                if let Some(address) = address {
                    self.open_page(address);
                }
            }
            (None, KeyCode::Char('o')) => self.browse(address),
            (None, KeyCode::Char('y')) => self.copy(address),
            (None, KeyCode::Char('a')) => {
                if let Some(address) = address {
                    self.status = format!("looking for a feed at {address}");
                    self.jobs.find(address);
                }
            }
            (
                None,
                KeyCode::Char('q' | 'h') | KeyCode::Esc | KeyCode::Left | KeyCode::Backspace,
            ) => self.links = None,
            _ => {}
        }
    }

    /// Opens the list of the page's links, on the link the cursor is on or the next after it.
    fn list_links(&mut self) {
        let Some(reader) = &self.reader else {
            return;
        };
        let items = reader.links();
        if items.is_empty() {
            self.status = "no links on this page".to_string();
            return;
        }
        let from = reader.link_from_cursor();
        self.links = Some(Links {
            cursor: from.unwrap_or(items.len() - 1),
            items,
            top: 0,
            height: 1,
        });
    }

    #[allow(
        clippy::match_same_arms,
        reason = "a prefix's stray second key is dropped before the plain keys are tried"
    )]
    fn key_in_results(&mut self, code: KeyCode, control: bool, prefix: Option<char>) -> Result<()> {
        let Some(results) = &mut self.results else {
            return Ok(());
        };
        let half = (results.height / 2).max(1) as isize;
        match (prefix, code) {
            (Some('g'), KeyCode::Char('g')) => results.move_to(0),
            (Some(_), _) => {}
            (None, KeyCode::Char('d')) if control => results.move_by(half),
            (None, KeyCode::Char('u')) if control => results.move_by(-half),
            (None, KeyCode::Char('f')) if control => results.move_by(half * 2),
            (None, KeyCode::Char('b')) if control => results.move_by(-half * 2),
            (None, _) if control => {}
            (None, KeyCode::Char('g')) => self.prefix = Some('g'),
            (None, KeyCode::Char('j') | KeyCode::Down) => results.move_by(1),
            (None, KeyCode::Char('k') | KeyCode::Up) => results.move_by(-1),
            (None, KeyCode::Char('G')) => results.move_to(usize::MAX),
            (None, KeyCode::Char('l') | KeyCode::Enter | KeyCode::Right) => {
                if let Some(hit) = results.hits.get(results.cursor) {
                    let (id, words) = (hit.head.id, results.words.clone());
                    self.open_post(id)?;
                    // The first of the words searched for is lit in the post, for n to go by.
                    if let Some(reader) = &mut self.reader {
                        reader.search = words.split_whitespace().next().map(str::to_string);
                    }
                }
            }
            (None, KeyCode::Char('o')) => {
                let url = results
                    .hits
                    .get(results.cursor)
                    .and_then(|hit| hit.head.url.clone());
                self.browse(url);
            }
            (
                None,
                KeyCode::Char('q' | 'h') | KeyCode::Esc | KeyCode::Left | KeyCode::Backspace,
            ) => {
                self.results = None;
            }
            _ => {}
        }
        Ok(())
    }

    /// Lists the sites the subscribed blogs link to, counted from the posts there are.
    fn open_elsewhere(&mut self) -> Result<()> {
        self.close_reader()?;
        let feeds: Vec<Feed> = self.feeds.iter().map(|feed| feed.feed.clone()).collect();
        let feeds: Vec<Feed> = feeds.into_iter().filter(|feed| feed.id != SHELF).collect();
        let checked = self.store.checked(self.now)?;
        let sites = self.elsewhere_sites(&feeds, &checked)?;
        // The blogs not looked at lately for a blogroll are, behind the list.
        let rolled = self.store.rolled(self.now)?;
        let unrolled: Vec<(i64, String)> = feeds
            .iter()
            .filter(|feed| !rolled.contains(&feed.id))
            .filter_map(|feed| Some((feed.id, feed.site_url.clone()?)))
            .collect();
        if !unrolled.is_empty() {
            self.jobs.rolls(unrolled);
        }
        // The first of those not yet looked at for a feed are, behind the list: one with
        // none is nobody's blog, and goes. A blogroll that gave the feed has said.
        let unknown = sites
            .iter()
            .filter(|site| site.feed.is_none() && !checked.contains_key(&site.host));
        let unknown: Vec<String> = unknown.take(CHECK_MOST).map(|s| s.host.clone()).collect();
        self.status = match (sites.len(), unknown.len()) {
            (0, _) => "no post links anywhere new yet".to_string(),
            (_, 0) => String::new(),
            (_, count) => format!("looking at {count} sites for feeds"),
        };
        if !unknown.is_empty() {
            self.jobs.check(unknown);
        }
        (self.browsing, self.results) = (None, None);
        self.browsed.clear();
        self.elsewhere = Some(Elsewhere {
            sites,
            cursor: 0,
            top: 0,
            height: 1,
        });
        Ok(())
    }

    /// The sites to list: what the posts link to and what the blogrolls list.
    fn elsewhere_sites(
        &self,
        feeds: &[Feed],
        checked: &HashMap<String, Option<String>>,
    ) -> Result<Vec<Site>> {
        let (posts, passed) = (self.store.linking()?, self.store.passed()?);
        let rolls = self.store.rolls()?;
        Ok(elsewhere::sites(feeds, &posts, &rolls, &passed, checked))
    }

    /// Keys in the list of sites linked to.
    #[allow(
        clippy::match_same_arms,
        reason = "a prefix's stray second key is dropped before the plain keys are tried"
    )]
    fn key_in_elsewhere(
        &mut self,
        code: KeyCode,
        control: bool,
        prefix: Option<char>,
    ) -> Result<()> {
        let Some(list) = &mut self.elsewhere else {
            return Ok(());
        };
        let half = (list.height / 2).max(1) as isize;
        let site = list.sites.get(list.cursor);
        let host = site.map(|site| site.host.clone());
        // What the newest post that links there links to.
        let cited = site.and_then(|site| {
            let cited = site.cites.first().map(|cite| cite.url.clone());
            cited.or_else(|| Some(site.listed.first()?.listed.url.clone()))
        });
        match (prefix, code) {
            (Some('g'), KeyCode::Char('g')) => list.move_to(0),
            (Some('g'), KeyCode::Char('x')) => self.browse(cited),
            (Some('g'), KeyCode::Char('y')) => self.copy(cited),
            (Some(_), _) => {}
            (None, KeyCode::Char('d')) if control => list.move_by(half),
            (None, KeyCode::Char('u')) if control => list.move_by(-half),
            (None, KeyCode::Char('f')) if control => list.move_by(half * 2),
            (None, KeyCode::Char('b')) if control => list.move_by(-half * 2),
            (None, _) if control => {}
            (None, KeyCode::Char('g')) => self.prefix = Some('g'),
            (None, KeyCode::Char('j') | KeyCode::Down) => list.move_by(1),
            (None, KeyCode::Char('k') | KeyCode::Up) => list.move_by(-1),
            (None, KeyCode::Char('G')) => list.move_to(usize::MAX),
            (None, KeyCode::Char('l') | KeyCode::Enter | KeyCode::Right) => {
                // What the site has lately, to look through before subscribing.
                let feed = site.and_then(|site| site.feed.clone());
                if let Some(host) = host {
                    self.status = format!("looking for a feed at {host}");
                    self.jobs
                        .browse(None, feed.unwrap_or_else(|| format!("https://{host}/")));
                }
            }
            // The page that was linked to, read here: q comes back to the list.
            (None, KeyCode::Char('p')) => {
                if let Some(cited) = cited {
                    self.open_page(cited);
                }
            }
            (None, KeyCode::Char('o')) => self.browse(cited),
            (None, KeyCode::Char('y')) => self.copy(cited),
            (None, KeyCode::Char('a')) => {
                if let Some(host) = host {
                    self.status = format!("looking for a feed at {host}");
                    self.jobs.find(host);
                }
            }
            (None, KeyCode::Char('t')) => {
                if let Some(host) = host {
                    self.try_out(host);
                }
            }
            (None, KeyCode::Char('d')) => {
                // Passed over, for good.
                if let Some(host) = host {
                    self.store.set_passed(&host)?;
                    list.sites.remove(list.cursor);
                    list.move_by(0);
                    self.status = format!("passed over {host}");
                }
            }
            (
                None,
                KeyCode::Char('q' | 'h') | KeyCode::Esc | KeyCode::Left | KeyCode::Backspace,
            ) => self.elsewhere = None,
            _ => {}
        }
        Ok(())
    }

    /// Searches every post for words, and lists what has them all.
    fn search(&mut self, words: &str) -> Result<()> {
        if words.is_empty() {
            self.status = "search for what? :search <words>".to_string();
            return Ok(());
        }
        let hits = self.store.search(words, MOST_HITS)?;
        if hits.is_empty() {
            self.status = format!("no post has “{words}”");
            return Ok(());
        }
        self.close_reader()?;
        self.results = Some(Results {
            words: words.to_string(),
            hits,
            cursor: 0,
            top: 0,
            height: 0,
        });
        Ok(())
    }

    /// A key while a search of the post is being typed. The cursor goes to the next match as
    /// each character is typed, and the matches in sight have letters beside them as in a
    /// jump: a letter goes to its match, Enter stays at the one the cursor is on, and Esc goes
    /// back to where the search started.
    fn key_in_find(&mut self, code: KeyCode) {
        let (Some(finding), Some(reader)) = (&mut self.finding, &mut self.reader) else {
            self.finding = None;
            return;
        };
        let jump = &mut finding.jump;
        match code {
            KeyCode::Enter => {
                self.finding = None;
                return;
            }
            KeyCode::Char(c) if jump.labelled(c).is_some() => {
                if let Some(found) = jump.labelled(c) {
                    reader.put(found.line, found.start);
                }
                self.finding = None;
                return;
            }
            KeyCode::Char(c) => jump.pattern.push(c),
            KeyCode::Backspace if !jump.pattern.is_empty() => {
                jump.pattern.pop();
            }
            _ => {
                // Given up: as it was before the search.
                reader.search = finding.before.take();
                reader.put(finding.origin.0, finding.origin.1);
                reader.top = finding.top;
                self.finding = None;
                return;
            }
        }
        reader.search = Some(jump.pattern.clone()).filter(|pattern| !pattern.is_empty());
        reader.put(finding.origin.0, finding.origin.1);
        reader.top = finding.top;
        reader.scroll(0);
        if reader.go_found(finding.origin, true, true).is_none() && reader.search.is_some() {
            self.status = format!("nothing in the post has “{}”", jump.pattern);
        }
        let all = reader.find_all(&jump.pattern);
        jump.set_among(reader.find(&jump.pattern), reader.cursor, &all);
    }

    /// A key while a jump is being typed: a letter beside a match goes to it, Enter to the
    /// nearest, and anything else is more of what's looked for.
    fn key_in_jump(&mut self, code: KeyCode) {
        let (Some(jump), Some(reader)) = (&mut self.jump, &mut self.reader) else {
            self.jump = None;
            return;
        };
        let to = match code {
            KeyCode::Enter => jump.found.first().map(|&(found, _)| found),
            KeyCode::Backspace if !jump.pattern.is_empty() => {
                jump.pattern.pop();
                jump.set(reader.find(&jump.pattern), reader.cursor);
                return;
            }
            KeyCode::Char(c) if jump.labelled(c).is_some() => jump.labelled(c),
            KeyCode::Char(c) => {
                jump.pattern.push(c);
                jump.set(reader.find(&jump.pattern), reader.cursor);
                if jump.found.is_empty() {
                    self.status = format!("nothing in sight has “{}”", jump.pattern);
                    self.jump = None;
                }
                return;
            }
            _ => None,
        };
        if let Some(found) = to {
            reader.put(found.line, found.start);
        }
        self.jump = None;
    }

    #[allow(
        clippy::match_same_arms,
        reason = "a prefix's stray second key is dropped before the plain keys are tried"
    )]
    fn key_in_outline(&mut self, code: KeyCode, control: bool, prefix: Option<char>) -> Result<()> {
        let half = (self.height / 2).max(1) as isize;
        let off = SCROLL_OFF.min(self.height.saturating_sub(1) / 2);
        match (prefix, code) {
            (Some('g'), KeyCode::Char('g')) => self.jump_to(0),
            (Some('z'), KeyCode::Char('a')) => {
                let fold = self.feed_under().map(|feed| self.fold(feed));
                self.set_fold(if fold == Some(Fold::Closed) {
                    Fold::Recent
                } else {
                    Fold::Closed
                });
            }
            (Some('z'), KeyCode::Char('t') | KeyCode::Enter) => {
                self.top = self.cursor.saturating_sub(off);
            }
            (Some('z'), KeyCode::Char('z' | '.')) => {
                self.top = self.cursor.saturating_sub(self.height / 2);
            }
            (Some('z'), KeyCode::Char('b' | '-')) => {
                self.top = (self.cursor + off + 1).saturating_sub(self.height);
            }
            (Some('z'), KeyCode::Char('o')) => self.set_fold(Fold::Recent),
            (Some('z'), KeyCode::Char('c')) => self.set_fold(Fold::Closed),
            (Some('z'), KeyCode::Char('O')) => self.set_fold(Fold::All),
            (Some('z'), KeyCode::Char('M')) => self.set_every_fold(Fold::Closed),
            (Some('z'), KeyCode::Char('R')) => self.set_every_fold(Fold::Recent),
            (Some(_), _) => {}
            (None, KeyCode::Char('d')) if control => self.move_by(half),
            (None, KeyCode::Char('u')) if control => self.move_by(-half),
            (None, KeyCode::Char('f')) if control => self.move_by(half * 2),
            (None, KeyCode::Char('b')) if control => self.move_by(-half * 2),
            (None, KeyCode::Char('o')) if control => self.jump_back(true),
            (None, KeyCode::Char('i')) if control => self.jump_back(false),
            (None, _) if control => {}
            (None, KeyCode::Char(c @ ('g' | 'z'))) => self.prefix = Some(c),
            (None, KeyCode::Char('j') | KeyCode::Down) => self.move_by(1),
            (None, KeyCode::Char('k') | KeyCode::Up) => self.move_by(-1),
            (None, KeyCode::Char('J' | '}')) => self.move_feed(true),
            (None, KeyCode::Char('K' | '{')) => self.move_feed(false),
            (None, KeyCode::Char('G')) => self.jump_to(usize::MAX),
            (None, KeyCode::Char('<')) => self.move_level(true)?,
            (None, KeyCode::Char('>')) => self.move_level(false)?,
            // Enter reads a post. On a subscription it opens it a level, as l does.
            (None, KeyCode::Enter) if matches!(self.rows.get(self.cursor), Some(Row::Post(..))) => {
                if let Some(&Row::Post(feed, post)) = self.rows.get(self.cursor) {
                    let id = self.feeds[feed].posts[post].id;
                    let from_shelf = self.feeds[feed].feed.id == SHELF;
                    self.open_post(id)?;
                    self.from_shelf = from_shelf;
                }
            }
            // l and h are for how much of a blog is shown, from anywhere in it: its name
            // alone, its latest posts, all of them. They never open a post.
            (None, KeyCode::Char('l') | KeyCode::Enter | KeyCode::Right) => {
                match self.feed_under().map(|feed| self.fold(feed)) {
                    Some(Fold::Closed) => self.set_fold(Fold::Recent),
                    Some(Fold::Recent | Fold::All) => self.set_fold(Fold::All),
                    None => {}
                }
            }
            (None, KeyCode::Char('h') | KeyCode::Left) => {
                if let Some(feed) = self.feed_under() {
                    // A blog with no more posts than its latest has one level to shut.
                    let more = self.feeds[feed].posts.len() > RECENT;
                    match self.fold(feed) {
                        Fold::All if more => self.set_fold(Fold::Recent),
                        _ => self.set_fold(Fold::Closed),
                    }
                }
            }
            (None, KeyCode::Char('o')) => {
                let url = self.rows.get(self.cursor).and_then(|&row| match row {
                    Row::Feed(feed) => self.feeds[feed].feed.site_url.clone(),
                    Row::Post(feed, post) => self.feeds[feed].posts[post].url.clone(),
                });
                self.browse(url);
            }
            (None, KeyCode::Char('m')) => {
                if let Some(&Row::Post(feed, post)) = self.rows.get(self.cursor) {
                    let head = &self.feeds[feed].posts[post];
                    let (id, read) = (head.id, !head.read);
                    self.store.set_read(id, read)?;
                    // Where it is under its blog, and where it is on the shelf.
                    for view in &mut self.feeds {
                        let same = view.posts.iter_mut().filter(|head| head.id == id);
                        same.for_each(|head| head.read = read);
                    }
                    self.move_by(1);
                }
            }
            (None, KeyCode::Char('+')) => self.rate(true)?,
            (None, KeyCode::Char('-')) => self.rate(false)?,
            (None, KeyCode::Char('S')) => {
                if let Some(&Row::Post(feed, post)) = self.rows.get(self.cursor) {
                    let id = self.feeds[feed].posts[post].id;
                    self.toggle_shelved(id)?;
                    self.reload()?;
                }
            }
            (None, KeyCode::Char('r')) => self.refresh(),
            (None, KeyCode::Char('/')) => {
                self.filter.clear();
                self.mode = Mode::Search;
            }
            (None, KeyCode::Esc) if !self.filter.is_empty() => {
                self.filter.clear();
                self.rebuild(self.under());
            }
            // q comes back from things, and here there's nothing to come back from: leaving
            // is said outright, so a q too many doesn't shut the reader.
            (None, KeyCode::Char('q')) => self.status = ":q to quit".to_string(),
            _ => {}
        }
        Ok(())
    }

    #[allow(
        clippy::match_same_arms,
        reason = "a prefix's stray second key is dropped before the plain keys are tried"
    )]
    fn key_in_reader(&mut self, code: KeyCode, control: bool, prefix: Option<char>) -> Result<()> {
        let Some(reader) = &mut self.reader else {
            return Ok(());
        };
        let page = reader.height.max(2) as isize;
        match (prefix, code) {
            (Some('g'), KeyCode::Char('g')) => reader.go_top(),
            (Some('g'), KeyCode::Char('x')) => self.browse_target(),
            (Some('g'), KeyCode::Char('l')) => self.list_links(),
            // Space is the leader: twice is a page down, and other keys after it are to come.
            (Some(' '), KeyCode::Char(' ')) => reader.page(page - 1),
            (Some(']'), KeyCode::Char('b')) => self.open_neighbour(true)?,
            (Some('['), KeyCode::Char('b')) => self.open_neighbour(false)?,
            (Some(']'), KeyCode::Char(']')) => {
                if !reader.heading(true) {
                    self.status = "no heading further on".to_string();
                }
            }
            (Some('['), KeyCode::Char('[')) => {
                if !reader.heading(false) {
                    self.status = "no heading further back".to_string();
                }
            }
            (Some('g'), KeyCode::Char('y')) => {
                // The link under the cursor, or with none there the page itself.
                let address = match reader.target() {
                    Some(Target::Link(link)) => reader.link(*link).map(str::to_string),
                    Some(Target::Picture(source)) => Some(source.clone()),
                    _ => reader.post.head.url.clone(),
                };
                self.copy(address);
            }
            (Some('z'), KeyCode::Char('a' | 'o' | 'c')) => {
                if !reader.toggle_details() {
                    self.status = "nothing on this line opens".to_string();
                }
            }
            (Some('z'), KeyCode::Char('t') | KeyCode::Enter) => reader.view(View::Top),
            (Some('z'), KeyCode::Char('z' | '.')) => reader.view(View::Middle),
            (Some('z'), KeyCode::Char('b' | '-')) => reader.view(View::Bottom),
            (Some(_), _) => {}
            (None, KeyCode::Char('d')) if control => reader.page(page / 2),
            (None, KeyCode::Char('u')) if control => reader.page(-page / 2),
            (None, KeyCode::Char('f')) if control => reader.page(page - 1),
            (None, KeyCode::Char('b')) if control => reader.page(1 - page),
            (None, KeyCode::Char('e')) if control => reader.scroll(1),
            (None, KeyCode::Char('y')) if control => reader.scroll(-1),
            (None, KeyCode::Char('o')) if control => self.go_back()?,
            (None, KeyCode::Char('i')) if control => self.go_forward(),
            (None, _) if control => {}
            (None, KeyCode::Char(c @ ('g' | 'z' | ' ' | '[' | ']'))) => self.prefix = Some(c),
            (None, KeyCode::Char('j') | KeyCode::Down) => reader.move_lines(1),
            (None, KeyCode::Char('k') | KeyCode::Up) => reader.move_lines(-1),
            (None, KeyCode::Char('l') | KeyCode::Right) => reader.move_columns(1),
            (None, KeyCode::Char('h') | KeyCode::Left) => reader.move_columns(-1),
            (None, KeyCode::Char('w' | 'W')) => reader.word_forward(),
            (None, KeyCode::Char('b' | 'B')) => reader.word_back(),
            (None, KeyCode::Char('e' | 'E')) => reader.word_end(),
            (None, KeyCode::Char('0') | KeyCode::Home) => reader.line_start(),
            (None, KeyCode::Char('^')) => reader.first_word(),
            (None, KeyCode::Char('$') | KeyCode::End) => reader.line_end(),
            (None, KeyCode::Char('}')) => reader.paragraph(true),
            (None, KeyCode::Char('{')) => reader.paragraph(false),
            (None, KeyCode::PageDown) => reader.page(page - 1),
            (None, KeyCode::PageUp) => reader.page(1 - page),
            (None, KeyCode::Char('G')) => reader.go_bottom(),
            (None, KeyCode::Char('s')) => self.jump = Some(Jump::default()),
            (None, KeyCode::Char('/')) => {
                self.finding = Some(Finding {
                    jump: Jump::default(),
                    origin: reader.cursor,
                    top: reader.top,
                    before: reader.search.clone(),
                });
            }
            (None, KeyCode::Char(c @ ('n' | 'N'))) => {
                self.status = match reader.go_found(reader.cursor, c == 'n', false) {
                    Some((which, of)) => {
                        format!(
                            "/{}  {which} of {of}",
                            reader.search.as_deref().unwrap_or("")
                        )
                    }
                    None if reader.search.is_some() => "nothing in the post has that".to_string(),
                    None => "nothing searched for yet: / searches the post".to_string(),
                };
            }
            // Esc puts a search away before it leaves the post.
            (None, KeyCode::Esc) if reader.search.is_some() => reader.search = None,
            (None, KeyCode::Char('K')) => match reader.word() {
                Some(word) => match dict::system(&word) {
                    Some(parts) => self.lookup = Some(Lookup::new(word, parts)),
                    None => {
                        self.status = format!("looking up “{word}” in Wiktionary");
                        self.asking = Some(word.clone());
                        self.jobs.define(word);
                    }
                },
                None => self.status = "no word under the cursor".to_string(),
            },
            (None, KeyCode::Tab) => {
                if !reader.next_mark(true) {
                    self.status = "no link after this".to_string();
                }
            }
            (None, KeyCode::BackTab) => {
                if !reader.next_mark(false) {
                    self.status = "no link before this".to_string();
                }
            }
            (None, KeyCode::Enter) => match reader.target() {
                Some(Target::Link(link)) => {
                    if let Some(url) = reader.link(*link).map(str::to_string) {
                        self.open_page(url);
                    }
                }
                Some(Target::Picture(_)) => self.browse_target(),
                // A footnote under the cursor, or else the first on the line.
                Some(Target::Note(_)) => {
                    let (line, column) = reader.cursor;
                    self.open_note(line, column);
                }
                Some(Target::Details(_)) => {
                    reader.toggle_details();
                }
                None => {
                    let line = reader.cursor.0;
                    if !reader.toggle_details() && !self.open_note(line, 0) {
                        self.status = "no link or footnote here".to_string();
                    }
                }
            },
            (None, KeyCode::Char('f')) if !reader.is_post() => {}
            (None, KeyCode::Char('f')) => {
                if reader.full {
                    reader.show(false);
                    self.status = "the feed's text".to_string();
                } else if reader.post.full_html.is_some() {
                    reader.show(true);
                    self.status = "the full text, from its page".to_string();
                } else {
                    self.fetch_full();
                }
                self.fetch_pictures();
            }
            (None, KeyCode::Char('o')) => {
                let url = reader.post.head.url.clone();
                self.browse(url);
            }
            (None, KeyCode::Char('+')) => self.rate(true)?,
            (None, KeyCode::Char('-')) => self.rate(false)?,
            (None, KeyCode::Char('S')) => {
                // The post, and not a page a link led to from it.
                match self.back.first().unwrap_or(reader) {
                    post if post.is_post() => {
                        let id = post.post.head.id;
                        self.toggle_shelved(id)?;
                    }
                    _ => self.status = "only a post from a blog goes on the shelf".to_string(),
                }
            }
            (None, KeyCode::Char('m')) if reader.is_post() => {
                // Not read after all: back to the outline with the post as it was.
                let id = reader.post.head.id;
                self.store.set_read(id, false)?;
                for view in &mut self.feeds {
                    view.posts
                        .iter_mut()
                        .filter(|head| head.id == id)
                        .for_each(|h| h.read = false);
                }
                self.close_reader()?;
            }
            (None, KeyCode::Char('q') | KeyCode::Esc | KeyCode::Backspace) => self.go_back()?,
            _ => {}
        }
        Ok(())
    }

    fn browse(&mut self, url: Option<String>) {
        self.status = match url {
            Some(url) if open_in_browser(&url) => format!("opened {url}"),
            Some(url) => format!("couldn't open {url}"),
            None => "no address to open".to_string(),
        };
    }

    fn key_in_prompt(&mut self, code: KeyCode, control: bool) -> Result<()> {
        // On the : line Tab and C-n go on through what the word could be, and S-Tab and C-p
        // back, each put in the line as it's chosen.
        if let Mode::Command(line) = &mut self.mode {
            let step = match code {
                KeyCode::Tab => Some(true),
                KeyCode::BackTab => Some(false),
                KeyCode::Char('n') if control => Some(true),
                KeyCode::Char('p') if control => Some(false),
                _ => None,
            };
            if let Some(forward) = step {
                if let Some(completed) = self.menu.step(line, forward) {
                    *line = completed;
                }
                return Ok(());
            }
            if control {
                return Ok(());
            }
        }
        match (&mut self.mode, code) {
            (Mode::Search, KeyCode::Esc) => {
                self.filter.clear();
                self.mode = Mode::Normal;
            }
            (Mode::Search, KeyCode::Enter) | (Mode::Command(_), KeyCode::Esc) => {
                self.mode = Mode::Normal;
            }
            (Mode::Search, KeyCode::Backspace) => {
                if self.filter.pop().is_none() {
                    self.mode = Mode::Normal;
                }
            }
            (Mode::Search, KeyCode::Char(c)) => self.filter.push(c),
            (Mode::Command(line), KeyCode::Enter) => {
                let line = std::mem::take(line);
                self.mode = Mode::Normal;
                return self.command(line.trim());
            }
            (Mode::Command(line), KeyCode::Backspace) => {
                if line.pop().is_none() {
                    self.mode = Mode::Normal;
                }
            }
            (Mode::Command(line), KeyCode::Char(c)) => line.push(c),
            _ => return Ok(()),
        }
        if let Mode::Command(line) = &self.mode {
            self.menu = Menu::of(line, &self.source_names());
        }
        // The outline follows the search as it's typed, from its top.
        if self.reader.is_none()
            && matches!(code, KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Esc)
        {
            self.rebuild(None);
            if self.mode == Mode::Search {
                self.cursor = 0;
            }
        }
        Ok(())
    }

    fn command(&mut self, line: &str) -> Result<()> {
        let (name, argument) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let argument = argument.trim();
        // A command is known by enough of how it begins.
        let name = hints::resolve(name).unwrap_or(name);
        match name {
            "" => {}
            "q" | "quit" => self.quit = true,
            "r" | "refresh" => self.refresh(),
            "sync" if self.feeds_file.is_none() => self.status = "no feeds.toml".to_string(),
            "sync" => self.sync()?,
            "set" | "se" => self.set_options(argument)?,
            "search" | "s" | "grep" => self.search(argument)?,
            "browse" | "b" => self.browse_source(argument),
            "hn" => self.browse_source("hn"),
            "queue" => self.browse_queue(),
            "elsewhere" => self.open_elsewhere()?,
            "blogs" => self.find_blog()?,
            "add" | "try" => {
                let address = Some(argument.to_string())
                    .filter(|a| !a.is_empty())
                    .or_else(|| self.address_here());
                match (address, name) {
                    (Some(address), "try") => self.try_out(address),
                    (Some(address), _) => {
                        self.status = format!("looking for a feed at {address}");
                        self.jobs.find(address);
                    }
                    (None, name) => self.status = format!("{name} what? :{name} <address>"),
                }
            }
            "why" => self.why(),
            "refetch" => self.refetch()?,
            "keep" => match self.feed_under().map(|feed| self.feeds[feed].feed.clone()) {
                Some(feed) if feed.trial.is_some() => {
                    self.store.set_trial(feed.id, None)?;
                    let listed = [Some(feed.url.as_str()), feed.source.as_deref()];
                    let listed: Vec<&str> = listed.into_iter().flatten().collect();
                    let file = self.feeds_file.as_ref();
                    if let Some(Err(error)) = file.map(|file| file.set_trial(&listed, false)) {
                        self.status = error.to_string();
                    } else {
                        self.status = format!("keeping {}", feed.title);
                    }
                    self.reload()?;
                }
                Some(_) => self.status = "it isn't on trial".to_string(),
                None => self.status = "no subscription under the cursor".to_string(),
            },
            "import" => {
                let home = std::env::var("HOME").unwrap_or_default();
                let file = argument
                    .strip_prefix("~/")
                    .map_or_else(|| argument.to_string(), |rest| format!("{home}/{rest}"));
                match import(&self.store, self.feeds_file.as_ref(), Path::new(&file)) {
                    Ok(added) => {
                        self.reload()?;
                        self.refresh();
                        self.status = format!("{added} new subscriptions");
                    }
                    Err(error) => self.status = error.to_string(),
                }
            }
            "unsubscribe" if self.reader.is_some() => {
                self.status = "unsubscribe from the outline".to_string();
            }
            "unsubscribe" => match self.feed_under() {
                Some(feed) => {
                    self.close_reader()?;
                    let feed = self.feeds[feed].feed.clone();
                    if feed.id == SHELF {
                        self.status = "the shelf isn't a subscription".to_string();
                        return Ok(());
                    }
                    self.status = format!("unsubscribed from {}", feed.title);
                    self.store.remove_feed(feed.id)?;
                    // Out of the file too, or the next start would subscribe to it again.
                    let listed = [Some(feed.url.as_str()), feed.source.as_deref()];
                    let listed: Vec<&str> = listed.into_iter().flatten().collect();
                    if let Some(Err(error)) =
                        self.feeds_file.as_ref().map(|file| file.remove(&listed))
                    {
                        self.status = error.to_string();
                    }
                    self.reload()?;
                }
                None => self.status = "no subscription under the cursor".to_string(),
            },
            other => self.status = format!("not a command: {other}"),
        }
        Ok(())
    }

    // --- Drawing ---

    pub fn draw(&mut self, frame: &mut Frame) {
        frame.render_widget(Block::new().style(theme::base()), frame.area());
        let [body, bottom] = Self::split(frame.area());
        // A list always has its lines numbered from the cursor's, to jump by.
        let [gutter, list] =
            Layout::horizontal([Constraint::Length(LIST_GUTTER), Constraint::Min(0)]).areas(body);
        if let Some(links) = &mut self.links {
            links.draw(frame, list);
            let numbers = list_numbers(links.top, links.cursor, links.items.len(), links.height, 2);
            frame.render_widget(Paragraph::new(numbers), gutter);
        } else if self.reader.is_some() {
            self.draw_reader(frame, body);
        } else if let Some(browsing) = &mut self.browsing {
            browsing.draw(frame, list, self.now, &self.rated);
            let (top, cursor) = (browsing.top, browsing.cursor);
            let numbers = list_numbers(top, cursor, browsing.items.len(), browsing.height, 1);
            frame.render_widget(Paragraph::new(numbers), gutter);
        } else if let Some(sites) = &mut self.elsewhere {
            sites.draw(frame, list, self.now);
            let numbers = list_numbers(sites.top, sites.cursor, sites.sites.len(), sites.height, 3);
            frame.render_widget(Paragraph::new(numbers), gutter);
        } else if let Some(results) = &mut self.results {
            results.draw(frame, list, self.now);
            let numbers = list_numbers(
                results.top,
                results.cursor,
                results.hits.len(),
                results.height,
                3,
            );
            frame.render_widget(Paragraph::new(numbers), gutter);
        } else {
            self.draw_outline(frame, body);
        }
        self.draw_bottom(frame, bottom);
        if let Some(lookup) = &mut self.lookup {
            let row = self.reader.as_ref().and_then(Reader::cursor_in_window);
            lookup.draw(frame, body, row.map(|(_, down)| down));
        }
        if let Some(picker) = &mut self.picker {
            picker.draw(frame, body);
        }
        if let Mode::Command(line) = &self.mode {
            hints::draw_command(frame, body, line, &self.menu);
        }
        if let (true, Some(first)) = (self.prefix_shown, self.prefix) {
            hints::draw_after(frame, body, first, self.key_place());
        }
        if self.help {
            draw_help(frame, body);
        }
    }

    fn draw_outline(&mut self, frame: &mut Frame, area: Rect) {
        self.height = area.height as usize;
        if self.feeds.is_empty() {
            let lines = vec![
                Line::from(Span::styled("No subscriptions yet.", theme::bold())),
                Line::raw(""),
                Line::raw(":add <address>     a site or its feed"),
                Line::raw(":import <file>     an OPML file from another reader"),
            ];
            let area = area.inner(ratatui::layout::Margin::new(2, 1));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        }
        // Keep the cursor inside the window, a few lines from its edge when there's room.
        let off = SCROLL_OFF.min(self.height.saturating_sub(1) / 2);
        self.top = self.top.min(self.cursor.saturating_sub(off));
        let lowest = (self.cursor + off + 1).min(self.rows.len());
        self.top = self.top.max(lowest.saturating_sub(self.height));

        // Numbered from the cursor unless that was turned off: the outline is moved about
        // in by counts.
        let relative = self.relative || !self.relative_said;
        let numbers = self.numbers_as(
            self.number || !self.relative_said,
            self.top,
            self.cursor,
            self.rows.len(),
            self.height,
            relative,
        );
        let gutter = numbers.first().map_or(0, |line| line.width() + 1) as u16;
        let beside = Rect {
            x: area.x + 1,
            width: gutter.min(area.width.saturating_sub(1)),
            ..area
        };
        frame.render_widget(Paragraph::new(numbers), beside);
        let width = area.width.saturating_sub(2 + gutter).min(OUTLINE_WIDTH) as usize;
        let lines: Vec<Line> = self
            .rows
            .iter()
            .enumerate()
            .skip(self.top)
            .take(self.height)
            .map(|(index, &row)| {
                let mut line = self.row_line(row, width);
                if index == self.cursor {
                    line = line.patch_style(theme::cursor());
                }
                line
            })
            .collect();
        let area = Rect {
            x: area.x + 1 + gutter,
            width: area.width.saturating_sub(1 + gutter),
            ..area
        };
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn row_line(&self, row: Row, width: usize) -> Line<'static> {
        match row {
            Row::Feed(feed) => {
                let view = &self.feeds[feed];
                let mark = if self.fold(feed) == Fold::Closed {
                    "▸ "
                } else {
                    "▾ "
                };
                let (when, when_style) = match (&view.feed.last_error, view.posts.first()) {
                    (Some(_), _) => ("fetch failed".to_string(), Style::new().fg(theme::WARN)),
                    // The shelf has no age, and no count: it's only there.
                    _ if view.feed.id == SHELF => (String::new(), theme::faint()),
                    (None, Some(post)) => (age(self.now, post.published), theme::faint()),
                    (None, None) => ("—".to_string(), theme::faint()),
                };
                // One on trial says so, and how long it has.
                let trial = view.feed.trial.map_or(String::new(), |began| {
                    let left = ((began + TRIAL - self.now).max(0) + DAY - 1) / DAY;
                    format!("  on trial, {left}d left")
                });
                let room = width.saturating_sub(2 + when.width() + 1 + trial.width());
                // A pinned blog's mark is in the accent, and a quiet blog's name is faint.
                let (mark_style, title_style) = match view.feed.level {
                    Level::Pinned => (Style::new().fg(theme::ACCENT), theme::feed()),
                    Level::Normal => (theme::faint(), theme::feed()),
                    Level::Quiet => (theme::faint(), theme::faint()),
                };
                Line::from(vec![
                    Span::styled(mark, mark_style),
                    Span::styled(fit(&view.feed.title, room), title_style),
                    Span::styled(trial, theme::faint()),
                    Span::styled(format!(" {when}"), when_style),
                ])
            }
            Row::Post(feed, post) => {
                let head = &self.feeds[feed].posts[post];
                let when = age(self.now, head.published);
                // How long it takes to read, or that the rest of it isn't to be had here.
                let (long, long_style) = match (head.stub, head.words) {
                    (true, _) => ("cut off ".to_string(), Style::new().fg(theme::YELLOW)),
                    (false, Some(words)) => (
                        format!("{} min ", words.div_ceil(WORDS_A_MINUTE)),
                        theme::faint(),
                    ),
                    (false, None) => (String::new(), theme::faint()),
                };
                let room = width.saturating_sub(4 + 2 + long.width() + when.width() + 1);
                // Read or not, a post looks the same: a list with some of its lines brighter
                // than the rest is an inbox, with what's left in it to be dealt with.
                let said = head.url.as_ref().and_then(|url| self.rated.get(url));
                Line::from(vec![
                    Span::raw("  "),
                    rating(said.copied()),
                    Span::raw(fit(&head.title, room)),
                    Span::styled(format!("  {long}"), long_style),
                    Span::styled(format!(" {when}"), theme::faint()),
                ])
            }
        }
    }

    fn draw_reader(&mut self, frame: &mut Frame, area: Rect) {
        let Some(column) = self.lay_out_reader(area) else {
            return;
        };
        let Some(reader) = &self.reader else { return };
        frame.render_widget(Paragraph::new(reader.visible()), column);
        let numbers = self.numbers(
            reader.top,
            reader.cursor.0,
            reader.line_count(),
            reader.height,
            self.relative,
        );
        let gutter = numbers.first().map_or(0, Line::width) as u16;
        let beside = Rect {
            x: column.x.saturating_sub(gutter + 1),
            width: gutter,
            ..column
        };
        frame.render_widget(Paragraph::new(numbers), beside);
        if let Some(pattern) = &reader.search {
            let labels = self.finding.as_ref().map(|finding| &finding.jump);
            draw_found(frame, column, reader, pattern, labels);
        }
        if let Some(jump) = &self.jump {
            draw_jump(frame, column, reader.top, jump);
        }
        // A window over the text hides the cursor with it.
        let covered = self.help
            || self.lookup.is_some()
            || self.jump.is_some()
            || self.finding.is_some()
            || self.picker.is_some();
        if let Some((across, down)) = reader.cursor_in_window().filter(|_| !covered) {
            let across = across.min(column.width.saturating_sub(1));
            frame.set_cursor_position(Position::new(column.x + across, column.y + down));
        }
    }

    fn draw_bottom(&self, frame: &mut Frame, area: Rect) {
        let (left, cursor) = match &self.mode {
            // The : line is a window of its own, over the middle.
            Mode::Command(_) => (String::new(), false),
            Mode::Search => (format!("/{}", self.filter), true),
            Mode::Normal if self.finding.is_some() => {
                let pattern = self.finding.as_ref().map_or("", |f| &f.jump.pattern);
                (format!("/{pattern}"), true)
            }
            Mode::Normal if self.jump.is_some() => {
                let pattern = self.jump.as_ref().map_or("", |jump| &jump.pattern);
                (format!("s {pattern}"), true)
            }
            Mode::Normal if !self.status.is_empty() => (self.status.clone(), false),
            Mode::Normal => match &self.reader {
                // Where the link under the cursor goes, as a browser shows it.
                Some(reader) if matches!(reader.target(), Some(Target::Link(_))) => {
                    let Some(Target::Link(link)) = reader.target() else {
                        unreachable!("matched above")
                    };
                    (reader.link(*link).unwrap_or_default().to_string(), false)
                }
                // And how the footnote under it starts.
                Some(reader) if matches!(reader.target(), Some(Target::Note(_))) => {
                    let Some(Target::Note(note)) = reader.target() else {
                        unreachable!("matched above")
                    };
                    (reader.note_start(*note), false)
                }
                Some(reader) => (
                    format!("{} — {}", reader.feed_title, reader.post.head.title),
                    false,
                ),
                None if self.browsing.is_some() => {
                    let browsing = self.browsing.as_ref().expect("checked");
                    (format!(":browse — {}", browsing.title), false)
                }
                None if self.elsewhere.is_some() => {
                    let sites = self.elsewhere.as_ref().expect("checked").sites.len();
                    (
                        format!(":elsewhere — {sites} sites your blogs link to"),
                        false,
                    )
                }
                None if self.results.is_some() => {
                    let results = self.results.as_ref().expect("checked");
                    let found = match results.hits.len() {
                        MOST_HITS => format!("the best {MOST_HITS} posts"),
                        1 => "1 post".to_string(),
                        count => format!("{count} posts"),
                    };
                    (format!(":search {} — {found}", results.words), false)
                }
                None if !self.filter.is_empty() => (format!("/{}", self.filter), false),
                None => (String::new(), false),
            },
        };
        let right = match &self.reader {
            // The count typed so far, as Vim shows it.
            _ if self.count.is_some() => self.count.unwrap_or(0).to_string(),
            _ if self.pending > 0 => {
                format!("fetching {}/{}", self.asked - self.pending, self.asked)
            }
            Some(reader) => format!("{}%", (reader.progress() * 100.0).round() as u32),
            None => "? help".to_string(),
        };
        let room = (area.width as usize).saturating_sub(right.width() + 3);
        let style = if cursor { Style::new() } else { theme::faint() };
        let line = Line::from(vec![
            Span::raw(" "),
            Span::styled(fit(&left, room), style),
            Span::styled(format!(" {right} "), theme::faint()),
        ]);
        frame.render_widget(Paragraph::new(line), area);
        if cursor {
            let x = area.x + 1 + (left.width() as u16).min(room as u16);
            frame.set_cursor_position(Position::new(x, area.y));
        }
    }
}

/// Whether a key is done as many times as the count before it.
fn repeats(code: KeyCode, control: bool) -> bool {
    match code {
        KeyCode::Char(c) if control => "dufbeyoi".contains(c),
        KeyCode::Char(c) => "hjklwbeWBEJK{} nN".contains(c),
        other => matches!(
            other,
            KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::PageUp
                | KeyCode::PageDown
        ),
    }
}

/// The links of the page being read, as a list to go through: the words each is on and where
/// it goes.
struct Links {
    items: Vec<(String, String)>,
    cursor: usize,
    top: usize,
    /// How many links the window showed when last drawn.
    height: usize,
}

impl Links {
    fn move_to(&mut self, link: usize) {
        self.cursor = link.min(self.items.len().saturating_sub(1));
    }

    fn move_by(&mut self, by: isize) {
        self.move_to(self.cursor.saturating_add_signed(by));
    }

    /// Draws each link as two lines, its words and under them its address, with the one the
    /// cursor is on in the middle of the window when there's more than fits.
    fn draw(&mut self, frame: &mut Frame, area: Rect) {
        self.height = (area.height as usize / 2).max(1);
        self.top = self.top.min(self.cursor);
        self.top = self.top.max((self.cursor + 1).saturating_sub(self.height));
        let width = area.width.saturating_sub(2).min(OUTLINE_WIDTH) as usize;
        let mut lines: Vec<Line> = Vec::new();
        let shown = self.items.iter().enumerate().skip(self.top);
        for (index, (words, address)) in shown.take(self.height) {
            let words = match words.is_empty() {
                true => "(no words)",
                false => words.as_str(),
            };
            let mut head = Line::from(format!("{:width$}", fit(words, width)));
            let mut under = Line::styled(
                format!(
                    "  {:1$}",
                    fit(address, width.saturating_sub(2)),
                    width.saturating_sub(2)
                ),
                Style::new().fg(theme::LINK),
            );
            if index == self.cursor {
                head = head.patch_style(theme::cursor());
                under = under.patch_style(Style::new().bg(theme::SURFACE0));
            }
            lines.extend([head, under]);
        }
        let area = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(1),
            ..area
        };
        frame.render_widget(Paragraph::new(lines), area);
    }
}

/// How many sites are looked at for a feed each time the list is opened.
const CHECK_MOST: usize = 40;

/// The sites the subscribed blogs link to, most linked first.
struct Elsewhere {
    sites: Vec<Site>,
    cursor: usize,
    top: usize,
    /// How many sites the window showed when last drawn.
    height: usize,
}

impl Elsewhere {
    fn move_to(&mut self, site: usize) {
        self.cursor = site.min(self.sites.len().saturating_sub(1));
    }

    fn move_by(&mut self, by: isize) {
        self.move_to(self.cursor.saturating_add_signed(by));
    }

    /// Takes in what looking at a site for a feed found: its feed, or with none, the site
    /// goes. The cursor stays on the site it was on.
    fn checked(&mut self, host: &str, feed: Option<String>) {
        let Some(at) = self.sites.iter().position(|site| site.host == host) else {
            return;
        };
        match feed {
            Some(feed) => self.sites[at].feed = Some(feed),
            None => {
                self.sites.remove(at);
                if at < self.cursor {
                    self.cursor -= 1;
                }
                self.move_by(0);
            }
        }
    }

    /// Draws each site as two lines: its name with how much links to it, and under that the
    /// newest post that does, which is the reason it's here.
    fn draw(&mut self, frame: &mut Frame, area: Rect, now: i64) {
        self.height = (area.height as usize / 3).max(1);
        self.top = self.top.min(self.cursor);
        self.top = self.top.max((self.cursor + 1).saturating_sub(self.height));
        let width = area.width.saturating_sub(2).min(OUTLINE_WIDTH) as usize;
        let mut lines: Vec<Line> = Vec::new();
        let shown = self.sites.iter().enumerate().skip(self.top);
        for (index, site) in shown.take(self.height) {
            let plural = |count: usize, one: &str| match count {
                1 => format!("1 {one}"),
                count => format!("{count} {one}s"),
            };
            let newest = site.cites.first();
            let when = newest.map_or(String::new(), |cite| age(now, cite.published));
            let posts = match site.cites.len() {
                0 => "blogroll".to_string(),
                posts => plural(posts, "post"),
            };
            let weight = match site.blogs {
                1 => posts,
                blogs => format!("{}, {posts}", plural(blogs, "blog")),
            };
            let right = format!("  {weight} {when:>3}");
            let room = width.saturating_sub(right.width());
            let host = fit(&site.host, room);
            let pad = " ".repeat(room.saturating_sub(host.width()));
            let mut head = Line::from(vec![
                // One known to have a feed stands out from those not looked at yet.
                Span::styled(
                    format!("{host}{pad}"),
                    match site.feed {
                        Some(_) => theme::feed(),
                        None => Style::new(),
                    },
                ),
                Span::styled(right, theme::faint()),
            ]);
            let from = newest.map_or(String::new(), |cite| {
                let more = match site.cites.len() {
                    1 => String::new(),
                    count => format!(", and {} more", count - 1),
                };
                format!("  from {} — {}{more}", cite.post, cite.blog)
            });
            // A blogroll's word for it is the better reason: it was given on purpose.
            let from = site.listed.first().map_or(from, |listing| {
                let said = match (&listing.listed.note, listing.listed.title.as_str()) {
                    (Some(note), _) => format!(": {note}"),
                    (None, "") => String::new(),
                    (None, title) => format!(": {title}"),
                };
                format!("  on {}'s blogroll{said}", listing.blog)
            });
            let from = match from.width() > width {
                true => fit(&from, width),
                false => from,
            };
            let mut reason = Line::styled(from, theme::faint());
            if index == self.cursor {
                head = head.patch_style(theme::cursor());
                let pad = width.saturating_sub(reason.width());
                reason.push_span(Span::raw(" ".repeat(pad)));
                reason = reason.patch_style(Style::new().bg(theme::SURFACE0));
            }
            lines.extend([head, reason, Line::raw("")]);
        }
        if self.sites.is_empty() {
            lines.push(Line::styled("nothing yet", theme::faint()));
        }
        let area = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(1),
            ..area
        };
        frame.render_widget(Paragraph::new(lines), area);
    }
}

/// A place in what a window shows, for the cursor to go to.
#[derive(Clone, Copy)]
enum Place {
    High,
    Middle,
    Low,
}

impl Place {
    /// The line this is, in a window `height` lines tall whose first is `top`, over `lines`
    /// lines. The top and bottom are as near the edge as the cursor is let, or `count` lines
    /// in when that's further.
    fn line(self, top: usize, height: usize, lines: usize, count: usize) -> usize {
        let shown = height.min(lines.saturating_sub(top)).max(1);
        let last = top + shown - 1;
        let off = SCROLL_OFF.min(shown.saturating_sub(1) / 2);
        let within = count.saturating_sub(1);
        // At the text's own start or end there's no margin to keep.
        let from_top = if top == 0 { within } else { within.max(off) };
        let from_end = if last + 1 >= lines {
            within
        } else {
            within.max(off)
        };
        match self {
            Place::High => (top + from_top).min(last),
            Place::Middle => top + (shown - 1) / 2,
            Place::Low => last.saturating_sub(from_end).max(top),
        }
    }
}

/// How many columns a list's numbers take.
const LIST_GUTTER: u16 = 4;

/// The numbers beside a list: how far each item is from the cursor's, which has its own place
/// in the list instead, at the left. `per` is how many lines an item takes.
fn list_numbers(
    top: usize,
    cursor: usize,
    items: usize,
    height: usize,
    per: usize,
) -> Vec<Line<'static>> {
    let width = LIST_GUTTER as usize - 1;
    let mut lines = Vec::new();
    for item in top..items.min(top + height) {
        lines.push(if item == cursor {
            let here = Style::new().fg(theme::LAVENDER);
            Line::styled(format!("{:<width$}", item + 1), here)
        } else {
            Line::styled(format!("{:>width$}", item.abs_diff(cursor)), theme::read())
        });
        lines.extend((1..per).map(|_| Line::default()));
    }
    lines
}

/// What choosing a line of the list to choose from does.
#[derive(Clone)]
enum Pick {
    /// Look through a feed, by the name it has here if it has one, and its address.
    Browse(Option<String>, String),
    /// Open the list of blogs to choose one from.
    Blogs,
    /// Fetch the queue.
    Queue,
    /// List the sites the subscribed blogs link to.
    Elsewhere,
}

/// A source being looked through: what its feed has now, each a link to someone's page.
/// Nothing of it is kept.
struct Browsing {
    title: String,
    /// What was asked for, to fetch it again.
    input: String,
    items: Vec<NewPost>,
    /// The ones opened since it was fetched, which are dimmed.
    seen: HashSet<usize>,
    cursor: usize,
    top: usize,
    /// How many lines the window showed when last drawn.
    height: usize,
    /// What was being read when the list was asked for.
    held: Option<Held>,
}

/// A page put by while a list is looked through, with the pages back and forward from it.
struct Held {
    reader: Reader,
    back: Vec<Reader>,
    forward: Vec<Reader>,
}

impl Browsing {
    fn move_to(&mut self, item: usize) {
        self.cursor = item.min(self.items.len().saturating_sub(1));
    }

    fn move_by(&mut self, by: isize) {
        self.move_to(self.cursor.saturating_add_signed(by));
    }

    /// Draws a line for each link: its title, and the site it's on and its age at the right.
    fn draw(&mut self, frame: &mut Frame, area: Rect, now: i64, rated: &HashMap<String, bool>) {
        self.height = (area.height as usize).max(1);
        let off = SCROLL_OFF.min(self.height.saturating_sub(1) / 2);
        self.top = self.top.min(self.cursor.saturating_sub(off));
        self.top = self
            .top
            .max((self.cursor + off + 1).saturating_sub(self.height));
        let width = area.width.saturating_sub(2).min(OUTLINE_WIDTH) as usize;
        let mut lines: Vec<Line> = Vec::new();
        let shown = self.items.iter().enumerate().skip(self.top);
        for (index, item) in shown.take(self.height) {
            let site = item.url.as_deref().map(host_of).unwrap_or_default();
            let when = item.published.map_or(String::new(), |at| age(now, at));
            let right = format!("  {site} {when:>3}");
            let said = item.url.as_ref().and_then(|url| rated.get(url)).copied();
            let room = width.saturating_sub(right.width() + 1);
            // One that wasn't liked is as good as seen.
            let title = match self.seen.contains(&index) || said == Some(false) {
                true => theme::read(),
                false => Style::new(),
            };
            // Padded by what it takes on screen: a wide letter is two columns.
            let shown = fit(&item.title, room);
            let pad = " ".repeat(room.saturating_sub(shown.width()));
            let mut line = Line::from(vec![
                rating(said),
                Span::styled(format!("{shown}{pad}"), title),
                Span::styled(right, theme::faint()),
            ]);
            if index == self.cursor {
                line = line.patch_style(theme::cursor());
            }
            lines.push(line);
        }
        if self.items.is_empty() {
            lines.push(Line::styled("  nothing there now", theme::faint()));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }
}

/// The mark before a link that was rated, two columns wide, or the two left empty.
fn rating(said: Option<bool>) -> Span<'static> {
    match said {
        Some(true) => Span::styled("+ ", Style::new().fg(theme::GREEN)),
        Some(false) => Span::styled("- ", Style::new().fg(theme::RED)),
        None => Span::raw("  "),
    }
}

/// What a search of every post found, and where in the list the cursor is.
struct Results {
    words: String,
    hits: Vec<Hit>,
    cursor: usize,
    top: usize,
    /// How many hits the window showed when last drawn.
    height: usize,
}

impl Results {
    fn move_to(&mut self, hit: usize) {
        self.cursor = hit.min(self.hits.len().saturating_sub(1));
    }

    fn move_by(&mut self, by: isize) {
        self.move_to(self.cursor.saturating_add_signed(by));
    }

    /// Draws the hits, each as two lines: whose post it is and its title, and under them the
    /// words around the match, with what matched lit.
    fn draw(&mut self, frame: &mut Frame, area: Rect, now: i64) {
        self.height = (area.height as usize / 3).max(1);
        self.top = self.top.min(self.cursor);
        self.top = self.top.max((self.cursor + 1).saturating_sub(self.height));
        let width = area.width.saturating_sub(2).min(OUTLINE_WIDTH) as usize;
        let mut lines: Vec<Line> = Vec::new();
        for (index, hit) in self
            .hits
            .iter()
            .enumerate()
            .skip(self.top)
            .take(self.height)
        {
            let when = age(now, hit.head.published);
            let blog = format!("{}  ", hit.feed_title);
            let room = width.saturating_sub(blog.width() + when.width() + 1);
            let title = match hit.head.read {
                true => theme::read(),
                false => Style::new(),
            };
            let mut head = Line::from(vec![
                Span::styled(blog, theme::feed()),
                Span::styled(format!("{:room$}", fit(&hit.head.title, room)), title),
                Span::styled(format!(" {when}"), theme::faint()),
            ]);
            // The snippet, cut to the line, with the matched words between their marks lit.
            let mut snippet = vec![Span::raw("  ")];
            let mut left = width.saturating_sub(2);
            for (at, piece) in hit.snippet.split(['\u{1}', '\u{2}']).enumerate() {
                // Cut only when it's too long: `fit` would fill the line out with spaces.
                let piece = match piece.width() > left {
                    true => fit(piece, left),
                    false => piece.to_string(),
                };
                left = left.saturating_sub(piece.width());
                let style = match at % 2 {
                    1 => Style::new().fg(theme::TEXT).bg(theme::FOUND),
                    _ => theme::faint(),
                };
                snippet.push(Span::styled(piece, style));
            }
            let mut snippet = Line::from(snippet);
            if index == self.cursor {
                head = head.patch_style(theme::cursor());
                let pad = width.saturating_sub(snippet.width());
                snippet.push_span(Span::raw(" ".repeat(pad)));
                snippet = snippet.patch_style(Style::new().bg(theme::SURFACE0));
            }
            lines.extend([head, snippet, Line::raw("")]);
        }
        let area = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(1),
            ..area
        };
        frame.render_widget(Paragraph::new(lines), area);
    }
}

/// A search of the post while it's typed: the letters beside what's in sight, and where to go
/// back to if it's given up.
struct Finding {
    jump: Jump,
    origin: (usize, usize),
    top: usize,
    /// What was searched for before, which comes back if this is given up.
    before: Option<String>,
}

/// Lights the places in the window that the search found, the one under the cursor most, and
/// while the search is typed puts a letter beside each.
fn draw_found(
    frame: &mut Frame,
    column: Rect,
    reader: &Reader,
    pattern: &str,
    labels: Option<&Jump>,
) {
    let buffer = frame.buffer_mut();
    let label = Style::new()
        .fg(theme::BASE)
        .bg(theme::GREEN)
        .add_modifier(Modifier::BOLD);
    for found in reader.find(pattern) {
        let y = column.y + (found.line - reader.top) as u16;
        let here = (found.line, found.start) == reader.cursor;
        let style = match here {
            true => Style::new().fg(theme::MANTLE).bg(theme::SKY),
            false => Style::new().bg(theme::FOUND),
        };
        for across in found.start..found.after.min(column.width as usize) {
            buffer[(column.x + across as u16, y)].set_style(style);
        }
        let letter = labels.and_then(|jump| {
            let given = jump.found.iter().find(|(given, _)| *given == found);
            given.and_then(|&(_, letter)| letter)
        });
        if let Some(letter) = letter
            && found.after < column.width as usize
        {
            buffer[(column.x + found.after as u16, y)]
                .set_char(letter)
                .set_style(label);
        }
    }
}

/// Draws a jump over the text: everything dimmed, what matches bright, and beside each match
/// the letter that goes to it, over the character after.
fn draw_jump(frame: &mut Frame, column: Rect, top: usize, jump: &Jump) {
    let buffer = frame.buffer_mut();
    for position in column.positions() {
        let cell = &mut buffer[position];
        // A picture's characters carry its number as their colour, and keep it.
        if !cell.symbol().starts_with('\u{10EEEE}') {
            cell.set_style(theme::read());
        }
    }
    let label = Style::new()
        .fg(theme::BASE)
        .bg(theme::GREEN)
        .add_modifier(Modifier::BOLD);
    for (found, letter) in &jump.found {
        let Some(row) = found
            .line
            .checked_sub(top)
            .filter(|row| *row < column.height as usize)
        else {
            continue;
        };
        let y = column.y + row as u16;
        for across in found.start..found.after.min(column.width as usize) {
            buffer[(column.x + across as u16, y)].set_style(Style::new().fg(theme::LAVENDER));
        }
        if let Some(letter) = letter
            && found.after < column.width as usize
        {
            buffer[(column.x + found.after as u16, y)]
                .set_char(*letter)
                .set_style(label);
        }
    }
}

/// A word's entry in the dictionary, in a window over the text.
struct Lookup {
    word: String,
    parts: Vec<Part>,
    /// A footnote, when that's what the window is for and not a word.
    note: Option<Doc>,
    /// Where the footnote's links go, in the order they're numbered under it.
    links: Vec<String>,
    /// The line the footnote is cited on and the column after its mark, to find the next from.
    note_at: Option<(usize, usize)>,
    top: usize,
    /// How many lines the window showed when last drawn.
    height: usize,
}

impl Lookup {
    fn new(word: String, parts: Vec<Part>) -> Self {
        Self {
            word,
            parts,
            note: None,
            links: Vec::new(),
            note_at: None,
            top: 0,
            height: 0,
        }
    }

    fn note(number: usize, doc: Doc, at: (usize, usize)) -> Self {
        let mut links: Vec<String> = Vec::new();
        for mark in lay_out(&doc, ENTRY_WIDTH, &Pictures::new()).marks {
            if let Target::Link(link) = mark.target
                && let Some(url) = doc.links.get(link)
                && !links.contains(url)
            {
                links.push(url.clone());
            }
        }
        Self {
            note: Some(doc),
            links,
            note_at: Some(at),
            ..Self::new(format!("note {}", number + 1), Vec::new())
        }
    }

    /// The entry as lines of a width: senses hung from their numbers, the senses under them
    /// from a dot, and a gap before each part of speech and section.
    fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let accent = Style::new().fg(theme::ACCENT);
        if let Some(note) = &self.note {
            // The note's text, and under it where its links go, numbered to be followed.
            let mut lines = lay_out(note, width, &Pictures::new()).lines;
            if !self.links.is_empty() {
                lines.push(Line::raw(""));
            }
            for (number, url) in self.links.iter().enumerate().take(9) {
                lines.push(Line::from(vec![
                    Span::styled(format!("{} ", number + 1), accent),
                    Span::styled(fit(url, width.saturating_sub(2)), theme::faint()),
                ]));
            }
            return lines;
        }
        let mut lines: Vec<Line> = Vec::new();
        for part in &self.parts {
            let text = part.text.as_str();
            let (marker, text, style, mark_style) = match part.kind {
                Kind::Head => (String::new(), text, theme::bold(), accent),
                Kind::Sense => {
                    let (number, text) = text.split_once(' ').unwrap_or(("", text));
                    (format!("{number:>2} "), text, Style::new(), accent)
                }
                Kind::Sub => ("   • ".to_string(), text, Style::new(), theme::faint()),
                Kind::Title => (String::new(), text, accent, accent),
                Kind::Plain => ("   ".to_string(), text, Style::new(), accent),
            };
            if matches!(part.kind, Kind::Head | Kind::Title) && !lines.is_empty() {
                lines.push(Line::raw(""));
            }
            let indent = marker.width();
            let inline = Inline {
                text: text.to_string(),
                style: Default::default(),
                link: None,
                note: None,
            };
            let rows = wrap(&[inline], width.saturating_sub(indent).max(8), style);
            for (row, mut spans) in rows.into_iter().enumerate() {
                let lead = match row {
                    0 => Span::styled(marker.clone(), mark_style),
                    _ => Span::raw(" ".repeat(indent)),
                };
                spans.insert(0, lead);
                lines.push(Line::from(spans));
            }
        }
        lines
    }

    /// Draws the window under the cursor's line where there's room, over it where there's
    /// that, and in the middle otherwise: by what it's about, and not on top of it.
    fn draw(&mut self, frame: &mut Frame, area: Rect, row: Option<u16>) {
        // The frame and a column of padding on each side.
        let width = (ENTRY_WIDTH as u16 + 4).min(area.width);
        let lines = self.lines(width.saturating_sub(4) as usize);
        let height = (lines.len() as u16 + 2).min(area.height.saturating_sub(2).max(3));
        self.height = (height as usize).saturating_sub(2);
        self.top = self.top.min(lines.len().saturating_sub(self.height));
        let window = Rect {
            x: area.x + area.width.saturating_sub(width) / 2,
            y: area.y
                + match row {
                    Some(row) if row + 1 + height <= area.height => row + 1,
                    Some(row) if row >= height => row - height,
                    _ => area.height.saturating_sub(height) / 2,
                },
            width,
            height: height.min(area.height),
        };
        frame.render_widget(Clear, window);
        let frame_style = Style::new().fg(theme::TEXT).bg(theme::MANTLE);
        let mut block = Block::bordered()
            .title(format!(" {} ", self.word))
            .padding(Padding::horizontal(1))
            .style(frame_style);
        if lines.len() > self.height {
            let shown = (self.top + self.height) * 100 / lines.len();
            let more = Line::styled(format!(" j k · {shown}% "), theme::faint()).right_aligned();
            block = block.title_bottom(more);
        }
        let shown: Vec<Line> = lines.into_iter().skip(self.top).take(self.height).collect();
        frame.render_widget(Paragraph::new(shown).block(block), window);
    }
}

fn draw_help(frame: &mut Frame, area: Rect) {
    let keys = HELP.iter().map(|(keys, _)| keys.width()).max().unwrap_or(0);
    let lines: Vec<Line> = HELP
        .iter()
        .map(|(key, what)| {
            Line::from(vec![
                Span::styled(format!(" {key:keys$}  "), Style::new().fg(theme::ACCENT)),
                Span::raw(format!("{what} ")),
            ])
        })
        .collect();
    let width = (lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2).min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let window = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, window);
    let frame_style = Style::new().fg(theme::TEXT).bg(theme::MANTLE);
    let block = Block::bordered().title(" keys ").style(frame_style);
    frame.render_widget(Paragraph::new(lines).block(block), window);
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use vr_core::fetch::NewPost;

    use super::*;

    const NOW: i64 = 1_700_000_000;

    fn post(guid: &str, title: &str, days_ago: i64, html: &str) -> NewPost {
        NewPost {
            guid: guid.into(),
            url: Some(format!("https://example.com/{guid}")),
            title: title.into(),
            author: None,
            published: Some(NOW - days_ago * DAY),
            html: html.into(),
        }
    }

    /// Two subscriptions: Quiet with one post from yesterday, Busy with five older ones.
    fn app() -> App {
        let mut store = Store::in_memory().unwrap();
        let busy = Fetched {
            title: Some("Busy".into()),
            posts: (1..=5)
                .map(|n| post(&format!("b{n}"), &format!("Busy {n}"), n + 2, "<p>x</p>"))
                .collect(),
            ..Default::default()
        };
        let long: String = (0..200).map(|n| format!("<p>Paragraph {n}</p>")).collect();
        let quiet = Fetched {
            title: Some("Quiet".into()),
            posts: vec![post("q1", "Quiet thoughts", 1, &long)],
            ..Default::default()
        };
        subscribe(&mut store, "https://busy.example/feed", &busy, None).unwrap();
        let entry = Entry {
            url: "quiet.example".into(),
            title: None,
            full_text: None,
            level: Level::Normal,
            trial: false,
        };
        subscribe(
            &mut store,
            "https://quiet.example/feed",
            &quiet,
            Some(&entry),
        )
        .unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        app.set_now(NOW);
        app
    }

    fn screen(app: &mut App) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                let row: String = (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect();
                row.trim_end().to_string()
            })
            .collect()
    }

    fn keys(app: &mut App, text: &str) {
        for character in text.chars() {
            let code = match character {
                '\n' => KeyCode::Enter,
                '\x1b' => KeyCode::Esc,
                '\x7f' => KeyCode::Backspace,
                '\t' => KeyCode::Tab,
                other => KeyCode::Char(other),
            };
            app.key(KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
        }
    }

    #[test]
    fn the_outline_is_newest_blog_first_with_its_latest_posts() {
        let mut app = app();
        let screen = screen(&mut app);
        assert_eq!(
            &screen[..6],
            [
                // Numbered from the cursor, whose own line has its place in the outline.
                " 1   ▾ Quiet                         1d",
                "   1     Quiet thoughts       2 min  1d",
                "   2 ▾ Busy                          3d",
                "   3     Busy 1                      3d",
                "   4     Busy 2                      4d",
                "   5     Busy 3                      5d",
            ]
        );
        assert_eq!(screen[6], "");
    }

    #[test]
    fn folds() {
        let mut app = app();
        keys(&mut app, "Jl");
        assert_eq!(
            app.rows.len(),
            2 + 1 + 5,
            "l on a subscription shows all its posts"
        );
        // h shuts it a level at a time: to its latest posts, then to its name alone. l opens
        // it the same way.
        keys(&mut app, "h");
        assert_eq!(app.rows.len(), 2 + 1 + 3);
        keys(&mut app, "h");
        assert_eq!(app.rows.len(), 2 + 1);
        keys(&mut app, "hl");
        assert_eq!(app.rows.len(), 2 + 1 + 3);
        keys(&mut app, "l");
        assert_eq!(app.rows.len(), 2 + 1 + 5);
        // A blog with one post has one level to shut.
        keys(&mut app, "ggh");
        assert_eq!(app.rows.len(), 2 + 5);
        keys(&mut app, "lJ");
        // From a post too: l and h are for its blog, and neither reads it.
        keys(&mut app, "jh");
        assert!(app.reader.is_none());
        assert_eq!((app.rows.len(), app.cursor), (2 + 1 + 3, 3));
        keys(&mut app, "l");
        assert!(app.reader.is_none());
        assert_eq!((app.rows.len(), app.cursor), (2 + 1 + 5, 3));
        keys(&mut app, "k");
        keys(&mut app, "jjzc");
        assert_eq!(app.rows, [Row::Feed(0), Row::Post(0, 0), Row::Feed(1)]);
        assert_eq!(
            app.cursor, 2,
            "closing from a post leaves the cursor on its subscription"
        );
        keys(&mut app, "zM");
        assert_eq!(app.rows, [Row::Feed(0), Row::Feed(1)]);
        assert_eq!(app.cursor, 1);
        keys(&mut app, "zRgg");
        assert_eq!((app.rows.len(), app.cursor), (6, 0));
        keys(&mut app, "G");
        assert_eq!(app.cursor, 5);
    }

    #[test]
    fn search_narrows_the_outline_to_what_matches() {
        let mut app = app();
        keys(&mut app, "/busy 5\n");
        assert_eq!(app.rows, [Row::Feed(1), Row::Post(1, 4)]);
        keys(&mut app, "\x1b");
        assert_eq!(app.rows.len(), 6);
        keys(&mut app, "/QUIE\n");
        assert_eq!(app.rows, [Row::Feed(0), Row::Post(0, 0)]);
        keys(&mut app, "/bsy\n");
        assert!(
            app.rows.is_empty(),
            "letters scattered through a title don't match"
        );
    }

    #[test]
    fn reading_marks_the_post_and_remembers_the_place() {
        let mut app = app();
        keys(&mut app, "j\n");
        let first = screen(&mut app);
        assert_eq!(first[0].trim(), "Quiet thoughts");
        assert!(first[1].contains("Quiet · "), "{first:?}");
        assert_eq!(first[3].trim(), "Paragraph 0");
        keys(&mut app, "  jq");
        assert!(app.reader.is_none());
        // Left part-way, it's on the shelf, which is now the outline's first line. The
        // cursor is still on it under its blog.
        assert_eq!(app.feeds[0].feed.title, "Shelf");
        let id = app.feeds[1].posts[0].id;
        assert_eq!(app.feeds[0].posts[0].id, id);
        assert!(app.feeds[1].posts[0].read);
        assert_eq!(app.rows[app.cursor], Row::Post(1, 0));
        assert!(app.store.post(id).unwrap().unwrap().position > 0.0);

        keys(&mut app, "\n");
        let again = screen(&mut app);
        assert_eq!(
            again[3].trim(),
            "Paragraph 4",
            "back where it was left: {again:?}"
        );
        let reader = app.reader.as_ref().unwrap();
        assert_eq!(
            reader.cursor_in_window(),
            Some((0, 3)),
            "with the cursor on the line"
        );
        keys(&mut app, "m");
        assert!(
            !app.feeds[1].posts[0].read,
            "m in a post marks it not read and leaves"
        );
    }

    #[test]
    fn the_next_post_in_the_blog() {
        let mut app = app();
        keys(&mut app, "Jj\n]b");
        assert_eq!(app.reader.as_ref().unwrap().post.head.title, "Busy 2");
        keys(&mut app, "[b[b");
        assert_eq!(app.reader.as_ref().unwrap().post.head.title, "Busy 1");
        assert_eq!(app.status, "the newest post");
        keys(&mut app, "q");
        assert_eq!(app.rows[app.cursor], Row::Post(1, 0));
    }

    #[test]
    fn unsubscribing_and_unknown_commands() {
        let mut app = app();
        keys(&mut app, ":nonsense\n");
        assert_eq!(app.status, "not a command: nonsense");
        keys(&mut app, ":unsubscribe\n");
        assert_eq!(app.status, "unsubscribed from Quiet");
        assert_eq!(app.feeds.len(), 1);
        // In the outline q alone doesn't leave, and :q does.
        keys(&mut app, "q");
        assert!(!app.quit);
        assert_eq!(app.status, ":q to quit");
        keys(&mut app, ":q\n");
        assert!(app.quit);
    }

    #[test]
    fn subscriptions_are_fetched_again_half_an_hour_after_the_last_time() {
        let mut app = app();
        let asked = app.refreshed;
        assert!(!app.refresh_due(asked + REFRESH_EVERY - 1));
        assert!(app.refresh_due(asked + REFRESH_EVERY));
        // Not on top of a fetch that's still under way.
        app.pending = 1;
        assert!(!app.refresh_due(asked + REFRESH_EVERY));
    }

    #[test]
    fn feeds_toml_follows_the_subscriptions() {
        let folder = std::env::temp_dir().join(format!("vimreader-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let file = FeedsFile::new(folder.join("feeds.toml"));
        std::fs::create_dir_all(&folder).unwrap();
        let text = "# mine\n\n[[feed]]\nurl = \"quiet.example\"\ntitle = \"Hush\"\n\n[[feed]]\nurl = \"https://busy.example/feed\"\n";
        std::fs::write(file.path(), text).unwrap();

        let mut app = app().with_feeds_file(file.clone());
        // Both are subscribed to already, one by its site's address and one by its feed's.
        assert!(not_subscribed(&app.store, &file).unwrap().is_empty());
        app.sync().unwrap();
        assert_eq!(app.status, "feeds.toml: nothing new to subscribe to");
        assert_eq!(
            app.feeds[0].feed.title, "Hush",
            "the file's title is the one shown"
        );

        keys(&mut app, ":unsubscribe\n");
        assert_eq!(app.status, "unsubscribed from Hush");
        let left = std::fs::read_to_string(file.path()).unwrap();
        assert_eq!(
            left,
            "# mine\n\n[[feed]]\nurl = \"https://busy.example/feed\"\n"
        );

        std::fs::write(
            file.path(),
            format!("{left}\n[[feed]]\nurl = \"new.example\"\n"),
        )
        .unwrap();
        let missing = not_subscribed(&app.store, &file).unwrap();
        assert_eq!(
            missing,
            [Entry {
                url: "new.example".into(),
                title: None,
                full_text: None,
                level: Level::Normal,
                trial: false,
            }]
        );
    }

    #[test]
    fn a_post_from_a_feed_of_summaries_takes_its_article_from_its_page() {
        let mut store = Store::in_memory().unwrap();
        let fetched = Fetched {
            title: Some("Teasers".into()),
            posts: vec![post("t1", "A teaser", 1, "<p>Only a summary.</p>")],
            ..Default::default()
        };
        subscribe(&mut store, "https://teasers.example/feed", &fetched, None).unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        keys(&mut app, "j\n");
        let id = app.feeds[0].posts[0].id;
        assert!(
            app.fetching.contains(&id),
            "its page is asked for on opening"
        );
        assert_eq!(app.status, "fetching the full text");
        assert!(
            screen(&mut app)
                .iter()
                .any(|line| line.contains("Only a summary."))
        );

        // The page comes back, as the fetching thread would send it.
        let article = vr_core::fetch::Article {
            title: "A teaser, in full".into(),
            html: "<p>The whole article.</p>".into(),
        };
        app.jobs
            .done_sender()
            .send(Done::Article {
                post_id: id,
                result: Ok(article),
            })
            .unwrap();
        while app.fetching.contains(&id) {
            app.tick().unwrap();
        }
        assert!(
            screen(&mut app)
                .iter()
                .any(|line| line.contains("The whole article."))
        );
        keys(&mut app, "f");
        assert!(
            screen(&mut app)
                .iter()
                .any(|line| line.contains("Only a summary."))
        );
        keys(&mut app, "fq");
        assert!(
            app.store.post(id).unwrap().unwrap().full_html.is_some(),
            "kept for next time"
        );
        keys(&mut app, "\n");
        assert!(
            screen(&mut app)
                .iter()
                .any(|line| line.contains("The whole article."))
        );
    }

    #[test]
    fn a_picture_is_sent_then_shown_and_forgotten_on_leaving() {
        let mut store = Store::in_memory().unwrap();
        let filler: String = (0..40).map(|n| format!("<p>Paragraph {n}</p>")).collect();
        let html =
            format!("<p>Before</p><img src='https://a.example/p.png' alt='A chart'>{filler}");
        let fetched = Fetched {
            title: Some("Charts".into()),
            posts: vec![post("c1", "A post with a chart", 1, &html)],
            ..Default::default()
        };
        subscribe(&mut store, "https://charts.example/feed", &fetched, None).unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        app.set_cell((10, 20));
        keys(&mut app, "j\n");
        assert!(
            screen(&mut app)
                .iter()
                .any(|line| line.contains("▣ A chart"))
        );
        assert!(app.take_graphics().is_empty());

        // Scrolled down a little, the picture arrives above the window's top.
        keys(&mut app, "jjjjjjjjjjjjjj");
        let top = screen(&mut app)[0].clone();
        let id = app.feeds[0].posts[0].id;
        let picture = graphics::Picture {
            png: vec![1, 2, 3],
            width: 100,
            height: 60,
        };
        let done = Done::Picture {
            post_id: id,
            src: "https://a.example/p.png".into(),
            result: Ok(picture),
        };
        app.jobs.done_sender().send(done).unwrap();
        app.tick().unwrap();
        app.prepare(Rect::new(0, 0, 40, 12));
        let sent = String::from_utf8(app.take_graphics()).unwrap();
        assert!(
            sent.starts_with("\x1b_Ga=T,U=1,f=100,i=1,c=20,r=6,q=2,m=0;"),
            "{sent:?}"
        );
        assert_eq!(
            screen(&mut app)[0],
            top,
            "the text being read stays where it was"
        );
        assert!(app.take_graphics().is_empty(), "sent once");

        keys(&mut app, "gg");
        let shown = screen(&mut app);
        assert!(shown.iter().all(|line| !line.contains("▣")));
        assert_eq!(
            shown
                .iter()
                .filter(|line| line.contains('\u{10EEEE}'))
                .count(),
            6
        );

        keys(&mut app, "q");
        assert_eq!(app.take_graphics(), b"\x1b_Ga=d,d=I,i=1,q=2;\x1b\\");
    }

    fn ctrl(app: &mut App, key: char) {
        app.key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::CONTROL))
            .unwrap();
    }

    /// A post with two links, and the app reading it.
    fn reading_links() -> App {
        let mut store = Store::in_memory().unwrap();
        let html = "<p>See <a href='https://one.example/a'>the first one</a> and \
                    <a href='/second'>another</a>, then stop.</p><p>Nothing here.</p>";
        let fetched = Fetched {
            title: Some("Linker".into()),
            posts: vec![post("l1", "Links", 1, html)],
            ..Default::default()
        };
        subscribe(&mut store, "https://linker.example/feed", &fetched, None).unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        keys(&mut app, "j\n");
        screen(&mut app);
        app
    }

    #[test]
    fn the_cursor_moves_as_in_vim() {
        let mut app = reading_links();
        let at = |app: &App| app.reader.as_ref().unwrap().cursor;
        // The title, whose it is, a blank line, then the text.
        keys(&mut app, "jjj");
        assert_eq!(at(&app), (3, 0));
        keys(&mut app, "w");
        assert_eq!(at(&app), (3, 4), "the next word");
        keys(&mut app, "e");
        assert_eq!(at(&app), (3, 6), "its end");
        keys(&mut app, "b0$");
        assert_eq!(at(&app).1, 34, "the line's last character");
        keys(&mut app, "j");
        assert_eq!(at(&app), (4, 4), "the next line's end, as it's shorter");
        keys(&mut app, "k^lh");
        assert_eq!(at(&app), (3, 0));
        keys(&mut app, "}");
        assert_eq!(at(&app), (5, 0), "the gap after the block");
        keys(&mut app, "G");
        assert_eq!(at(&app), (6, 0));
        keys(&mut app, "gg");
        assert_eq!(at(&app), (0, 0));
    }

    #[test]
    fn a_link_is_reached_followed_and_come_back_from() {
        let mut app = reading_links();
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.reader.as_ref().unwrap().cursor, (3, 4));
        let bottom = screen(&mut app).pop().unwrap();
        assert!(bottom.contains("https://one.example/a"), "{bottom}");
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        let bottom = screen(&mut app).pop().unwrap();
        assert!(
            bottom.contains("https://example.com/second"),
            "from the post's address: {bottom}"
        );
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.status, "no link after this");
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.reader.as_ref().unwrap().cursor, (3, 4));

        keys(&mut app, "\n");
        assert_eq!(app.status, "fetching https://one.example/a");
        assert!(
            screen(&mut app)
                .iter()
                .any(|line| line.contains("Fetching the page"))
        );
        let article = vr_core::fetch::Article {
            title: "The first one".into(),
            html: "<p>What the link led to.</p>".into(),
        };
        let done = Done::Article {
            post_id: -1,
            result: Ok(article),
        };
        app.jobs.done_sender().send(done).unwrap();
        app.tick().unwrap();
        let page = screen(&mut app);
        assert_eq!(page[0].trim(), "The first one");
        assert!(
            page.iter()
                .any(|line| line.contains("What the link led to."))
        );

        ctrl(&mut app, 'o');
        assert_eq!(app.reader.as_ref().unwrap().post.head.title, "Links");
        assert_eq!(
            app.reader.as_ref().unwrap().cursor,
            (3, 4),
            "where it was left"
        );
        ctrl(&mut app, 'i');
        assert_eq!(
            app.reader.as_ref().unwrap().post.head.title,
            "The first one"
        );
        keys(&mut app, "q");
        assert_eq!(app.reader.as_ref().unwrap().post.head.title, "Links");
        keys(&mut app, "q");
        assert!(app.reader.is_none() && app.forward.is_empty());
        assert_eq!(app.rows[app.cursor], Row::Post(0, 0));
    }

    #[test]
    fn the_word_under_the_cursor_is_looked_up() {
        let mut app = reading_links();
        let word = |app: &App| app.reader.as_ref().unwrap().word();
        // On "See", then on "another," with its comma, then on the space after it.
        keys(&mut app, "jjj");
        assert_eq!(word(&app).as_deref(), Some("See"));
        keys(&mut app, "wwwwwl");
        assert_eq!(word(&app).as_deref(), Some("another"));
        keys(&mut app, "el");
        assert_eq!(word(&app), None);

        // What Wiktionary answers is shown if the word is still the one wanted.
        let parts = vec![
            Part {
                kind: Kind::Head,
                text: "another | determiner".into(),
            },
            Part {
                kind: Kind::Sense,
                text: "1 one more, in addition to a former number".into(),
            },
        ];
        let answer = |word: &str| Done::Defined {
            word: word.into(),
            result: Ok(parts.clone()),
        };
        app.jobs.done_sender().send(answer("another")).unwrap();
        app.tick().unwrap();
        assert!(app.lookup.is_none(), "nobody asked");
        app.asking = Some("another".into());
        app.jobs.done_sender().send(answer("another")).unwrap();
        app.tick().unwrap();
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("┌ another ─"), "{shown}");
        assert!(
            shown.contains("│  1 one more, in addition to a former"),
            "{shown}"
        );
        keys(&mut app, "j");
        assert!(app.lookup.is_some(), "j scrolls the window");
        keys(&mut app, "q");
        assert!(
            app.lookup.is_none() && app.reader.is_some(),
            "q puts it away, and no more"
        );
    }

    #[test]
    fn a_count_repeats_a_key_or_names_a_line() {
        let mut app = reading_links();
        let at = |app: &App| app.reader.as_ref().unwrap().cursor;
        keys(&mut app, "3j");
        assert_eq!(at(&app), (3, 0));
        keys(&mut app, "2w");
        assert_eq!(at(&app), (3, 8));
        keys(&mut app, "1");
        assert!(screen(&mut app).pop().unwrap().trim_end().ends_with(" 1"));
        keys(&mut app, "0l");
        assert_eq!(at(&app), (3, 18), "ten to the right; 0 was a digit");
        keys(&mut app, "0");
        assert_eq!(at(&app), (3, 0), "and alone it's the line's start");
        keys(&mut app, "2G");
        assert_eq!(at(&app), (1, 0));
        keys(&mut app, "6gg");
        assert_eq!(at(&app), (5, 0));
        keys(&mut app, "9");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert!(app.reader.is_some(), "Esc drops the count and nothing else");
        keys(&mut app, "k");
        assert_eq!(at(&app), (4, 0));

        keys(&mut app, "q5k");
        assert_eq!(app.cursor, 0, "in the outline too");
    }

    #[test]
    fn s_jumps_to_what_is_typed_by_the_letter_beside_it() {
        let mut app = reading_links();
        let at = |app: &App| app.reader.as_ref().unwrap().cursor;
        keys(&mut app, "sth");
        // "the first", "another", "then", and "Nothing" on the last line, the nearest first.
        let jump = app.jump.as_ref().unwrap();
        let found: Vec<(usize, usize)> =
            jump.found.iter().map(|(m, _)| (m.line, m.start)).collect();
        assert_eq!(found, [(3, 4), (3, 25), (3, 31), (6, 2)]);
        let letter = jump.found[2].1.unwrap();
        let shown = screen(&mut app);
        assert!(shown.last().unwrap().starts_with(" s th"), "{shown:?}");
        assert!(shown[3].contains(&format!("th{letter}n")), "{shown:?}");
        keys(&mut app, &letter.to_string());
        assert!(app.jump.is_none());
        assert_eq!(at(&app), (3, 31));

        keys(&mut app, "sno\n");
        assert_eq!(at(&app), (3, 23), "Enter is the nearest: another");
        keys(&mut app, "sz");
        assert!(app.jump.is_none());
        assert_eq!(app.status, "nothing in sight has “z”");
    }

    #[test]
    fn z_moves_the_window_about_the_cursor_s_line() {
        let mut store = Store::in_memory().unwrap();
        let html: String = (1..=40).map(|n| format!("<p>Paragraph {n}</p>")).collect();
        let fetched = Fetched {
            title: Some("Long".into()),
            posts: vec![post("p", "A long post", 1, &html)],
            ..Default::default()
        };
        subscribe(&mut store, "https://long.example/feed", &fetched, None).unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        keys(&mut app, "j\n");
        let height = screen(&mut app).len() - 1;
        let top = |app: &App| app.reader.as_ref().unwrap().top;
        // Paragraph 10 is on line 21, counting from none.
        keys(&mut app, "22G");
        screen(&mut app);
        keys(&mut app, "zt");
        assert_eq!(top(&app), 21 - SCROLL_OFF);
        assert_eq!(screen(&mut app)[SCROLL_OFF].trim(), "Paragraph 10");
        keys(&mut app, "zz");
        assert_eq!(top(&app), 21 - height / 2);
        keys(&mut app, "zb");
        assert_eq!(top(&app), 21 + SCROLL_OFF + 1 - height);
        assert_eq!(
            app.reader.as_ref().unwrap().cursor.0,
            21,
            "the cursor stays on its line"
        );

        // At the end, zt still brings the last line up, with nothing under it.
        keys(&mut app, "Gzt");
        let shown = screen(&mut app);
        assert_eq!(shown[SCROLL_OFF].trim(), "Paragraph 40");
        assert_eq!(shown[SCROLL_OFF + 1].trim(), "");
    }

    #[test]
    fn set_numbers_the_lines_and_remembers() {
        let mut app = reading_links();
        keys(&mut app, ":set nu rnu\n3j");
        let shown = screen(&mut app);
        let numbers: Vec<String> = shown[..5]
            .iter()
            .map(|line| {
                line.chars()
                    .take(3)
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect();
        // Far from the cursor's line, which has its own number at the left.
        assert_eq!(numbers, ["  3", "  2", "  1", "4", "  1"], "{shown:?}");
        assert!(shown[3].contains("See the first one"), "{shown:?}");
        keys(&mut app, ":set nornu\n");
        let shown = screen(&mut app);
        assert!(shown[4].trim_start().starts_with("5 "), "{shown:?}");
        assert_eq!(app.store.setting("number").unwrap().as_deref(), Some("on"));
        assert_eq!(
            app.store.setting("relativenumber").unwrap().as_deref(),
            Some("off")
        );
        keys(&mut app, ":set nu!\n");
        assert!(!app.number);
        keys(&mut app, ":set wrap\n");
        assert!(app.status.starts_with("no option called wrap"));
        // In the outline too.
        keys(&mut app, "q:set rnu\n");
        let shown = screen(&mut app);
        assert!(shown[0].trim_start().starts_with("1 "), "{shown:?}");
        assert!(shown[1].trim_start().starts_with("0 "), "{shown:?}");
    }

    #[test]
    fn a_footnote_opens_where_it_is_cited() {
        let mut store = Store::in_memory().unwrap();
        let html = "<p>Said.<sup><a href='#fn1'>1</a></sup> Again.<sup><a href='#fn2'>2</a></sup></p>\
                    <ol><li id='fn1'>The first, with <a href='https://n.example/x'>a link</a>.</li>\
                    <li id='fn2'>The second.</li></ol>";
        let fetched = Fetched {
            title: Some("Noted".into()),
            posts: vec![post("n1", "Notes", 1, html)],
            ..Default::default()
        };
        subscribe(&mut store, "https://noted.example/feed", &fetched, None).unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        keys(&mut app, "j\n");
        let shown = screen(&mut app);
        assert_eq!(shown[3].trim(), "Said.¹ Again.²");
        assert!(
            !shown.join("\n").contains("The first"),
            "the notes are out of the text"
        );

        // Enter anywhere on the line is its first note, and again its next.
        keys(&mut app, "3j\n");
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("┌ note 1 ─"), "{shown}");
        assert!(shown.contains("The first, with a link."), "{shown}");
        assert!(shown.contains("1 https://n.example/x"), "{shown}");
        keys(&mut app, "\n");
        let shown = screen(&mut app).join("\n");
        assert!(
            shown.contains("┌ note 2 ─") && shown.contains("The second."),
            "{shown}"
        );
        keys(&mut app, "\n");
        assert!(app.lookup.is_none(), "there's no third");

        // Tab stops on a mark, the bottom line says how the note starts, and Enter is that one.
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        assert!(screen(&mut app).pop().unwrap().contains("The second."));
        keys(&mut app, "\n");
        assert_eq!(app.lookup.as_ref().unwrap().word, "note 2");
        // A link of the note's, by its number.
        keys(&mut app, "q0\n1");
        assert_eq!(app.status, "fetching https://n.example/x");
        assert!(app.lookup.is_none() && app.back.len() == 1);
    }

    #[test]
    fn a_post_is_searched_with_slash_and_n() {
        let mut app = reading_links();
        let at = |app: &App| app.reader.as_ref().unwrap().cursor;
        keys(&mut app, "/th");
        assert_eq!(
            at(&app),
            (3, 4),
            "the cursor is on the first match as it's typed"
        );
        assert!(screen(&mut app).pop().unwrap().starts_with(" /th"));
        keys(&mut app, "e");
        let found = app.finding.as_ref().unwrap().jump.found.clone();
        assert_eq!(found.len(), 3, "the, another, then");
        // The letter beside "then" goes straight to it.
        let then = found.iter().find(|(found, _)| found.start == 31).unwrap();
        keys(&mut app, &then.1.unwrap().to_string());
        assert!(app.finding.is_none());
        assert_eq!(at(&app), (3, 31));
        keys(&mut app, "n");
        assert_eq!(at(&app), (3, 4), "round to the first");
        assert_eq!(app.status, "/the  1 of 3");
        keys(&mut app, "2n");
        assert_eq!(at(&app), (3, 31));
        keys(&mut app, "N");
        assert_eq!(at(&app), (3, 25));

        // Given up, a search leaves the cursor and the last search as they were.
        keys(&mut app, "/stop");
        assert_eq!(at(&app), (4, 0));
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(at(&app), (3, 25));
        assert_eq!(app.reader.as_ref().unwrap().search.as_deref(), Some("the"));
        // Esc puts the search away, and then leaves the post.
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert!(app.reader.as_ref().unwrap().search.is_none());
        keys(&mut app, "/zebra\n");
        assert_eq!(at(&app), (3, 25));
    }

    #[test]
    fn the_program_starts_as_it_was_left() {
        let mut store = Store::in_memory().unwrap();
        for (name, posts) in [("one", 5), ("two", 2)] {
            let html: String = (1..=30).map(|n| format!("<p>Paragraph {n}</p>")).collect();
            let fetched = Fetched {
                title: Some(name.into()),
                posts: (1..=posts)
                    .map(|n| post(&format!("{name}{n}"), &format!("{name} {n}"), n, &html))
                    .collect(),
                ..Default::default()
            };
            subscribe(
                &mut store,
                &format!("https://{name}.example/feed"),
                &fetched,
                None,
            )
            .unwrap();
        }
        let mut app = App::new(store, Jobs::new()).unwrap();
        // All of the first blog's posts shown, the second's fold closed, the cursor on the
        // first's fifth post.
        keys(&mut app, "zOGzcggjjjjj");
        let before = screen(&mut app);
        let cursor = app.cursor;
        app.leave().unwrap();
        let mut app = App::new(app.store, Jobs::new()).unwrap();
        assert_eq!(screen(&mut app), before);
        assert_eq!(app.cursor, cursor);

        // Left in the middle of a post, it opens in that post at that line.
        keys(&mut app, "\n12j");
        screen(&mut app);
        let (title, line) = {
            let reader = app.reader.as_ref().unwrap();
            (reader.post.head.title.clone(), reader.cursor.0)
        };
        app.leave().unwrap();
        let mut app = App::new(app.store, Jobs::new()).unwrap();
        screen(&mut app);
        let reader = app.reader.as_ref().unwrap();
        assert_eq!(
            (reader.post.head.title.clone(), reader.cursor.0),
            (title, line)
        );
        // And left from the outline, in the outline.
        keys(&mut app, "q");
        app.leave().unwrap();
        let app = App::new(app.store, Jobs::new()).unwrap();
        assert!(app.reader.is_none());
        assert_eq!(app.cursor, cursor);
    }

    #[test]
    fn every_post_is_searched_from_the_command_line() {
        let mut app = reading_links();
        keys(&mut app, ":search zebra\n");
        assert_eq!(app.status, "no post has “zebra”");
        assert!(app.reader.is_some(), "and nothing else changes");
        keys(&mut app, ":search noth another\n");
        assert!(app.reader.is_none());
        let shown = screen(&mut app);
        assert!(shown[0].starts_with("1    Linker  Links"), "{shown:?}");
        assert!(
            shown[1].contains("See the first one and another"),
            "{shown:?}"
        );
        assert!(
            shown
                .last()
                .unwrap()
                .starts_with(" :search noth another — 1 post")
        );
        // Enter reads the post, with the first word lit for n, and q comes back to the list.
        keys(&mut app, "\n");
        let reader = app.reader.as_ref().unwrap();
        assert_eq!(reader.search.as_deref(), Some("noth"));
        keys(&mut app, "q");
        assert!(app.reader.is_none() && app.results.is_some());
        keys(&mut app, "q");
        assert!(app.results.is_none());
    }

    #[test]
    fn a_box_opens_and_shuts_under_the_cursor() {
        let mut store = Store::in_memory().unwrap();
        let html = "<p>Before.</p><details><summary>The proof</summary><p>It follows.</p></details>\
                    <p>After.</p>";
        let fetched = Fetched {
            title: Some("Boxed".into()),
            posts: vec![post("b1", "Boxes", 1, html)],
            ..Default::default()
        };
        subscribe(&mut store, "https://boxed.example/feed", &fetched, None).unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        keys(&mut app, "j\n");
        screen(&mut app);
        keys(&mut app, "5j");
        let shown = screen(&mut app);
        assert_eq!(shown[5].trim(), "▸ The proof");
        assert_eq!(shown[7].trim(), "After.");
        keys(&mut app, "za");
        let shown = screen(&mut app);
        assert_eq!(shown[5].trim(), "▾ The proof");
        assert_eq!(shown[6].trim(), "│ It follows.");
        assert_eq!(
            app.reader.as_ref().unwrap().cursor.0,
            5,
            "the cursor stays on the summary"
        );
        keys(&mut app, "\n");
        assert_eq!(screen(&mut app)[7].trim(), "After.");
        keys(&mut app, "jza");
        assert_eq!(app.status, "nothing on this line opens");
    }

    #[test]
    fn a_blog_s_level_places_it_and_is_kept_in_the_file() {
        let folder = std::env::temp_dir().join(format!("vimreader-levels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let file = FeedsFile::new(folder.join("feeds.toml"));
        let mut store = Store::in_memory().unwrap();
        for (name, newest) in [("alpha", 30), ("bravo", 10), ("charlie", 20)] {
            let fetched = Fetched {
                title: Some(name.into()),
                posts: (0..5)
                    .map(|n| {
                        post(
                            &format!("{name}{n}"),
                            &format!("{name} {n}"),
                            newest + n,
                            "<p>x</p>",
                        )
                    })
                    .collect(),
                ..Default::default()
            };
            let url = format!("https://{name}.example/feed");
            subscribe(&mut store, &url, &fetched, None).unwrap();
            file.add(&url, None).unwrap();
        }
        let mut app = App::new(store, Jobs::new())
            .unwrap()
            .with_feeds_file(file.clone());
        keys(&mut app, ":set nornu\n");
        let blogs = |app: &mut App| -> Vec<String> {
            let shown = screen(app);
            let marked = shown
                .iter()
                .filter(|line| line.contains('▾') || line.contains('▸'));
            marked
                .map(|line| {
                    line.split_whitespace()
                        .take(2)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect()
        };
        // By the last post: bravo, charlie, alpha.
        assert_eq!(blogs(&mut app), ["▾ bravo", "▾ charlie", "▾ alpha"]);
        // Alpha pinned goes to the top, and shows every post not read.
        keys(&mut app, "G<");
        assert_eq!(app.status, "alpha: pinned");
        assert_eq!(blogs(&mut app), ["▾ alpha", "▾ bravo", "▾ charlie"]);
        assert_eq!(
            app.rows[app.cursor],
            Row::Feed(0),
            "the cursor goes with it"
        );
        assert_eq!(
            app.rows
                .iter()
                .filter(|row| matches!(row, Row::Post(0, _)))
                .count(),
            5
        );
        // Bravo quiet goes to the bottom, on one line.
        keys(&mut app, "J>");
        assert_eq!(blogs(&mut app), ["▾ alpha", "▾ charlie", "▸ bravo"]);
        keys(&mut app, ">");
        assert_eq!(app.status, "bravo is quiet already");
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(
            text.contains("alpha.example/feed\"\nlevel = \"pinned\""),
            "{text}"
        );
        assert!(
            text.contains("bravo.example/feed\"\nlevel = \"quiet\""),
            "{text}"
        );
        // And the file says it to a database that has forgotten.
        app.store
            .set_level(app.feeds[0].feed.id, Level::Normal)
            .unwrap();
        not_subscribed(&app.store, &file).unwrap();
        let feeds = app.store.feeds().unwrap();
        let alpha = feeds.iter().find(|feed| feed.title == "alpha").unwrap();
        assert_eq!(alpha.level, Level::Pinned);
    }

    #[test]
    fn a_post_is_put_on_the_shelf_and_leaves_it_when_read() {
        let mut app = app();
        keys(&mut app, ":set nornu\n");
        // S on a post of the second blog: the shelf is the first line, with the post, and
        // the post is dimmed under its blog. Nothing says how many there are.
        keys(&mut app, "JjS");
        assert_eq!(app.status, "on the shelf");
        let shown = screen(&mut app);
        assert!(shown[0].trim_start().starts_with("▾ Shelf"), "{shown:?}");
        assert_eq!(shown[0].trim(), "▾ Shelf");
        let (shelf, post) = (&app.feeds[0], app.feeds[0].posts[0].clone());
        assert_eq!((shelf.feed.id, shelf.posts.len()), (SHELF, 1));
        assert!(post.read);
        assert!(
            matches!(app.rows[app.cursor], Row::Post(2, _)),
            "the cursor stays under the blog"
        );
        // The shelf isn't a blog to move, fetch or drop.
        keys(&mut app, "gg>");
        assert_eq!(app.status, "the shelf stays where it is");
        keys(&mut app, ":unsubscribe\n");
        assert_eq!(app.status, "the shelf isn't a subscription");

        // Opened from the shelf and read to its end, it's gone from it. This one is short.
        keys(&mut app, "j\n");
        assert_eq!(app.reader.as_ref().unwrap().post.head.id, post.id);
        screen(&mut app);
        keys(&mut app, "q");
        assert!(
            app.feeds.iter().all(|view| view.feed.id != SHELF),
            "read through, off it goes"
        );

        // S again takes one off that was put there.
        keys(&mut app, "JjSS");
        assert_eq!(app.status, "off the shelf");
        assert!(app.feeds.iter().all(|view| view.feed.id != SHELF));
    }

    #[test]
    fn the_links_of_a_page_as_a_list() {
        let mut app = reading_links();
        keys(&mut app, "gl");
        let (items, at) = {
            let links = app.links.as_ref().expect("the list is open");
            (links.items.clone(), links.cursor)
        };
        assert!(items.len() >= 2, "{items:?}");
        assert_eq!(at, 0, "on the first link from the cursor");
        let shown = screen(&mut app);
        assert_eq!(shown[0].trim(), format!("1    {}", items[0].0));
        assert_eq!(shown[1].trim(), items[0].1);
        // Down one and copied: the terminal is handed the address once.
        keys(&mut app, "jy");
        assert_eq!(app.status, format!("copied {}", items[1].1));
        assert_eq!(app.take_copied().as_deref(), Some(items[1].1.as_str()));
        assert_eq!(app.take_copied(), None);
        // Enter reads it here, with the list shut and the post to go back to.
        keys(&mut app, "\n");
        assert!(app.links.is_none());
        assert_eq!(
            app.reader.as_ref().unwrap().post.head.url.as_deref(),
            Some(items[1].1.as_str())
        );
        assert_eq!(app.back.len(), 1);
        // And gy with no link under the cursor is the page's own address.
        keys(&mut app, "gy");
        assert_eq!(app.take_copied().as_deref(), Some(items[1].1.as_str()));
    }

    #[test]
    fn the_outline_goes_back_to_where_it_jumped_from() {
        let mut app = app();
        keys(&mut app, "jj");
        let (second, last) = (app.cursor, app.rows.len() - 1);
        keys(&mut app, "G");
        assert_eq!(app.cursor, last);
        keys(&mut app, "gg");
        assert_eq!(app.cursor, 0);
        ctrl(&mut app, 'o');
        assert_eq!(app.cursor, last);
        ctrl(&mut app, 'o');
        assert_eq!(app.cursor, second);
        ctrl(&mut app, 'o');
        assert_eq!(
            (app.cursor, app.status.as_str()),
            (second, "nowhere further back")
        );
        ctrl(&mut app, 'i');
        ctrl(&mut app, 'i');
        assert_eq!(app.cursor, 0);
        // A line's number is a jump too, and j isn't.
        keys(&mut app, "4Gj");
        ctrl(&mut app, 'o');
        assert_eq!(app.cursor, 0);
    }

    #[test]
    fn ratings_order_the_queue_and_say_why() {
        let mut app = app();
        let link = |title: &str, site: &str| NewPost {
            url: Some(format!("https://{site}/{}", title.replace(' ', "-"))),
            ..post(title, title, 1, "")
        };
        let queue = |app: &mut App, posts: Vec<NewPost>| {
            let done = Done::Browsed {
                title: Some("For you".into()),
                input: QUEUE.into(),
                result: Ok((
                    String::new(),
                    Fetched {
                        posts,
                        ..Default::default()
                    },
                )),
            };
            app.browsing = None;
            app.jobs.done_sender().send(done).unwrap();
            while app.browsing.is_none() {
                app.tick().unwrap();
            }
        };
        let titles = |app: &App| -> Vec<String> {
            let items = &app.browsing.as_ref().unwrap().items;
            items.iter().map(|item| item.title.clone()).collect()
        };
        let first: Vec<NewPost> = (1..=4)
            .map(|n| link(&format!("rust {n}"), "a.example"))
            .chain((1..=4).map(|n| link(&format!("election {n}"), "b.example")))
            .collect();
        queue(&mut app, first.clone());
        keys(&mut app, "+");
        assert_eq!(
            app.status,
            "liked; 7 more before the queue is ordered by them"
        );
        // Said twice it's taken back, and the other way it's changed.
        keys(&mut app, "+");
        assert_eq!(
            app.status,
            "rating taken back; 8 more before the queue is ordered by them"
        );
        keys(&mut app, "-+j+j+j+j-j-j-j-");
        assert_eq!(app.status, "not liked");
        let shown = screen(&mut app);
        assert!(shown[0].contains("+ rust 1"), "{shown:?}");
        assert!(shown[7].contains("- election 4"), "{shown:?}");
        keys(&mut app, ":why\n");
        assert_eq!(
            app.status,
            "you didn't like it; liked 0 of 4 from b.example, 0 of 4 with “election”"
        );
        // The next queue has none of what wasn't liked, and what the ratings speak for first.
        let mut next = first;
        next.extend([
            link("election news", "c.example"),
            link("bread", "d.example"),
            link("rust news", "e.example"),
        ]);
        queue(&mut app, next);
        assert_eq!(
            titles(&app),
            [
                "rust 1",
                "rust 2",
                "rust 3",
                "rust 4",
                "rust news",
                "bread",
                "election news"
            ]
        );
        // A page being read is rated as its link is.
        keys(&mut app, "4j\n-");
        assert!(app.reader.is_some());
        assert_eq!(app.status, "not liked");
        assert_eq!(app.rated.get("https://e.example/rust-news"), Some(&false));
    }

    #[test]
    fn the_queue_leaves_out_what_was_opened_and_what_is_subscribed_to() {
        let mut app = app();
        let link = |name: &str, site: &str| NewPost {
            url: Some(format!("https://{site}/{name}")),
            ..post(name, name, 1, "")
        };
        let queue = |app: &App| {
            let posts = vec![
                link("one", "new.example"),
                link("two", "other.example"),
                link("three", "busy.example"),
            ];
            let done = Done::Browsed {
                title: Some("For you".into()),
                input: QUEUE.into(),
                result: Ok((
                    String::new(),
                    Fetched {
                        posts,
                        ..Default::default()
                    },
                )),
            };
            app.jobs.done_sender().send(done).unwrap();
        };
        let titles = |app: &App| -> Vec<String> {
            let items = &app.browsing.as_ref().unwrap().items;
            items.iter().map(|item| item.title.clone()).collect()
        };
        queue(&app);
        while app.browsing.is_none() {
            app.tick().unwrap();
        }
        // Busy is subscribed to, so its link isn't news.
        assert_eq!(titles(&app), ["one", "two"]);
        // The first is opened, and the queue fetched again no longer has it.
        keys(&mut app, "\nq");
        assert!(app.reader.is_none());
        app.browsing = None;
        queue(&app);
        while app.browsing.is_none() {
            app.tick().unwrap();
        }
        assert_eq!(titles(&app), ["two"]);
        // The picker offers it first.
        keys(&mut app, "q bfor y");
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("For you"), "{shown}");
    }

    #[test]
    fn the_cursor_goes_to_the_top_middle_and_bottom_of_the_window() {
        // A window of ten lines over thirty, from the tenth: the margin is kept inside it.
        let off = SCROLL_OFF.min(4);
        assert_eq!(Place::High.line(10, 10, 30, 1), 10 + off);
        assert_eq!(Place::Middle.line(10, 10, 30, 1), 14);
        assert_eq!(Place::Low.line(10, 10, 30, 1), 19 - off);
        // At the text's start and end the edge itself, and a count goes in from it.
        assert_eq!(Place::High.line(0, 10, 30, 1), 0);
        assert_eq!(Place::Low.line(20, 10, 30, 1), 29);
        assert_eq!(Place::High.line(0, 10, 30, 3), 2);
        assert_eq!(Place::Low.line(20, 10, 30, 3), 27);
        // Fewer lines than the window: the middle and bottom are the text's.
        assert_eq!(Place::Middle.line(0, 10, 3, 1), 1);
        assert_eq!(Place::Low.line(0, 10, 3, 1), 2);
        assert_eq!(Place::Low.line(0, 10, 0, 1), 0);
        // In a list of links, and in the outline.
        let mut app = app();
        let fetched = Fetched {
            posts: (1..=5)
                .map(|n| post(&format!("s{n}"), &format!("Story {n}"), n, ""))
                .collect(),
            ..Default::default()
        };
        let done = Done::Browsed {
            title: Some("Hacker News".into()),
            input: "https://news.ycombinator.com/rss".into(),
            result: Ok((String::new(), fetched)),
        };
        app.jobs.done_sender().send(done).unwrap();
        while app.browsing.is_none() {
            app.tick().unwrap();
        }
        screen(&mut app);
        let at = |app: &App| app.browsing.as_ref().unwrap().cursor;
        keys(&mut app, "L");
        assert_eq!(at(&app), 4);
        keys(&mut app, "M");
        assert_eq!(at(&app), 2);
        keys(&mut app, "H");
        assert_eq!(at(&app), 0);
        keys(&mut app, "2L");
        assert_eq!(at(&app), 3);
        keys(&mut app, "q");
        screen(&mut app);
        keys(&mut app, "L");
        assert_eq!(app.cursor, app.rows.len() - 1);
        keys(&mut app, "H");
        assert_eq!(app.cursor, 0);
    }

    #[test]
    fn the_sites_the_blogs_link_to_are_listed_and_passed_over() {
        let mut store = Store::in_memory().unwrap();
        let links = |to: &[&str]| -> String {
            let link = |to: &&str| format!("<p><a href=\"https://{to}/post\">a link</a></p>");
            to.iter().map(link).collect()
        };
        for (blog, to) in [
            (
                "alpha",
                vec!["far.example", "near.example", "en.wikipedia.org"],
            ),
            ("bravo", vec!["far.example", "alpha.example"]),
        ] {
            let fetched = Fetched {
                title: Some(blog.into()),
                posts: vec![post(
                    &format!("{blog}1"),
                    &format!("{blog} writes"),
                    2,
                    &links(&to),
                )],
                ..Default::default()
            };
            let url = format!("https://{blog}.example/feed");
            subscribe(&mut store, &url, &fetched, None).unwrap();
        }
        let mut app = App::new(store, Jobs::new()).unwrap();
        app.set_now(NOW);
        keys(&mut app, " e");
        let hosts = |app: &App| -> Vec<String> {
            let sites = &app.elsewhere.as_ref().expect("the list is open").sites;
            sites.iter().map(|site| site.host.clone()).collect()
        };
        // Neither a subscription nor an encyclopedia is a suggestion.
        assert_eq!(hosts(&app), ["far.example", "near.example"]);
        let shown = screen(&mut app);
        assert!(shown[0].starts_with("1    far.example"), "{shown:?}");
        assert!(shown[0].contains("2 blogs, 2 posts"), "{shown:?}");
        assert!(shown[1].contains("from "), "{shown:?}");
        assert!(shown[3].starts_with("  1  near.example"), "{shown:?}");
        // The page linked to is read here, and q comes back to the list.
        keys(&mut app, "p");
        let reader = app.reader.as_ref().expect("the page is open");
        assert_eq!(
            reader.post.head.url.as_deref(),
            Some("https://far.example/post")
        );
        keys(&mut app, "q");
        assert!(app.reader.is_none() && app.elsewhere.is_some());
        // Passed over, it's gone for good.
        keys(&mut app, "d");
        assert_eq!(hosts(&app), ["near.example"]);
        keys(&mut app, "q");
        assert!(app.elsewhere.is_none());
        keys(&mut app, ":elsewhere\n");
        assert_eq!(hosts(&app), ["near.example"]);
        // Found to have a feed, it's known by it. Found to have none, it goes.
        let list = app.elsewhere.as_mut().unwrap();
        list.checked("near.example", Some("https://near.example/feed".into()));
        assert_eq!(
            list.sites[0].feed.as_deref(),
            Some("https://near.example/feed")
        );
        list.checked("near.example", None);
        assert!(list.sites.is_empty());
        // A blog's blogroll comes while the list is open, and what it lists is in it.
        let listed = vr_core::elsewhere::Listed {
            url: "https://rolled.example/".into(),
            feed: Some("https://rolled.example/feed".into()),
            title: "Rolled".into(),
            note: Some("Worth reading.".into()),
        };
        let done = Done::Roll {
            feed_id: 1,
            listed: vec![listed],
        };
        app.jobs.done_sender().send(done).unwrap();
        while app.elsewhere.as_ref().unwrap().sites.is_empty() {
            app.tick().unwrap();
        }
        let shown = screen(&mut app);
        assert!(shown[0].starts_with("1    rolled.example"), "{shown:?}");
        assert!(shown[0].contains("blogroll"), "{shown:?}");
        assert!(shown[1].contains("on alpha's blogroll: Worth"), "{shown:?}");
        // It isn't looked for again for a while.
        assert!(app.store.rolled(NOW + DAY).unwrap().contains(&1));
    }

    #[test]
    fn a_trial_ends_with_the_blog_kept_or_gone() {
        let folder = std::env::temp_dir().join(format!("vimreader-trial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let file = FeedsFile::new(folder.join("feeds.toml"));
        let mut app = app().with_feeds_file(file.clone());
        // Two blogs are tried, found from the addresses asked for.
        for name in ["liked", "ignored"] {
            // As :try leaves it, without the real lookup that would answer first.
            app.trying.insert(format!("{name}.example"));
            let fetched = Fetched {
                title: Some(name.into()),
                posts: vec![post(
                    &format!("{name}1"),
                    &format!("{name} writes"),
                    0,
                    "<p>x</p>",
                )],
                ..Default::default()
            };
            let done = Done::Found {
                input: format!("{name}.example"),
                result: Ok((format!("https://{name}.example/feed"), fetched)),
            };
            app.jobs.done_sender().send(done).unwrap();
            while app.feeds.iter().all(|view| view.feed.title != name) {
                app.tick().unwrap();
            }
            assert_eq!(app.status, format!("trying {name} for three weeks"));
        }
        let titles = |app: &App| -> Vec<String> {
            app.feeds
                .iter()
                .map(|view| view.feed.title.clone())
                .collect()
        };
        let on_trial = |file: &FeedsFile| -> Vec<bool> {
            file.read()
                .unwrap()
                .iter()
                .map(|entry| entry.trial)
                .collect()
        };
        assert_eq!(on_trial(&file), [true, true]);
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("on trial, 21d left"), "{shown}");
        // A post of one is opened a week in. The other's are left alone.
        let liked = app
            .feeds
            .iter()
            .find(|view| view.feed.title == "liked")
            .unwrap();
        let (feed, post) = (liked.feed.id, liked.posts[0].id);
        app.store.set_read(post, true).unwrap();
        assert!(app.store.read_since(feed, NOW).unwrap());
        // Before the three weeks are up nothing changes.
        app.set_now(NOW + 20 * DAY);
        app.sync().unwrap();
        assert!(titles(&app).contains(&"ignored".to_string()));
        // After them the one that was read stays, as any subscription, and the other is gone.
        app.set_now(vr_core::now() + 22 * DAY);
        app.sync().unwrap();
        assert!(titles(&app).contains(&"liked".to_string()));
        assert!(!titles(&app).contains(&"ignored".to_string()));
        assert_eq!(on_trial(&file), [false]);
        let kept = app
            .feeds
            .iter()
            .find(|view| view.feed.title == "liked")
            .unwrap();
        assert_eq!(kept.feed.trial, None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_command_line_lists_what_matches_and_tab_completes() {
        let mut app = app();
        keys(&mut app, ":s");
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains(" Command "), "{shown}");
        for command in ["search <words>", "set <option>", "sync"] {
            assert!(shown.contains(command), "{shown}");
        }
        assert!(!shown.contains("unsubscribe"), "{shown}");
        // Tab puts the first in the line, and again the next; S-Tab goes back.
        keys(&mut app, "\t\t");
        assert_eq!(app.mode, Mode::Command("set".into()));
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode, Mode::Command("search".into()));
        // What a command takes is listed after it: a source's name, with its title.
        keys(&mut app, "\x1b:browse ae\t");
        assert_eq!(app.mode, Mode::Command("browse aeon".into()));
        keys(&mut app, "\x1b");
        // Enough of a command's name runs it.
        keys(&mut app, ":elsew\n");
        assert!(app.elsewhere.is_some());
    }

    #[test]
    fn a_first_key_that_waits_is_shown_what_can_follow() {
        let mut app = app();
        keys(&mut app, " ");
        assert_eq!(app.prefix, Some(' '));
        let before = screen(&mut app).join("\n");
        assert!(!before.contains("elsewhere"), "nothing at once: {before}");
        // The wait starts at the next tick, and is over a little later.
        app.tick().unwrap();
        std::thread::sleep(hints::DELAY + std::time::Duration::from_millis(20));
        assert!(app.tick().unwrap(), "there's something new to draw");
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains(" Space "), "{shown}");
        assert!(
            shown.contains("browse: choose a source by typing"),
            "{shown}"
        );
        // The second key is taken as ever, and the window goes.
        keys(&mut app, "e");
        assert!(app.elsewhere.is_some() && !app.prefix_shown);
    }

    #[test]
    fn muted_links_are_left_out_of_a_source() {
        let folder = std::env::temp_dir().join(format!("vimreader-mute-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = FeedsFile::new(folder.join("feeds.toml"));
        std::fs::write(file.path(), "[browse]\nmute = [\"election\"]\n").unwrap();
        let mut app = app();
        app.feeds_file = Some(file);
        let fetched = || Fetched {
            posts: vec![
                post("a", "The election, again", 1, ""),
                post("b", "A parser in an afternoon", 2, ""),
            ],
            ..Default::default()
        };
        let source = Done::Browsed {
            title: Some("Hacker News".into()),
            input: "https://news.ycombinator.com/rss".into(),
            result: Ok((String::new(), fetched())),
        };
        app.jobs.done_sender().send(source).unwrap();
        while app.browsing.is_none() {
            app.tick().unwrap();
        }
        let titles = |app: &App| -> Vec<String> {
            let items = &app.browsing.as_ref().unwrap().items;
            items.iter().map(|item| item.title.clone()).collect()
        };
        assert_eq!(titles(&app), ["A parser in an afternoon"]);
        assert_eq!(app.status, "1 muted");
        // A blog asked for by its address is shown whole.
        let blog = Done::Browsed {
            title: None,
            input: "https://blog.example/".into(),
            result: Ok((String::new(), fetched())),
        };
        app.jobs.done_sender().send(blog).unwrap();
        while app.browsed.is_empty() {
            app.tick().unwrap();
        }
        assert_eq!(titles(&app).len(), 2);
        // The picker has each source's subject to type.
        keys(&mut app, "q bphilos");
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("Aeon"), "{shown}");
        assert!(shown.contains("philosophy · aeon.co"), "{shown}");
        assert!(!shown.contains("Bear Blog"), "{shown}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_source_is_looked_through_and_nothing_is_subscribed() {
        let mut app = app();
        let blogs = app.feeds.len();
        keys(&mut app, ":browse nowhere\n");
        assert_eq!(
            app.status,
            ":browse a source's name or an address; Space b lists them"
        );
        let link = |n: i64| NewPost {
            url: Some(format!("https://www.blog{n}.example/post")),
            ..post(&format!("hn{n}"), &format!("Story {n}"), n, "")
        };
        let fetched = Fetched {
            title: Some("Hacker News: Front Page".into()),
            posts: (1..=3).map(link).collect(),
            ..Default::default()
        };
        let done = Done::Browsed {
            title: Some("Hacker News".into()),
            input: "https://news.ycombinator.com/rss".into(),
            result: Ok((String::new(), fetched)),
        };
        app.jobs.done_sender().send(done).unwrap();
        while app.browsing.is_none() {
            app.tick().unwrap();
        }
        let shown = screen(&mut app);
        // Numbered from the cursor's line, which has its place in the list.
        assert!(shown[0].starts_with("1     Story 1"), "{shown:?}");
        assert!(shown[1].starts_with("  1   Story 2"), "{shown:?}");
        assert!(shown[0].contains("blog1.example"), "{shown:?}");
        assert!(
            shown.last().unwrap().contains(":browse — Hacker News"),
            "{shown:?}"
        );
        // Enter on the second reads its page here, and q comes back to the list, on it.
        keys(&mut app, "j\n");
        let reader = app.reader.as_ref().expect("the page is open");
        assert_eq!(
            reader.post.head.url.as_deref(),
            Some("https://www.blog2.example/post")
        );
        keys(&mut app, "q");
        let browsing = app.browsing.as_ref().expect("back at the list");
        assert!(app.reader.is_none());
        assert_eq!((browsing.cursor, browsing.seen.contains(&1)), (1, true));
        keys(&mut app, "y");
        assert_eq!(
            app.take_copied().as_deref(),
            Some("https://www.blog2.example/post")
        );
        // The blog a link is on, looked through from its page: q comes back to the source.
        let blog = Fetched {
            title: Some("Blog Two".into()),
            posts: vec![post("b2", "An older post", 9, "")],
            ..Default::default()
        };
        let done = Done::Browsed {
            title: None,
            input: "https://www.blog2.example/post".into(),
            result: Ok(("https://www.blog2.example/feed".into(), blog)),
        };
        app.jobs.done_sender().send(done).unwrap();
        // Asked for from the story's page: q in the blog's list comes back to that page, and
        // q there to the source.
        keys(&mut app, "\n");
        while app.browsed.is_empty() {
            app.tick().unwrap();
        }
        assert_eq!(app.browsing.as_ref().unwrap().title, "Blog Two");
        assert!(app.reader.is_none());
        keys(&mut app, "q");
        let page = app.reader.as_ref().expect("back at the page");
        assert_eq!(
            page.post.head.url.as_deref(),
            Some("https://www.blog2.example/post")
        );
        keys(&mut app, "q");
        assert!(app.reader.is_none());
        assert_eq!(app.browsing.as_ref().unwrap().title, "Hacker News");
        assert_eq!(app.browsing.as_ref().unwrap().cursor, 1);
        keys(&mut app, "q");
        assert!(app.browsing.is_none());
        assert_eq!(app.feeds.len(), blogs, "the outline is as it was");
    }

    #[test]
    fn brackets_go_between_headings_and_space_twice_pages() {
        let mut store = Store::in_memory().unwrap();
        let html = "<p>Start.</p><h2>One</h2><p>a</p><h2>Two</h2><p>b</p><h3>Three</h3><p>c</p>";
        let fetched = Fetched {
            title: Some("Headed".into()),
            posts: vec![post("h1", "Headings", 1, html)],
            ..Default::default()
        };
        subscribe(&mut store, "https://headed.example/feed", &fetched, None).unwrap();
        let mut app = App::new(store, Jobs::new()).unwrap();
        keys(&mut app, "j\n");
        screen(&mut app);
        let on = |app: &mut App| {
            let shown = screen(app);
            let (_, down) = app.reader.as_ref().unwrap().cursor_in_window().unwrap();
            shown[down as usize].trim().to_string()
        };
        keys(&mut app, "]]");
        assert_eq!(on(&mut app), "One");
        keys(&mut app, "2]]");
        assert_eq!(on(&mut app), "Three");
        keys(&mut app, "]]");
        assert_eq!(
            (on(&mut app).as_str(), app.status.as_str()),
            ("Three", "no heading further on")
        );
        keys(&mut app, "[[");
        assert_eq!(on(&mut app), "Two");
        // One Space waits for what comes after it, and a key it has no use for is dropped.
        let line = app.reader.as_ref().unwrap().cursor.0;
        keys(&mut app, " ");
        assert_eq!(app.prefix, Some(' '));
        keys(&mut app, "x");
        assert_eq!(
            (app.prefix, app.reader.as_ref().unwrap().cursor.0),
            (None, line)
        );
    }

    #[test]
    fn space_b_chooses_what_to_look_through() {
        let mut app = app();
        keys(&mut app, " b");
        let shown = screen(&mut app);
        let all = shown.join("\n");
        assert!(all.contains(" Browse ") && all.contains("> _"), "{all}");
        assert!(
            all.contains("Hacker News") && all.contains("lobste.rs"),
            "{all}"
        );
        // Typing narrows it, and keys that mean something elsewhere are letters here.
        keys(&mut app, "lob");
        let picker = app.picker.as_ref().unwrap();
        assert_eq!(
            picker.chosen().map(|item| item.label.as_str()),
            Some("Lobsters")
        );
        keys(&mut app, "q");
        assert!(app.picker.as_ref().unwrap().chosen().is_none());
        assert!(!app.quit);
        keys(&mut app, "\x7f\n");
        assert!(app.picker.is_none());
        assert_eq!(app.status, "fetching Lobsters");
        // Esc leaves with nothing chosen, and in a page its blog is the first line.
        keys(&mut app, " b\x1b");
        assert!(app.picker.is_none());
        let mut app = reading_links();
        keys(&mut app, "\t\n b");
        let first = app.picker.as_ref().unwrap().chosen().unwrap();
        assert!(first.label.starts_with("What else "), "{}", first.label);
    }

    #[test]
    fn a_blog_is_found_in_the_list_by_typing() {
        let mut app = app();
        let opml = "<opml version=\"2.0\"><body>\
            <outline type=\"rss\" title=\"alice\" xmlUrl=\"https://blog.alice.example/feed.xml\"/>\
            <outline type=\"rss\" title=\"bob\" xmlUrl=\"https://feeds.feedburner.com/bobstuff\"/>\
            <outline type=\"rss\" title=\"quiet\" xmlUrl=\"https://quiet.example/feed\"/>\
            </body></opml>";
        // Nothing kept yet: it's fetched, and opens when it comes.
        keys(&mut app, " f");
        assert!(app.picker.is_none());
        assert_eq!(app.status, "fetching the list of blogs");
        app.jobs
            .done_sender()
            .send(Done::Blogs(Ok(opml.into())))
            .unwrap();
        while app.picker.is_none() {
            app.tick().unwrap();
        }
        // The blog already subscribed to isn't in it, and a feed service's host has its path.
        let labels = |app: &mut App| -> Vec<String> {
            let shown = screen(app);
            let lines = shown
                .iter()
                .filter(|line| line.contains(".example") || line.contains("feedburner"));
            lines
                .map(|line| {
                    line.trim_matches(|c: char| c == '│' || c == ' ')
                        .to_string()
                })
                .collect()
        };
        let all = labels(&mut app);
        assert_eq!(all.len(), 2, "{all:?}");
        assert!(
            all[1].starts_with("feeds.feedburner.com/bobstuff"),
            "{all:?}"
        );
        // The name beside it is searched too.
        keys(&mut app, "bob");
        let chosen = app.picker.as_ref().unwrap().chosen().unwrap();
        assert_eq!(chosen.label, "feeds.feedburner.com/bobstuff");
        keys(&mut app, "\n");
        assert_eq!(app.status, "fetching https://feeds.feedburner.com/bobstuff");
        // Kept, it opens at once the next time, from the other list too.
        keys(&mut app, " bblog,\n");
        assert!(
            app.picker
                .as_ref()
                .unwrap()
                .chosen()
                .is_some_and(|item| item.label.contains("alice"))
        );
    }

    #[test]
    fn ages_and_dates() {
        assert_eq!(age(NOW, NOW - 30), "1m");
        assert_eq!(age(NOW, NOW - 7_200), "2h");
        assert_eq!(age(NOW, NOW - 40 * DAY), "1mo");
        assert_eq!(age(NOW, NOW - 800 * DAY), "2y");
        assert_eq!(date(0), "1 Jan 1970");
        assert_eq!(date(1_796_083_200), "1 Dec 2026");
        assert_eq!(date(951_782_400), "29 Feb 2000");
    }
}

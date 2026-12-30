use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use vr_core::fetch::Client;
use vr_core::store::Store;
use vr_core::subs::FeedsFile;
use vr_tui::app::{import, not_subscribed, save_outcome, subscribe};
use vr_tui::jobs::{Done, Jobs};

/// A feed reader with Vim's keys. With no command it opens the reader.
#[derive(Parser)]
#[command(name = "vimreader", version)]
struct Cli {
    /// The folder the database is kept in
    #[arg(long, global = true, value_name = "FOLDER")]
    data: Option<PathBuf>,
    /// The subscriptions as a file to edit [default: ~/.config/vimreader/feeds.toml]
    #[arg(long, global = true, value_name = "FILE")]
    feeds: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Subscribe to a feed, or to the feed of a site
    Add { addresses: Vec<String> },
    /// Subscribe to every feed in an OPML file
    Import { file: PathBuf },
    /// Subscribe to what feeds.toml lists and isn't here yet, then fetch every subscription
    Refresh,
    /// Print the subscriptions
    List,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vimreader: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let folder = cli.data.unwrap_or_else(vr_tui::data_folder);
    let mut store = Store::open(&folder.join("vimreader.db"))?;
    let feeds_file = FeedsFile::new(cli.feeds.unwrap_or_else(vr_tui::feeds_file));
    match cli.command {
        None => vr_tui::run::run(store, feeds_file, folder.join("pictures"))?,
        Some(Command::Add { addresses }) => {
            let client = Client::new();
            for address in addresses {
                match client.find(&address) {
                    Ok((url, fetched)) => {
                        let (_, title, new) = subscribe(&mut store, &url, &fetched, None)?;
                        feeds_file.add(&url, None)?;
                        println!("{title}: {new} posts, from {url}");
                    }
                    Err(error) => eprintln!("{address}: {error}"),
                }
            }
        }
        Some(Command::Import { file }) => {
            let added = import(&store, Some(&feeds_file), &file)?;
            println!("{added} new subscriptions");
            refresh(&mut store)?;
        }
        Some(Command::Refresh) => {
            let client = Client::new();
            for entry in not_subscribed(&store, &feeds_file)? {
                match client.find(&entry.url) {
                    Ok((url, fetched)) => {
                        let (_, title, new) = subscribe(&mut store, &url, &fetched, Some(&entry))?;
                        println!("{title}: subscribed, {new} posts");
                    }
                    Err(error) => eprintln!("{}: {error}", entry.url),
                }
            }
            refresh(&mut store)?;
        }
        Some(Command::List) => {
            for feed in store.feeds()? {
                match feed.last_error {
                    Some(error) => println!("{}\t{}\t! {error}", feed.title, feed.url),
                    None => println!("{}\t{}", feed.title, feed.url),
                }
            }
        }
    }
    Ok(())
}

/// Fetches every subscription and says what came of each that had news or failed.
fn refresh(store: &mut Store) -> Result<(), Box<dyn std::error::Error>> {
    let feeds = store.feeds()?;
    let titles: std::collections::HashMap<i64, String> = feeds
        .iter()
        .map(|feed| (feed.id, feed.title.clone()))
        .collect();
    let jobs = Jobs::new();
    let count = feeds.len();
    jobs.refresh(feeds);
    let (mut new_posts, mut failed) = (0, 0);
    for _ in 0..count {
        let Ok(Done::Fetched { feed_id, outcome }) = jobs.done.recv() else {
            break;
        };
        let title = titles.get(&feed_id).map_or("", String::as_str);
        match save_outcome(store, feed_id, outcome)? {
            Ok(0) => {}
            Ok(new) => {
                println!("{title}: {new} new");
                new_posts += new;
            }
            Err(error) => {
                eprintln!("{title}: {error}");
                failed += 1;
            }
        }
    }
    println!("{new_posts} new posts from {count} feeds, {failed} failed");
    Ok(())
}

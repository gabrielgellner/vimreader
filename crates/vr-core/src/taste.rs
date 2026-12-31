//! What the reader's ratings say about a link that hasn't been read: a count of what was liked
//! and what wasn't, by the site and by the words of the title.
//!
//! It's naive Bayes, and small on purpose. Everything it says can be put in a line ("liked 3
//! of 4 from this site"), so it can be argued with, and it's made again from the ratings each
//! time, so there's nothing of it to keep.

use std::collections::{BTreeSet, HashMap};

/// A link the reader said something about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rated {
    pub url: String,
    /// The host it's on.
    pub site: String,
    pub title: String,
    pub liked: bool,
}

/// How many ratings there have to be before they order anything. One that's wrong early is
/// switched off and never trusted again.
pub const ENOUGH: usize = 8;

/// How many reasons a line of explanation gives.
const REASONS: usize = 3;

/// Words that say nothing of what a title is about.
const COMMON: &[&str] = &[
    "about", "after", "again", "all", "and", "any", "are", "but", "can", "did", "does", "for",
    "from", "get", "had", "has", "have", "how", "into", "its", "just", "more", "new", "not", "now",
    "one", "our", "out", "over", "than", "that", "the", "their", "them", "then", "there", "these",
    "they", "this", "too", "use", "using", "was", "were", "what", "when", "where", "which", "who",
    "why", "will", "with", "you", "your",
];

/// How many of the liked and of the disliked had something.
type Count = (usize, usize);

#[derive(Debug, Default)]
pub struct Taste {
    liked: usize,
    disliked: usize,
    sites: HashMap<String, Count>,
    words: HashMap<String, Count>,
}

/// One thing about a link that the ratings bear on.
struct Reason {
    /// How it's said: the count is put before it.
    said: String,
    count: Count,
    weight: f64,
}

/// The words of a title that could say what it's about, each once.
fn words(title: &str) -> BTreeSet<String> {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3 && !COMMON.contains(word))
        .map(str::to_string)
        .collect()
}

impl Taste {
    pub fn learned(rated: &[Rated]) -> Self {
        let mut taste = Self::default();
        let count = |count: &mut Count, liked: bool| match liked {
            true => count.0 += 1,
            false => count.1 += 1,
        };
        for one in rated {
            match one.liked {
                true => taste.liked += 1,
                false => taste.disliked += 1,
            }
            if !one.site.is_empty() {
                count(taste.sites.entry(one.site.clone()).or_default(), one.liked);
            }
            for word in words(&one.title) {
                count(taste.words.entry(word).or_default(), one.liked);
            }
        }
        taste
    }

    /// How many ratings it was made from.
    pub fn ratings(&self) -> usize {
        self.liked + self.disliked
    }

    /// Whether there are ratings enough, of both kinds, to order anything by.
    pub fn has_a_say(&self) -> bool {
        self.ratings() >= ENOUGH && self.liked > 0 && self.disliked > 0
    }

    /// How much more often the liked had it than the disliked, as a logarithm: above zero
    /// speaks for a link, below against. One more is counted on each side than there was, so
    /// a single rating doesn't settle anything.
    fn weight(&self, (liked, disliked): Count) -> f64 {
        let share = |had: usize, of: usize| (had as f64 + 1.0) / (of as f64 + 2.0);
        (share(liked, self.liked) / share(disliked, self.disliked)).ln()
    }

    /// What the ratings bear on in a link, the weightiest first. What was never rated says
    /// nothing either way.
    fn reasons(&self, site: &str, title: &str) -> Vec<Reason> {
        let mut reasons = Vec::new();
        if let Some(&count) = self.sites.get(site) {
            reasons.push(Reason {
                said: format!("from {site}"),
                count,
                weight: self.weight(count),
            });
        }
        for word in words(title) {
            if let Some(&count) = self.words.get(&word) {
                reasons.push(Reason {
                    said: format!("with “{word}”"),
                    count,
                    weight: self.weight(count),
                });
            }
        }
        reasons.sort_by(|a, b| b.weight.abs().total_cmp(&a.weight.abs()));
        reasons
    }

    /// How much the ratings speak for a link: above zero for, below against, zero when they
    /// say nothing.
    pub fn score(&self, site: &str, title: &str) -> f64 {
        let reasons = self.reasons(site, title);
        reasons.iter().map(|reason| reason.weight).sum()
    }

    /// The score's reasons, in a line.
    pub fn why(&self, site: &str, title: &str) -> String {
        let reasons = self.reasons(site, title);
        if reasons.is_empty() {
            return "nothing like it has been rated".to_string();
        }
        let said: Vec<String> = reasons
            .iter()
            .take(REASONS)
            .map(|reason| {
                let (liked, disliked) = reason.count;
                format!("{liked} of {} {}", liked + disliked, reason.said)
            })
            .collect();
        format!("liked {}", said.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rated(site: &str, title: &str, liked: bool) -> Rated {
        Rated {
            url: format!("https://{site}/{title}"),
            site: site.into(),
            title: title.into(),
            liked,
        }
    }

    #[test]
    fn a_few_ratings_order_what_has_not_been_read() {
        let taste = Taste::learned(&[
            rated("a.example", "Parsing in Rust", true),
            rated("a.example", "A Rust allocator", true),
            rated("b.example", "Rust and the borrow checker", true),
            rated("c.example", "The election and the senate", false),
            rated("c.example", "Election night", false),
            rated("d.example", "Why the election matters", false),
            rated("d.example", "A compiler in a weekend", true),
            rated("e.example", "Notes on Spinoza", true),
        ]);
        assert!(taste.has_a_say());
        assert_eq!(taste.ratings(), 8);
        let rust = taste.score("new.example", "Rust without tears");
        let election = taste.score("new.example", "After the election");
        let unknown = taste.score("new.example", "Bread");
        assert!(rust > 0.0 && election < 0.0, "{rust} {election}");
        assert!(unknown.abs() < f64::EPSILON);
        // The site counts as the words do.
        assert!(taste.score("c.example", "Bread") < 0.0);
        assert!(taste.score("a.example", "Bread") > 0.0);
        assert_eq!(
            taste.why("c.example", "After the election"),
            "liked 0 of 3 with “election”, 0 of 2 from c.example"
        );
        assert_eq!(
            taste.why("new.example", "Bread"),
            "nothing like it has been rated"
        );
    }

    #[test]
    fn too_few_ratings_or_all_of_a_kind_have_no_say() {
        let liked: Vec<Rated> = (0..10)
            .map(|n| rated("a.example", &format!("post {n}"), true))
            .collect();
        assert!(!Taste::learned(&liked).has_a_say());
        assert!(!Taste::learned(&liked[..2]).has_a_say());
        assert!(!Taste::default().has_a_say());
    }

    #[test]
    fn a_title_s_words() {
        let found: Vec<String> = words("Why the Rust ABI is not the C ABI")
            .into_iter()
            .collect();
        assert_eq!(found, ["abi", "rust"]);
    }
}

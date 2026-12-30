//! Jumping to text in sight, as flash.nvim does: after `s`, what's typed is looked for in the
//! window, and each place it's found gets a letter beside it that takes the cursor there.

/// The letters given to matches, the home row first.
const LABELS: &str = "asdfghjklqwertyuiopzxcvbnm";

/// A place the typed text was found: its line, the columns it starts at and ends before, and
/// the character that follows it on the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Match {
    pub line: usize,
    pub start: usize,
    pub after: usize,
    pub next: Option<char>,
}

#[derive(Debug, Default)]
pub(crate) struct Jump {
    pub pattern: String,
    /// The matches, the nearest to the cursor first, with the letter each was given. There are
    /// more matches than letters when little has been typed.
    pub found: Vec<(Match, Option<char>)>,
}

/// Where a pattern is in a line's characters, each given with its column. Capitals in the
/// pattern have to match as capitals, and with none the case doesn't matter.
pub(crate) fn find(line: usize, characters: &[(usize, char)], pattern: &str) -> Vec<Match> {
    let exact = pattern.chars().any(char::is_uppercase);
    let fold = |c: char| match exact {
        true => c,
        false => c.to_lowercase().next().unwrap_or(c),
    };
    let pattern: Vec<char> = pattern.chars().map(fold).collect();
    if pattern.is_empty() || pattern.len() > characters.len() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for at in 0..=characters.len() - pattern.len() {
        let here = &characters[at..at + pattern.len()];
        if here
            .iter()
            .map(|&(_, c)| fold(c))
            .eq(pattern.iter().copied())
        {
            let next = characters.get(at + pattern.len());
            let (last_column, last) = here[here.len() - 1];
            let wide = unicode_width::UnicodeWidthChar::width(last).unwrap_or(1);
            found.push(Match {
                line,
                start: here[0].0,
                after: next.map_or(last_column + wide, |&(column, _)| column),
                next: next.map(|&(_, c)| c),
            });
        }
    }
    found
}

impl Jump {
    /// Takes the matches for the pattern as it now is, and letters them from the cursor
    /// outwards. A letter that could be the pattern's next character is given to none, so a
    /// key is never both, and a match keeps the letter it had while it can.
    pub fn set(&mut self, matches: Vec<Match>, cursor: (usize, usize)) {
        self.set_among(matches, cursor, &[]);
    }

    /// As [`Jump::set`], when the pattern is also found out of sight: what follows it there
    /// could be typed next too, and is no letter either.
    pub fn set_among(&mut self, mut matches: Vec<Match>, cursor: (usize, usize), all: &[Match]) {
        matches.sort_by_key(|found| {
            (
                found.line.abs_diff(cursor.0),
                found.start.abs_diff(cursor.1),
            )
        });
        let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
        let taken: Vec<char> = matches
            .iter()
            .chain(all)
            .filter_map(|m| m.next)
            .map(lower)
            .collect();
        let mut free: Vec<char> = LABELS.chars().filter(|c| !taken.contains(c)).collect();
        let before = std::mem::take(&mut self.found);
        let mut found: Vec<(Match, Option<char>)> = matches
            .into_iter()
            .map(|found| {
                let kept = before
                    .iter()
                    .find(|(was, _)| (was.line, was.start) == (found.line, found.start))
                    .and_then(|&(_, label)| label)
                    .filter(|label| free.contains(label));
                free.retain(|label| Some(*label) != kept);
                (found, kept)
            })
            .collect();
        let mut free = free.into_iter();
        for (_, label) in found.iter_mut().filter(|(_, label)| label.is_none()) {
            *label = free.next();
        }
        self.found = found;
    }

    /// The match a letter was given to.
    pub fn labelled(&self, label: char) -> Option<Match> {
        self.found
            .iter()
            .find(|(_, given)| *given == Some(label))
            .map(|&(found, _)| found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn characters(text: &str) -> Vec<(usize, char)> {
        text.chars().enumerate().collect()
    }

    #[test]
    fn matches_are_found_without_regard_to_case_until_a_capital_is_typed() {
        let line = characters("The other then THE");
        let starts =
            |pattern| -> Vec<usize> { find(0, &line, pattern).iter().map(|m| m.start).collect() };
        assert_eq!(starts("the"), [0, 5, 10, 15]);
        assert_eq!(starts("The"), [0]);
        assert_eq!(starts("the "), [0]);
        let last = find(0, &line, "the")[3];
        assert_eq!((last.after, last.next), (18, None));
    }

    #[test]
    fn letters_go_nearest_first_and_never_to_what_could_be_typed_next() {
        let line = characters("as at ad ax");
        let mut jump = Jump::default();
        jump.set(find(0, &line, "a"), (0, 7));
        // The nearest is "ad" at 6, then "ax", "at" and "as". No match gets s, t, d or x,
        // which follow an a here and could be typed next.
        let given: Vec<(usize, Option<char>)> = jump
            .found
            .iter()
            .map(|(m, label)| (m.start, *label))
            .collect();
        assert_eq!(
            given,
            [
                (6, Some('a')),
                (9, Some('f')),
                (3, Some('g')),
                (0, Some('h'))
            ]
        );
        assert_eq!(jump.labelled('g').map(|m| m.start), Some(3));
        assert_eq!(jump.labelled('s'), None);

        // With more typed, the match that's left keeps its letter.
        jump.set(find(0, &line, "at"), (0, 7));
        assert_eq!(jump.found.len(), 1);
        assert_eq!(jump.found[0].1, Some('g'));
    }
}

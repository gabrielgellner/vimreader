//! What a word means: from the dictionaries macOS has, where it's macOS and they have the word,
//! and from Wiktionary otherwise. Either way an entry is a list of parts to set one under
//! another.

use crate::doc;

/// What a part of an entry is, for how it's set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The word, how it's said, what part of speech it is.
    Head,
    /// A numbered sense. The text starts with the number.
    Sense,
    /// A sense under a sense.
    Sub,
    /// The name of a section: where the word is from, phrases it's in.
    Title,
    /// Text of a section.
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    pub text: String,
}

/// The entry for a word in the system's dictionaries, or none when they don't have it or this
/// isn't macOS.
pub fn system(word: &str) -> Option<Vec<Part>> {
    mac::definition(word).map(|text| parts(&text))
}

const SECTIONS: [&str; 5] = ["DERIVATIVES", "ORIGIN", "PHRASES", "USAGE", "PHRASAL VERBS"];
const SPEECH: [&str; 10] = [
    "noun",
    "verb",
    "adjective",
    "adverb",
    "preposition",
    "pronoun",
    "conjunction",
    "exclamation",
    "determiner",
    "abbreviation",
];

/// Takes apart the one run of text the system gives for an entry: the head up to the end of
/// how the word is said, then numbered senses, senses under them after a `•`, and sections
/// named in capitals.
fn parts(text: &str) -> Vec<Part> {
    fn start(parts: &mut Vec<Part>, kind: Kind, text: &str) {
        parts.push(Part {
            kind,
            text: text.to_string(),
        });
    }

    let words: Vec<&str> = text.split_whitespace().collect();
    let mut parts = vec![Part {
        kind: Kind::Head,
        text: String::new(),
    }];
    // The head is over at the second bar, which closes how the word is said.
    let mut bars = if text.contains('|') { 0 } else { 2 };
    let mut next_sense = 1;
    // In a head: whether the part of speech has been named, and how deep in brackets the
    // forms that follow it are. What comes after those is the one sense, with no number.
    let (mut named, mut depth) = (false, 0i32);
    let mut at = 0;
    while at < words.len() {
        let word = words[at];
        at += 1;
        let last = parts.last().expect("the head at least");
        let in_head = last.kind == Kind::Head;
        if bars < 2 {
            bars += usize::from(word.contains('|'));
        } else if word == "•" {
            start(&mut parts, Kind::Sub, "");
            continue;
        } else if SECTIONS.contains(&word) {
            start(&mut parts, Kind::Title, word);
            start(&mut parts, Kind::Plain, "");
            continue;
        } else if word == "PHRASAL" && words.get(at) == Some(&"VERBS") {
            at += 1;
            start(&mut parts, Kind::Title, "PHRASAL VERBS");
            start(&mut parts, Kind::Plain, "");
            continue;
        } else if SPEECH.contains(&word) && !in_head && last.text.ends_with('.') {
            // Another part of speech, with senses of its own.
            start(&mut parts, Kind::Head, word);
            (named, depth, next_sense) = (true, 0, 1);
            continue;
        } else if let Ok(number) = word.parse::<u32>()
            && (number == next_sense || number == 1)
            && at < words.len()
            && opens_a_sense(&parts, words[at])
        {
            next_sense = number + 1;
            start(&mut parts, Kind::Sense, word);
            continue;
        } else if in_head {
            if SPEECH.contains(&word) {
                named = true;
            } else if named && depth == 0 && !word.starts_with('(') && word != "&" {
                start(&mut parts, Kind::Plain, word);
                continue;
            }
            let count = |bracket| word.matches(bracket).count() as i32;
            depth += count('(') - count(')');
        }
        let last = parts.last_mut().expect("the head at least");
        if !last.text.is_empty() {
            last.text.push(' ');
        }
        last.text.push_str(word);
    }
    parts.retain(|part| !part.text.is_empty());
    parts
}

/// Whether a number here is a sense's, and not one in a sentence: it's straight after the head
/// or the end of a sentence, or what follows it starts as a sense does, with a capital or a
/// note in brackets.
fn opens_a_sense(parts: &[Part], after: &str) -> bool {
    let last = parts.last().expect("the head at least");
    last.kind == Kind::Head
        || last.text.ends_with(['.', '!', '?', ')', '|', '’', '”'])
        || after.starts_with(|first: char| first.is_uppercase() || first == '[' || first == '(')
}

/// The entry in what Wiktionary's definitions answer for a word: its English senses, or the
/// first language's that has any.
pub fn wiktionary(word: &str, json: &[u8]) -> Option<Vec<Part>> {
    let answer: serde_json::Value = serde_json::from_slice(json).ok()?;
    let languages = answer.as_object()?;
    let entries = languages
        .get("en")
        .or_else(|| languages.values().next())?
        .as_array()?;
    let mut parts = Vec::new();
    for entry in entries {
        let speech = entry["partOfSpeech"].as_str().unwrap_or_default();
        let language = entry["language"].as_str().unwrap_or_default();
        let head = match language {
            "English" | "" => format!("{word} | {}", speech.to_lowercase()),
            _ => format!("{word} | {} ({language})", speech.to_lowercase()),
        };
        parts.push(Part {
            kind: Kind::Head,
            text: head,
        });
        let senses = entry["definitions"]
            .as_array()
            .map_or(&[][..], |all| &all[..]);
        let mut number = 0;
        for sense in senses {
            let text = doc::plain_text(sense["definition"].as_str().unwrap_or_default());
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                number += 1;
                parts.push(Part {
                    kind: Kind::Sense,
                    text: format!("{number} {text}"),
                });
            }
        }
    }
    parts
        .iter()
        .any(|part| part.kind == Kind::Sense)
        .then_some(parts)
}

#[cfg(not(target_os = "macos"))]
mod mac {
    pub fn definition(_word: &str) -> Option<String> {
        None
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    type Ref = *const c_void;

    #[repr(C)]
    struct Range {
        location: isize,
        length: isize,
    }

    const UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(
            allocator: Ref,
            bytes: *const u8,
            count: isize,
            encoding: u32,
            external: u8,
        ) -> Ref;
        fn CFStringGetLength(string: Ref) -> isize;
        fn CFStringGetBytes(
            string: Ref,
            range: Range,
            encoding: u32,
            loss: u8,
            external: u8,
            buffer: *mut u8,
            room: isize,
            used: *mut isize,
        ) -> isize;
        fn CFRelease(object: Ref);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn DCSCopyTextDefinition(dictionary: Ref, text: Ref, range: Range) -> Ref;
    }

    pub fn definition(word: &str) -> Option<String> {
        // SAFETY: the bytes and their count are the word's own, each string made here is
        // released here, and the buffer handed over is as long as the room it's said to have.
        unsafe {
            let text = CFStringCreateWithBytes(
                std::ptr::null(),
                word.as_ptr(),
                word.len() as isize,
                UTF8,
                0,
            );
            if text.is_null() {
                return None;
            }
            let all = Range {
                location: 0,
                length: CFStringGetLength(text),
            };
            let found = DCSCopyTextDefinition(std::ptr::null(), text, all);
            CFRelease(text);
            if found.is_null() {
                return None;
            }
            let all = || Range {
                location: 0,
                length: CFStringGetLength(found),
            };
            let mut needed = 0;
            CFStringGetBytes(
                found,
                all(),
                UTF8,
                0,
                0,
                std::ptr::null_mut(),
                0,
                &mut needed,
            );
            let mut bytes = vec![0u8; needed as usize];
            let mut used = 0;
            CFStringGetBytes(
                found,
                all(),
                UTF8,
                0,
                0,
                bytes.as_mut_ptr(),
                needed,
                &mut used,
            );
            CFRelease(found);
            bytes.truncate(used as usize);
            String::from_utf8(bytes).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: Kind, text: &str) -> Part {
        Part {
            kind,
            text: text.to_string(),
        }
    }

    #[test]
    fn the_system_s_text_is_taken_apart() {
        let text = "buffet 1 buf·fet | bəˈfā | noun 1 a meal of several dishes: a cold buffet \
                    lunch. • a counter with 2 or 3 dishes. 2 a room selling snacks. verb (buffets) \
                    1 strike repeatedly. PHRASAL VERBS buffet about knock about. ORIGIN early \
                    18th century: from French.";
        assert_eq!(
            parts(text),
            [
                part(Kind::Head, "buffet 1 buf·fet | bəˈfā | noun"),
                part(
                    Kind::Sense,
                    "1 a meal of several dishes: a cold buffet lunch."
                ),
                part(Kind::Sub, "a counter with 2 or 3 dishes."),
                part(Kind::Sense, "2 a room selling snacks."),
                part(Kind::Head, "verb (buffets)"),
                part(Kind::Sense, "1 strike repeatedly."),
                part(Kind::Title, "PHRASAL VERBS"),
                part(Kind::Plain, "buffet about knock about."),
                part(Kind::Title, "ORIGIN"),
                part(Kind::Plain, "early 18th century: from French."),
            ]
        );
    }

    #[test]
    fn a_part_of_speech_with_one_sense_has_no_number() {
        let text = "stab | stab | verb (stabs) (, stabbing | ˈstabiNG |) [with object] thrust \
                    a knife. • make a gesture. noun 1 a thrust. 2 an attempt.";
        assert_eq!(
            parts(text),
            [
                part(
                    Kind::Head,
                    "stab | stab | verb (stabs) (, stabbing | ˈstabiNG |)"
                ),
                part(Kind::Plain, "[with object] thrust a knife."),
                part(Kind::Sub, "make a gesture."),
                part(Kind::Head, "noun"),
                part(Kind::Sense, "1 a thrust."),
                part(Kind::Sense, "2 an attempt."),
            ]
        );
    }

    #[test]
    fn wiktionary_s_answer_is_its_english_senses() {
        let json = r#"{"fr":[{"partOfSpeech":"Noun","language":"French","definitions":
            [{"definition":"nope"}]}],"en":[{"partOfSpeech":"Noun","language":"English",
            "definitions":[{"definition":"<a href=\"/wiki/plural\">plural</a> of <i>ganglion</i>"},
            {"definition":""}]}]}"#;
        assert_eq!(
            wiktionary("ganglia", json.as_bytes()).unwrap(),
            [
                part(Kind::Head, "ganglia | noun"),
                part(Kind::Sense, "1 plural of ganglion"),
            ]
        );
        assert_eq!(wiktionary("x", br#"{"en":[]}"#), None);
        assert_eq!(wiktionary("x", b"not json"), None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_system_has_common_words() {
        let entry = system("serendipity").expect("the system's dictionary has it");
        assert_eq!(entry[0].kind, Kind::Head);
        assert!(entry[0].text.starts_with("serendipity"), "{entry:?}");
        assert_eq!(system("qwzxqq"), None);
    }
}

//! The search in Settings. Every setting, section and page is an [`Entry`]; a query finds
//!
//! - **matches**: each of its words starts a word of the entry's title, section, text or
//!   keywords. One letter wrong is put right.
//! - **related** entries: their topics have the word, or mean something like it, by the word
//!   vectors built into the app ([`words`]). Nothing is downloaded, and no model runs.

mod words;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use words::{Vector, Words, likeness};

/// How near an entry has to be to be related. Measured on 144 searches, with words that were not
/// among the topics then, and 51 that have nothing to do with Settings ("crossword"): 0.27 finds
/// 3 % more, and something for three times as many of the latter.
const RELATED: f32 = 0.36;
/// The same when there are matches: then only what is clearly related is of use.
const RELATED_TO_MATCHES: f32 = 0.55;
/// Related entries shown for a query, at most.
const MAX_RELATED: usize = 5;
/// Words that say nothing about what is looked for, when others do.
const FILLER: &[&str] = &[
    "a",
    "am",
    "an",
    "and",
    "any",
    "are",
    "as",
    "at",
    "be",
    "by",
    "can",
    "change",
    "choose",
    "do",
    "does",
    "for",
    "from",
    "get",
    "have",
    "how",
    "i",
    "if",
    "in",
    "is",
    "it",
    "its",
    "just",
    "know",
    "let",
    "make",
    "me",
    "my",
    "need",
    "not",
    "of",
    "on",
    "or",
    "our",
    "pistachio",
    "please",
    "s",
    "set",
    "setting",
    "settings",
    "should",
    "so",
    "some",
    "something",
    "t",
    "that",
    "the",
    "them",
    "then",
    "there",
    "they",
    "this",
    "to",
    "turn",
    "use",
    "want",
    "was",
    "we",
    "what",
    "when",
    "where",
    "which",
    "while",
    "will",
    "with",
    "would",
    "you",
    "your",
];

/// Something in Settings that can be found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub title: String,
    /// The section it is in, if that has a title and isn't the entry itself.
    pub section: String,
    /// The page it is on; empty when it is a page itself.
    pub page: String,
    /// The text below the title.
    pub text: String,
    /// Words it shows that are not in its texts (a menu's choices, the names in a list).
    pub keywords: Vec<String>,
    /// What else it is about: found as related.
    pub topics: Vec<String>,
    /// A line that says what it is about, found as the topics are.
    pub about: String,
}

/// An entry that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Its index in the entries.
    pub entry: usize,
    /// Found by what it is about, not by its words.
    pub related: bool,
    /// The keyword or topic it was found by, if it was one: to show, as it is not in the texts.
    pub keyword: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// Matches first, the best first in each kind.
    pub hits: Vec<Hit>,
    /// The words looked for, with typos put right: for [`matched`] and [`excerpt`].
    pub words: Vec<String>,
}

pub struct Index {
    entries: Vec<Entry>,
    prepared: Vec<Prepared>,
    words: Words,
    /// Every word of the entries, and what it means.
    vectors: HashMap<String, Option<Vector>>,
}

/// An entry's words, by where they are.
struct Prepared {
    title: Vec<String>,
    section: Vec<String>,
    page: Vec<String>,
    text: Vec<String>,
    keywords: Vec<String>,
    topics: Vec<String>,
    /// The title and each keyword, for a query that is one of them.
    phrases: Vec<String>,
}

impl Prepared {
    fn new(entry: &Entry) -> Self {
        let all =
            |list: &[String]| -> Vec<String> { list.iter().flat_map(|text| split(text)).collect() };
        Self {
            title: split(&entry.title),
            section: split(&entry.section),
            page: split(&entry.page),
            text: split(&entry.text),
            keywords: all(&entry.keywords),
            topics: all(&entry.topics)
                .into_iter()
                .chain(split(&entry.about))
                .collect(),
            phrases: std::iter::once(&entry.title)
                .chain(&entry.keywords)
                .map(|phrase| split(phrase).join(" "))
                .collect(),
        }
    }

    /// What says most about the entry itself.
    fn own(&self) -> impl Iterator<Item = &String> {
        [&self.title, &self.section, &self.keywords, &self.topics]
            .into_iter()
            .flatten()
    }

    fn all(&self) -> impl Iterator<Item = &String> {
        self.own().chain(&self.text)
    }

    /// How well `word` matches: the best place it is in, a whole word before the start of one.
    fn matches(&self, word: &str) -> u32 {
        let title = if self.page.is_empty() { 100 } else { 90 };
        [
            (&self.title, title),
            (&self.section, 70),
            (&self.page, 60),
            (&self.keywords, 50),
            (&self.text, 40),
        ]
        .into_iter()
        .filter_map(|(words, points)| {
            if words.iter().any(|w| w == word) {
                Some(points)
            } else {
                words
                    .iter()
                    .any(|w| w.starts_with(word))
                    .then_some(points * 4 / 5)
            }
        })
        .max()
        .unwrap_or(0)
    }
}

impl Index {
    pub fn new(entries: Vec<Entry>) -> Self {
        let words = Words::load();
        let prepared: Vec<_> = entries.iter().map(Prepared::new).collect();
        let mut vectors = HashMap::new();
        for word in prepared.iter().flat_map(Prepared::all) {
            if !vectors.contains_key(word) {
                let vector = (!FILLER.contains(&&**word))
                    .then(|| words.vector(word))
                    .flatten();
                vectors.insert(word.clone(), vector);
            }
        }
        Self {
            entries,
            prepared,
            words,
            vectors,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn search(&self, query: &str) -> Found {
        let mut words = split(query);
        if words.iter().any(|word| !FILLER.contains(&&**word)) {
            words.retain(|word| !FILLER.contains(&&**word));
        }
        let mut seen = HashSet::new();
        words.retain(|word| seen.insert(word.clone()));
        if words.is_empty() {
            return Found::default();
        }
        for word in &mut words {
            if let Some(right) = self.without_typo(word) {
                *word = right;
            }
        }

        let phrase = words.join(" ");
        let mut matches: Vec<(u32, usize)> = Vec::new();
        let mut others = Vec::new();
        for (index, entry) in self.prepared.iter().enumerate() {
            let worst = words.iter().map(|word| entry.matches(word)).min();
            let points = if entry.phrases.contains(&phrase) {
                worst.max(Some(95))
            } else {
                worst
            };
            match points {
                Some(points) if points > 0 => matches.push((points, index)),
                _ => others.push(index),
            }
        }
        // Stable: entries as good as each other stay in the order of the pages.
        matches.sort_by_key(|(points, _)| std::cmp::Reverse(*points));

        let meanings = self.meanings(&words);
        let related = self.related(&words, &meanings, &others, !matches.is_empty());
        let none = vec![None; words.len()];
        let hits = matches
            .into_iter()
            .map(|(_, entry)| Hit {
                entry,
                related: false,
                keyword: self.keyword(&words, &none, entry),
            })
            .chain(related.into_iter().map(|entry| Hit {
                entry,
                related: true,
                keyword: self.keyword(&words, &meanings, entry),
            }))
            .collect();
        Found { hits, words }
    }

    /// What each of `words` means, if that is known.
    fn meanings(&self, words: &[String]) -> Vec<Option<Vector>> {
        words
            .iter()
            .map(|word| {
                // The start of a word that is still being typed means nothing yet.
                let whole = self.words.knows(word) || !self.starts_a_word(word);
                (whole && word.len() > 2)
                    .then(|| self.words.vector(word))
                    .flatten()
            })
            .collect()
    }

    /// The keyword or topic of an entry that has most of `words`, or means most like them;
    /// `None` when its title or section does so as well.
    fn keyword(
        &self,
        words: &[String],
        meanings: &[Option<Vector>],
        index: usize,
    ) -> Option<String> {
        let has = |phrase: &[String]| -> f32 {
            words
                .iter()
                .zip(meanings)
                .map(|(word, meaning)| {
                    if phrase.iter().any(|own| own.starts_with(&**word)) {
                        return 1.;
                    }
                    meaning.as_ref().map_or(0., |meaning| {
                        phrase
                            .iter()
                            .filter_map(|own| self.vectors.get(own)?.as_ref())
                            .map(|vector| likeness(meaning, vector))
                            .fold(0., f32::max)
                    })
                })
                .sum()
        };
        let entry = &self.entries[index];
        let shown = &self.prepared[index];
        let mut most = has(&shown.title).max(has(&shown.section));
        let mut best = None;
        for phrase in entry.keywords.iter().chain(&entry.topics) {
            let this = has(&split(phrase));
            if this > most {
                (most, best) = (this, Some(phrase));
            }
        }
        best.cloned()
    }

    /// Of the entries `among`, those about something like `words`, the nearest first.
    fn related(
        &self,
        words: &[String],
        meanings: &[Option<Vector>],
        among: &[usize],
        matched: bool,
    ) -> Vec<usize> {
        // What one or two letters may become is anyone's guess.
        if words.iter().all(|word| word.len() < 3) {
            return Vec::new();
        }
        #[expect(clippy::cast_precision_loss, reason = "a few words")]
        let count = words.len() as f32;
        let mut near: Vec<(f32, usize)> = among
            .iter()
            .filter_map(|&index| {
                let each = self.nearness(words, meanings, index);
                // Beside matches, one word in common is not enough: "dark mode" has nothing to
                // do with "Chat mode".
                let about_all = each.iter().all(|nearness| *nearness >= RELATED);
                (!matched || about_all).then(|| (each.iter().sum::<f32>() / count, index))
            })
            .collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Nothing far behind the best.
        let best = near.first().map_or(0., |(nearness, _)| *nearness);
        let least = if matched { RELATED_TO_MATCHES } else { RELATED }.max(best * 0.7);
        near.into_iter()
            .take_while(|(nearness, _)| *nearness >= least)
            .take(MAX_RELATED)
            .map(|(_, index)| index)
            .collect()
    }

    /// How near an entry is to each of `words`: 1 to one that is a topic of it.
    fn nearness(&self, words: &[String], meanings: &[Option<Vector>], index: usize) -> Vec<f32> {
        let entry = &self.prepared[index];
        let likest = |meaning: &Vector, of: &mut dyn Iterator<Item = &String>| {
            of.filter_map(|word| self.vectors.get(word)?.as_ref())
                .map(|vector| likeness(meaning, vector))
                .fold(0., f32::max)
        };
        words
            .iter()
            .zip(meanings)
            .map(|(word, meaning)| {
                // A word that is still being typed may be the start of any of these.
                let typing = word.len() > 2 && !self.words.knows(word);
                if entry
                    .all()
                    .any(|own| own == word || typing && own.starts_with(&**word))
                {
                    return 1.;
                }
                let Some(meaning) = meaning else { return 0. };
                // The text also says things in passing.
                likest(meaning, &mut entry.own()).max(0.8 * likest(meaning, &mut entry.text.iter()))
            })
            .collect()
    }

    fn starts_a_word(&self, word: &str) -> bool {
        self.vectors.keys().any(|known| known.starts_with(word))
            || self
                .prepared
                .iter()
                .any(|entry| entry.page.iter().any(|known| known.starts_with(word)))
    }

    /// The word of the entries that `word` is with one letter wrong, missing or too many, or two
    /// swapped; `None` when it is a word as it is.
    fn without_typo(&self, word: &str) -> Option<String> {
        if word.chars().count() < 4 || self.words.knows(word) || self.starts_a_word(word) {
            return None;
        }
        let mut near: Vec<_> = self
            .vectors
            .keys()
            .filter(|known| one_typo_apart(word, known))
            .collect();
        near.sort();
        near.first().map(|known| (*known).clone())
    }
}

/// The words of `text`, in lower case.
fn split(text: &str) -> Vec<String> {
    ranges(text)
        .map(|range| text[range].to_lowercase())
        .collect()
}

/// Where the words of `text` are: runs of letters and digits.
fn ranges(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut rest = 0;
    std::iter::from_fn(move || {
        let start = rest + text[rest..].find(char::is_alphanumeric)?;
        let end = text[start..]
            .find(|c: char| !c.is_alphanumeric())
            .map_or(text.len(), |length| start + length);
        rest = end;
        Some(start..end)
    })
}

/// The parts of `text` that `words` (of [`Found`]) match: to show in color.
pub fn matched(text: &str, words: &[String]) -> Vec<Range<usize>> {
    ranges(text)
        .filter_map(|range| {
            let lower = text[range.clone()].to_lowercase();
            let letters = words
                .iter()
                .filter(|word| lower.starts_with(&***word))
                .map(|word| word.chars().count())
                .max()?;
            let length = text[range.clone()]
                .char_indices()
                .nth(letters)
                .map_or(range.len(), |(at, _)| at);
            Some(range.start..range.start + length)
        })
        .collect()
}

/// `text` from its first sentence that `words` match, so that a single line shows why it was
/// found.
pub fn excerpt<'a>(text: &'a str, words: &[String]) -> &'a str {
    let Some(first) = matched(text, words).first().map(|range| range.start) else {
        return text;
    };
    let start = text[..first].rfind(". ").map_or(0, |at| at + 2);
    text[start..].trim_start()
}

fn one_typo_apart(a: &str, b: &str) -> bool {
    let (a, b): (Vec<_>, Vec<_>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[same..], &b[same..]);
    let after = |list: &[char], count: usize| list.get(count..).map(<[char]>::to_vec);
    after(a, 1).unwrap_or_default() == after(b, 1).unwrap_or_default()
        || after(a, 1).is_some_and(|a| a == b)
        || after(b, 1).is_some_and(|b| a == b)
        || matches!((a, b), ([a0, a1, a @ ..], [b0, b1, b @ ..]) if a0 == b1 && a1 == b0 && a == b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn entry(
        page: &str,
        section: &str,
        title: &str,
        text: &str,
        keywords: &str,
        topics: &str,
    ) -> Entry {
        let list = |text: &str| {
            text.split(", ")
                .filter(|word| !word.is_empty())
                .map(Into::into)
                .collect()
        };
        Entry {
            title: title.into(),
            section: section.into(),
            page: page.into(),
            text: text.into(),
            keywords: list(keywords),
            topics: list(topics),
            about: String::new(),
        }
    }

    fn index() -> Index {
        Index::new(vec![
            entry(
                "General",
                "Appearance",
                "Theme",
                "",
                "dark mode, light mode",
                "colors",
            ),
            entry(
                "General",
                "Appearance",
                "Text size",
                "Scales the whole interface.",
                "",
                "font, zoom",
            ),
            entry(
                "General",
                "Log file",
                "Keep a log file",
                "Notes errors. Also an SSH connection dropping.",
                "",
                "debug",
            ),
            entry(
                "General",
                "Background chats",
                "Notifications",
                "When a chat finishes.",
                "",
                "alert",
            ),
            entry(
                "",
                "",
                "SSH connections",
                "Run pi on other machines.",
                "",
                "remote, server",
            ),
            entry("SSH connections", "", "Saved connections", "", "", "host"),
            entry(
                "pi & models",
                "",
                "Connected models",
                "The servers in models.json.",
                "Ollama",
                "ssh, remote",
            ),
            entry(
                "",
                "",
                "Sandboxing & Security",
                "What the agent can do.",
                "",
                "permissions, protect, malware",
            ),
        ])
    }

    /// The titles found: the matches, and the related ones.
    fn search(query: &str) -> (Vec<String>, Vec<String>) {
        let index = index();
        let found = index.search(query);
        let titles = |related| {
            found
                .hits
                .iter()
                .filter(|hit| hit.related == related)
                .map(|hit| index.entries()[hit.entry].title.clone())
                .collect()
        };
        (titles(false), titles(true))
    }

    #[test]
    fn titles_come_before_texts_and_related_ones_last() {
        let (matches, related) = search("ssh");
        assert_eq!(
            matches,
            ["SSH connections", "Saved connections", "Keep a log file"]
        );
        assert_eq!(related, ["Connected models"]);
    }

    #[test]
    fn keywords_match_and_a_whole_one_comes_first() {
        assert_eq!(search("dark mode").0[0], "Theme");
        assert_eq!(search("ollama").0, ["Connected models"]);
    }

    #[test]
    fn related_by_meaning() {
        // None of these words is in the entries.
        assert_eq!(
            search("ransomware").1.first().map(String::as_str),
            Some("Sandboxing & Security")
        );
        assert_eq!(
            search("typeface").1.first().map(String::as_str),
            Some("Text size")
        );
        for nonsense in ["banana", "wedding", "volcano", "zzxqy", "østers", "?!", ""] {
            assert_eq!(search(nonsense), (vec![], vec![]), "{nonsense}");
        }
    }

    #[test]
    fn a_word_being_typed_relates_to_nothing_else() {
        let (matches, related) = search("notif");
        assert_eq!(matches, ["Notifications"]);
        assert_eq!(related, Vec::<String>::new());
    }

    #[test]
    fn typos_are_put_right() {
        for typo in [
            "notificatons",
            "notificatiosn",
            "notificationss",
            "notificetions",
        ] {
            assert_eq!(search(typo).0, ["Notifications"], "{typo}");
        }
        assert_eq!(index().search("notificatons").words, ["notifications"]);
    }

    #[test]
    fn what_matched_is_shown() {
        let words = vec!["ssh".to_owned(), "mod".to_owned()];
        assert_eq!(
            matched("An SSH host's models, unmodified", &words),
            [3..6, 14..17]
        );
        assert_eq!(matched("Ærø", &["ær".to_owned()]).first(), Some(&(0..3)));
        assert_eq!(
            excerpt("Notes errors. Also an SSH connection.", &words),
            "Also an SSH connection."
        );
        assert_eq!(
            excerpt("Notes errors. Nothing else.", &words),
            "Notes errors. Nothing else."
        );
    }
}

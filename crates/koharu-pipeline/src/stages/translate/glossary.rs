//! A series' glossary: how its names are written in the translation, and what
//! else its translator should know, which its volumes share; and the names to
//! propose for one, found in volumes already translated.

use std::{borrow::Cow, cmp::Reverse, collections::HashMap, ops::Range};

use icu_properties::{CodePointMapData, props::Script};
use serde::{Deserialize, Serialize};

/// What the user settled for a series, for every page translated from then on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct Glossary {
    pub terms: Vec<Term>,
    /// The user's own words to the translator, such as who calls whom what.
    pub notes: String,
}

impl Glossary {
    /// The terms with both sides, longer sources first, so a name comes before
    /// a shorter one inside it.
    pub(super) fn complete(&self) -> Vec<&Term> {
        let mut terms: Vec<&Term> = (self.terms.iter())
            .filter(|term| !term.source.trim().is_empty() && !term.target.trim().is_empty())
            .collect();
        terms.sort_by_key(|term| Reverse(term.source.chars().count()));
        terms
    }

    /// What the system prompt says of it: the complete terms and the notes;
    /// `None` when it has neither.
    pub(super) fn constraints(&self) -> Option<String> {
        let terms: Vec<String> = (self.complete().into_iter())
            .map(|term| format!("{} -> {}", term.source, term.target))
            .collect();
        let mut lines = Vec::new();
        if !terms.is_empty() {
            let terms = terms.join("; ");
            lines.push(format!("[Hard Constraint] Terminology mapping: {terms}"));
        }
        let notes = self.notes.trim();
        if !notes.is_empty() {
            lines.push(format!("[Note] {notes}"));
        }
        let numbered = (lines.iter().enumerate()).map(|(at, line)| format!("\n{}. {line}", at + 1));
        (!lines.is_empty()).then(|| format!("[Constraints]{}", numbered.collect::<String>()))
    }
}

/// A name or another term, and how it's written in the translation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct Term {
    pub source: String,
    pub target: String,
}

/// Whether `source` holds one of `terms`, longer sources first, that
/// `translation` hasn't as it's settled, in whatever case.
pub(super) fn contradicts(terms: &[&Term], source: &str, translation: &str) -> bool {
    let mut rest = Cow::Borrowed(source);
    terms.iter().any(|term| {
        if !rest.contains(&term.source) {
            return false;
        }
        // A shorter name inside this one isn't there on its own.
        rest = rest.replace(&term.source, "\n").into();
        !(translation.to_lowercase()).contains(&term.target.to_lowercase())
    })
}

/// A name translated pages hold, and each way they write it, the most used
/// first.
#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
pub struct FoundName {
    pub source: String,
    pub spellings: Vec<Spelling>,
}

/// A way a name is written, and how many texts write it so.
#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
pub struct Spelling {
    pub target: String,
    pub texts: u32,
}

/// The most names found in one go.
const NAMES: usize = 200;
/// The longest piece of a source, in characters.
const PIECE: usize = 8;

/// A capitalised word of the translations.
#[derive(Default)]
struct Word {
    /// The texts it's in.
    texts: Vec<usize>,
    /// Whether it's ever inside a sentence, where only a name is capitalised.
    inside: bool,
}

/// The names in `texts`, each a source and its translation, the most used
/// first: each capitalised word of the translations with the piece of the
/// sources it goes with most, by the Dice coefficient, as Smadja's Champollion
/// pairs collocations, and the words beside it that are of that piece too.
/// What one piece is written as are its spellings.
#[must_use]
pub fn find_names<'t>(texts: impl IntoIterator<Item = (&'t str, &'t str)>) -> Vec<FoundName> {
    let mut ids: HashMap<&str, usize> = HashMap::new();
    // By a piece's id: the piece, how many texts hold it, and the last one.
    let mut pieces: Vec<(&str, u32, usize)> = Vec::new();
    // The ids of each text's pieces.
    let mut held: Vec<Vec<usize>> = Vec::new();
    // Each text, and where its translation's capitalised words are.
    let mut read: Vec<(&str, &str, Vec<Range<usize>>)> = Vec::new();
    let mut words: HashMap<&str, Word> = HashMap::new();
    let mut lower: HashMap<&str, usize> = HashMap::new();
    for (text, (source, translation)) in texts.into_iter().enumerate() {
        let mut here = Vec::new();
        for_each_piece(source, |piece| {
            let id = *ids.entry(piece).or_insert_with(|| {
                pieces.push((piece, 0, usize::MAX));
                pieces.len() - 1
            });
            let (_, count, last) = &mut pieces[id];
            if *last != text {
                *last = text;
                *count += 1;
                here.push(id);
            }
        });
        held.push(here);
        let mut capitals = Vec::new();
        for (at, word) in split(translation) {
            if !word.starts_with(char::is_uppercase) {
                *lower.entry(word).or_default() += 1;
                continue;
            }
            // One the source has itself is copied, not translated from a piece.
            if source.contains(word) {
                continue;
            }
            let found = words.entry(word).or_default();
            if found.texts.last() != Some(&text) {
                found.texts.push(text);
            }
            let before = translation[..at].trim_end_matches(' ');
            found.inside |= before
                .ends_with(|c: char| c.is_alphanumeric() || matches!(c, ',' | ';' | '-' | '–'));
            capitals.push(at..at + word.len());
        }
        read.push((source, translation, capitals));
    }

    // How many of a word's texts hold each piece, and the pieces they hold.
    let mut together = vec![0u32; pieces.len()];
    let mut near: Vec<usize> = Vec::new();
    // The piece each word is of.
    let mut homes: HashMap<&str, &str> = HashMap::new();
    let is_name = |word: &str| {
        let Word { texts, inside } = &words[word];
        let lower = lower.get(word.to_lowercase().as_str()).copied();
        *inside && word.chars().nth(1).is_some() && lower.unwrap_or_default() * 9 <= texts.len()
    };
    for (&word, Word { texts, .. }) in &words {
        if !is_name(word) {
            continue;
        }
        for id in near.drain(..) {
            together[id] = 0;
        }
        for &id in texts.iter().flat_map(|&text| &held[text]) {
            if together[id] == 0 {
                near.push(id);
            }
            together[id] += 1;
        }
        let dice = |id: usize| {
            f64::from(2 * together[id]) / (texts.len() as f64 + f64::from(pieces[id].1))
        };
        let length = |id: usize| pieces[id].0.chars().count();
        let best = near.iter().copied().max_by(|&a, &b| {
            (dice(a).total_cmp(&dice(b)))
                .then_with(|| (length(a), pieces[a].0).cmp(&(length(b), pieces[b].0)))
        });
        let Some(mut best) = best else {
            continue;
        };
        // A part of a name can score above the whole of it, which a text now
        // and then shortens or misreads.
        while let Some(longer) = (near.iter().copied())
            .filter(|&id| {
                f64::from(together[id]) >= 0.85 * f64::from(together[best])
                    && pieces[id].0.contains(pieces[best].0)
                    && length(id) == length(best) + 1
            })
            .max_by_key(|&id| (together[id], pieces[id].0))
        {
            best = longer;
        }
        if f64::from(together[best]) < 0.6 * texts.len() as f64 {
            continue;
        }
        // One letter is seldom a whole name: お富 starts in another script, and
        // 八ツ橋 two letters before.
        let mut piece = pieces[best].0;
        for _ in 0..if length(best) == 1 { 2 } else { 0 } {
            let mut longer: HashMap<&str, u32> = HashMap::new();
            for &text in texts {
                let source = read[text].0;
                let before = source.find(piece).and_then(|at| {
                    let (from, letter) = source[..at].char_indices().next_back()?;
                    letter
                        .is_alphabetic()
                        .then(|| &source[from..at + piece.len()])
                });
                if let Some(before) = before {
                    *longer.entry(before).or_default() += 1;
                }
            }
            let most = longer
                .into_iter()
                .max_by_key(|&(longer, texts)| (texts, longer));
            match most {
                Some((longer, texts)) if f64::from(texts) >= 0.85 * f64::from(together[best]) => {
                    piece = longer;
                }
                _ => break,
            }
        }
        homes.insert(word, piece);
    }

    // Each piece's spellings, and how many texts write each.
    let mut names: HashMap<&str, HashMap<&str, u32>> = HashMap::new();
    for (&word, &home) in &homes {
        // Of the piece too, or of none and yet no ordinary word.
        let part = |beside: &str| match homes.get(beside) {
            Some(other) => home.contains(other),
            None => is_name(beside),
        };
        let mut written: HashMap<&str, u32> = HashMap::new();
        for &text in &words[word].texts {
            let (source, translation, capitals) = &read[text];
            let at = (capitals.iter()).position(|at| translation[at.clone()] == *word);
            let Some(at) = at.filter(|_| source.contains(home)) else {
                continue;
            };
            let Range { mut start, mut end } = capitals[at];
            for before in capitals[..at].iter().rev() {
                if translation[before.end..start] != *" " || !part(&translation[before.clone()]) {
                    break;
                }
                start = before.start;
            }
            for after in &capitals[at + 1..] {
                if translation[end..after.start] != *" " || !part(&translation[after.clone()]) {
                    break;
                }
                end = after.end;
            }
            *written.entry(&translation[start..end]).or_default() += 1;
        }
        let spellings = names.entry(home).or_default();
        for (whole, texts) in written {
            // Each of its words finds it.
            let most = spellings.entry(whole).or_default();
            *most = texts.max(*most);
        }
    }

    let mut found: Vec<(u32, FoundName)> = (names.into_iter())
        .filter_map(|(source, spellings)| {
            let texts: u32 = spellings.values().sum();
            let all = || read.iter().filter(|text| text.0.contains(source)).count();
            // Too few are chance, and a piece mostly translated otherwise isn't
            // the name, least of all one letter, which is a part of other words.
            let share = if source.chars().nth(1).is_some() {
                0.3
            } else {
                0.7
            };
            if texts < 4 || f64::from(texts) < share * all() as f64 {
                return None;
            }
            let mut spellings: Vec<Spelling> = (spellings.into_iter())
                .map(|(target, texts)| Spelling {
                    target: target.to_owned(),
                    texts,
                })
                .collect();
            spellings.sort_by(|a, b| (b.texts.cmp(&a.texts)).then_with(|| a.target.cmp(&b.target)));
            // One used once beside others is a slip or half a name.
            let most = spellings[0].texts;
            spellings.retain(|spelling| spelling.texts >= most.min(2));
            let source = source.to_owned();
            Some((texts, FoundName { source, spellings }))
        })
        .collect();
    found.sort_by(|(a, one), (b, other)| b.cmp(a).then_with(|| one.source.cmp(&other.source)));
    found.truncate(NAMES);
    found.into_iter().map(|(_, name)| name).collect()
}

/// Gives `each` every piece of `source`, up to `PIECE` characters of one
/// script: of Han, or of two and more kana or Hangul, one of which is no name.
fn for_each_piece<'t>(source: &'t str, mut each: impl FnMut(&'t str)) {
    let scripts = CodePointMapData::<Script>::new();
    let mut run = None;
    // Where each character of the run starts.
    let mut starts: Vec<usize> = Vec::new();
    // One past the end ends the last run.
    for (at, c) in source.char_indices().chain([(source.len(), ' ')]) {
        let script = match (scripts.get(c), run) {
            // As 関ヶ原 has it.
            _ if c == 'ヶ' => Some(Script::Han),
            (script @ (Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul), _) => {
                Some(script)
            }
            // A letter of several scripts, as ー and 〆 are, is of the one
            // it's in.
            (Script::Common, run) if c.is_alphabetic() => run,
            _ => None,
        };
        if script != run {
            starts.push(at);
            let least = if run == Some(Script::Han) { 1 } else { 2 };
            for from in 0..starts.len() - 1 {
                for to in (from + least)..starts.len().min(from + PIECE + 1) {
                    each(&source[starts[from]..starts[to]]);
                }
            }
            starts.clear();
            run = script;
        }
        if run.is_some() {
            starts.push(at);
        }
    }
}

/// The words of `text`, letters with an apostrophe between them or none, and
/// where each starts.
fn split(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        at += text[at..].find(char::is_alphabetic)?;
        let mut end = at;
        let letters = |from: usize| {
            let rest = &text[from..];
            rest.find(|c: char| !c.is_alphabetic())
                .unwrap_or(rest.len())
        };
        loop {
            end += letters(end);
            let Some(apostrophe) = text[end..]
                .chars()
                .next()
                .filter(|c| matches!(c, '\'' | '’'))
            else {
                break;
            };
            let next = end + apostrophe.len_utf8();
            if letters(next) == 0 {
                break;
            }
            end = next;
        }
        let word = (at, &text[at..end]);
        at = end;
        Some(word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_with_the_pieces_they_translate() {
        let mut texts = Vec::new();
        for (source, spellings) in [
            ("月影", ["Tsukikage", "Tsukikague"]),
            ("虎鉄之進", ["Kotetsunoshin"; 2]),
            ("お雪", ["Oyuki"; 2]),
        ] {
            let [first, second] = spellings;
            texts.extend([
                (format!("{source}が来た"), format!("Then {first} came.")),
                (format!("おい、{source}！"), format!("Hey, {first}!")),
                (format!("{source}は強い"), format!("But {first} is strong.")),
                (format!("{source}の家だ"), format!("The house of {first}.")),
                (format!("また{source}か"), format!("You again, {second}?")),
                (format!("{source}、待て"), format!("Wait, {second}!")),
            ]);
        }
        // A name of two words, the first of which is one alone too.
        for _ in 0..6 {
            texts.push(("青葉太郎だ".to_owned(), "It's Aoba Taro.".to_owned()));
            texts.push(("青葉、来い".to_owned(), "Come, Aoba.".to_owned()));
        }
        // A part of the name goes with it more often than the whole does.
        texts.push(("虎鉄さん".to_owned(), "Kotetsunoshin again.".to_owned()));
        let mark = ("発売 Scans".to_owned(), "On sale, Scans".to_owned());
        texts.extend(vec![mark; 6]);
        // A word that only starts sentences is none, however often it goes with one.
        let start = ("猫は強い".to_owned(), "But cats are strong.".to_owned());
        texts.extend(vec![start; 2]);
        let spelling = |target: &str, texts| Spelling {
            target: target.to_owned(),
            texts,
        };
        let name = |source: &str, spellings| FoundName {
            source: source.to_owned(),
            spellings,
        };
        assert_eq!(
            find_names(texts.iter().map(|(source, text)| (&**source, &**text))),
            [
                name("青葉", vec![spelling("Aoba", 12)]),
                name("お雪", vec![spelling("Oyuki", 6)]),
                name(
                    "月影",
                    vec![spelling("Tsukikage", 4), spelling("Tsukikague", 2)]
                ),
                name("虎鉄之進", vec![spelling("Kotetsunoshin", 6)]),
                name("青葉太郎", vec![spelling("Aoba Taro", 6)]),
            ]
        );
    }
}

//! The translations of a page placed again where they're in trouble: letters
//! covering another text's, or drawn far smaller or larger than the page's, or
//! standing as a column of single words.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use koharu_renderer::Renderer;
use koharu_scene::{Block, Content, LayerId, PageId, Project, Role, Text};
use kurbo::{Rect, Vec2};
use rayon::prelude::*;
use serde::Deserialize;

use super::{size, texts};
use crate::stages::writable;

/// Of the smaller text's lines, how much of them another's may cover: their
/// boxes hold air that tight lettering shares.
const COVERED: f64 = 0.05;
/// Of the page's median size and of its source's, a text drawn under both is
/// too small.
const SMALL: f64 = 0.6;
const SHRUNK: f64 = 0.8;
/// Of the larger of them, a text outside a balloon drawn over it is too large.
const LARGE: f64 = 2.0;

/// What a translation's lettering may have wrong.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// Its letters cover another text's, or another's cover them.
    Covered,
    /// It's drawn far smaller than its page's texts and its source.
    Small,
    /// Outside a balloon, it's drawn far larger than them.
    Large,
    /// It stands as a tall column of one word to a line.
    Column,
}

struct Set<'p> {
    id: LayerId,
    block: &'p Block,
    /// Its balloon.
    balloon: Option<LayerId>,
    text: Text,
}

/// The translations of `page` in any trouble of `kinds`, as they're placed
/// again, with those that share a balloon with one too small; none when that
/// leaves as many in it, or puts more in trouble of any kind. Their wording and
/// style stay, and a locked or hidden one is left.
pub(super) fn refit(
    project: &Project,
    page: PageId,
    kinds: &[Trouble],
) -> Result<Vec<(LayerId, Text)>> {
    let mut sets = Vec::new();
    for (id, block) in project.blocks(page)? {
        let (_, holder) = project.parent(id)?;
        if let Some(text) = &block.translation
            && !text.content.text().trim().is_empty()
            && project.layer(id)?.visible
        {
            sets.push(Set {
                id,
                block,
                balloon: holder
                    .filter(|holder| matches!(holder.content, Content::Balloon(_)))
                    .map(|holder| holder.id),
                text: text.clone(),
            });
        }
    }
    let found = troubled(project, &sets)?;
    let before = of(&found, kinds);
    let Some(&first) = before.first() else {
        return Ok(Vec::new());
    };
    let small = match kinds.contains(&Trouble::Small) {
        true => of(&found, &[Trouble::Small]),
        false => BTreeSet::new(),
    };
    let target = sets[first].text.language.clone();
    let shared: BTreeSet<LayerId> = small.iter().filter_map(|&at| sets[at].balloon).collect();
    let words: Vec<(LayerId, String)> = (sets.iter().enumerate())
        .filter(|(at, set)| {
            before.contains(at) || set.balloon.is_some_and(|balloon| shared.contains(&balloon))
        })
        .filter(|(_, set)| set.text.language == target && writable(project, set.id).is_some())
        .map(|(_, set)| (set.id, set.text.content.text()))
        .collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let placed = texts(project, page, &words, &target, true)?;
    let mut by_id: HashMap<LayerId, Text> = placed.iter().cloned().collect();
    for set in &mut sets {
        if let Some(text) = by_id.remove(&set.id) {
            set.text = text;
        }
    }
    let left = troubled(project, &sets)?;
    let all = |found: &BTreeSet<(usize, Trouble)>| -> usize {
        found
            .iter()
            .map(|(at, _)| at)
            .collect::<BTreeSet<_>>()
            .len()
    };
    Ok(
        match of(&left, kinds).len() < before.len() && all(&left) <= all(&found) {
            true => placed,
            false => Vec::new(),
        },
    )
}

/// The places of those `found` in any trouble of `kinds`.
fn of(found: &BTreeSet<(usize, Trouble)>, kinds: &[Trouble]) -> BTreeSet<usize> {
    (found.iter())
        .filter(|(_, kind)| kinds.contains(kind))
        .map(|(at, _)| *at)
        .collect()
}

/// Those of `sets` in trouble, by their place among them, each with what it is.
fn troubled(project: &Project, sets: &[Set]) -> Result<BTreeSet<(usize, Trouble)>> {
    let drawn: Vec<(Vec<Rect>, f64)> = sets
        .par_iter()
        .map(|set| {
            let laid = Renderer::get().layout(project, set.id, &set.text)?;
            Ok(laid.map_or_else(Default::default, |laid| {
                let size = laid.runs.iter().map(|run| f64::from(run.size));
                (
                    size::onto(&laid.lines, set.text.transform, Vec2::ZERO),
                    size.fold(0.0, f64::max),
                )
            }))
        })
        .collect::<Result<_>>()?;
    let mut found = BTreeSet::new();
    let area = |lines: &[Rect]| lines.iter().map(Rect::area).sum::<f64>();
    for (a, (one, _)) in drawn.iter().enumerate() {
        for (b, (other, _)) in drawn.iter().enumerate().skip(a + 1) {
            let shared: f64 = (one.iter())
                .flat_map(|line| other.iter().map(move |over| line.intersect(*over).area()))
                .sum();
            if shared > COVERED * area(one).min(area(other)) {
                found.extend([(a, Trouble::Covered), (b, Trouble::Covered)]);
            }
        }
    }
    let page = size::median(
        (sets.iter().zip(&drawn))
            .filter(|(set, _)| set.block.role == Role::Text)
            .map(|(_, (_, size))| *size)
            .collect(),
    );
    for (at, (set, (_, size))) in sets.iter().zip(&drawn).enumerate() {
        let (Role::Text, Some(page)) = (set.block.role, page) else {
            continue;
        };
        let own = set.block.source.style.chars.size.unwrap_or(page);
        if *size < SMALL * page && *size < SHRUNK * own {
            found.insert((at, Trouble::Small));
        }
        if set.balloon.is_none() && *size > LARGE * page.max(own) {
            found.insert((at, Trouble::Large));
        }
        if size::column(project, set.id, &set.text, set.balloon)? {
            found.insert((at, Trouble::Column));
        }
    }
    Ok(found)
}

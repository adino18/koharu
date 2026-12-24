//! The interface's Arrange: a layer put in front of or behind what it
//! overlaps on the page. Photoshop's Bring Forward steps a layer past its
//! next sibling, whether or not they meet, and stops at its group's edge.
//! Here blocks sit in balloons, and balloons in panels, so that step often
//! changes nothing on the page. A step here goes past the nearest layer that
//! overlaps, whichever layer holds it, so each one shows.

use std::collections::BTreeMap;

use anyhow::Result;
use koharu_scene::{Layer, LayerId, LayerKind, Op};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::Snapshot;

/// Where Arrange puts a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Arrange {
    /// In front of everything it overlaps.
    BringToFront,
    /// In front of the nearest it overlaps that draws over it.
    BringForward,
    /// Behind the nearest it overlaps that draws under it.
    SendBackward,
    /// Behind everything it overlaps.
    SendToBack,
    /// In front of this one.
    InFrontOf(LayerId),
    /// Behind this one.
    Behind(LayerId),
}

/// A layer among those it overlaps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
pub struct Arrangement {
    /// What it overlaps and the layer itself, front to back.
    pub layers: Vec<Overlapping>,
    /// Whether it's locked, or a layer it's in is, so it passes none.
    pub locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
pub struct Overlapping {
    pub layer: LayerId,
    /// Whether going past it changes the order of the page's texts, which is
    /// the order they're numbered and translated in.
    pub reorders: bool,
}

/// A layer's place in the page's tree: at each depth, the siblings there and
/// the index of the one that is the layer or holds it.
type Place<'a> = Vec<(&'a [Layer], usize)>;

/// A layer another one overlaps, and the move that takes it past: at the
/// depth where the branches holding the two part, its own goes `from` one
/// index `to` the other's.
struct Pass<'a> {
    layer: LayerId,
    depth: usize,
    siblings: &'a [Layer],
    from: usize,
    to: usize,
}

impl Pass<'_> {
    /// Whether it draws over the layer passing it.
    fn above(&self) -> bool {
        self.to > self.from
    }

    fn reorders(&self) -> bool {
        let (first, last) = (self.from.min(self.to), self.from.max(self.to));
        holds_text(&self.siblings[self.from])
            && (first..=last).any(|at| at != self.from && holds_text(&self.siblings[at]))
    }
}

impl Snapshot {
    /// `layer` among what it overlaps; `None` when the page doesn't hold it,
    /// as a block's clean-up isn't a layer of the page's own, and for a mask,
    /// which draws nothing.
    pub fn arrangement(&self, layer: LayerId) -> Result<Option<Arrangement>> {
        let places = places(&self.page().layers);
        let Some(own) = find(&places, layer) else {
            return Ok(None);
        };
        let passes = self.passes(layer, own, &places)?;
        let itself = Overlapping {
            layer,
            reorders: false,
        };
        let overlapping = |pass: &Pass| Overlapping {
            layer: pass.layer,
            reorders: pass.reorders(),
        };
        let (above, below): (Vec<_>, Vec<_>) = passes.iter().rev().partition(|pass| pass.above());
        Ok(Some(Arrangement {
            layers: (above.into_iter().map(overlapping))
                .chain([itself])
                .chain(below.into_iter().map(overlapping))
                .collect(),
            locked: self.project().locked_at(layer).is_some(),
        }))
    }

    /// The moves that put `layer` where `to` says; none when it's there, or
    /// is locked. Only the branches holding it move, one at each depth it has
    /// something to pass at, so a text stays in its balloon, a balloon in its
    /// panel, and what it passes may be locked.
    pub fn arrange(&self, layer: LayerId, to: Arrange) -> Result<Vec<Op>> {
        let places = places(&self.page().layers);
        let Some(own) = find(&places, layer) else {
            return Ok(Vec::new());
        };
        if self.project().locked_at(layer).is_some() {
            return Ok(Vec::new());
        }
        let passes = self.passes(layer, own, &places)?;
        let mut above = passes.iter().filter(|pass| pass.above());
        let mut below = passes.iter().filter(|pass| !pass.above());
        let passed: Vec<&Pass> = match to {
            Arrange::BringToFront => above.collect(),
            Arrange::BringForward => above.next().into_iter().collect(),
            Arrange::SendBackward => below.next_back().into_iter().collect(),
            Arrange::SendToBack => below.collect(),
            Arrange::InFrontOf(other) => above.filter(|pass| pass.layer == other).collect(),
            Arrange::Behind(other) => below.filter(|pass| pass.layer == other).collect(),
        };
        // The furthest at each depth takes the branch past the others there:
        // those above come nearest first, and those below furthest first.
        let mut furthest: BTreeMap<usize, usize> = BTreeMap::new();
        for pass in passed {
            match pass.above() {
                true => _ = furthest.insert(pass.depth, pass.to),
                false => _ = furthest.entry(pass.depth).or_insert(pass.to),
            }
        }
        let branch = |depth: usize| {
            let (siblings, at) = own[depth];
            siblings[at].id.into()
        };
        Ok(furthest
            .into_iter()
            .map(|(depth, index)| Op::MoveLayer {
                layer: branch(depth),
                parent: depth.checked_sub(1).map(branch),
                // Counted with the branch taken out, the other's old index is
                // its far side.
                index,
            })
            .collect())
    }

    /// What `layer`, at `own` among the page's `places`, overlaps, in the
    /// page's order: the layers that draw something themselves, as a panel, a
    /// balloon, and a group don't. A layer holding `layer`, or one inside it,
    /// can't pass it, so neither is among them.
    fn passes<'a>(
        &self,
        layer: LayerId,
        own: &Place<'a>,
        places: &[Place<'a>],
    ) -> Result<Vec<Pass<'a>>> {
        let mut passes: Vec<Pass> = places
            .iter()
            .filter(|place| {
                matches!(
                    at(place).kind(),
                    LayerKind::Block
                        | LayerKind::Text
                        | LayerKind::Image
                        | LayerKind::Raster
                        | LayerKind::Shape
                )
            })
            .filter_map(|place| {
                let depth = own.iter().zip(place).position(|(a, b)| a.1 != b.1)?;
                let (siblings, from) = own[depth];
                Some(Pass {
                    layer: at(place).id,
                    depth,
                    siblings,
                    from,
                    to: place[depth].1,
                })
            })
            .collect();
        let others: Vec<LayerId> = passes.iter().map(|pass| pass.layer).collect();
        let overlapped = self.frame().overlapping(layer, &others)?;
        passes.retain(|pass| overlapped.contains(&pass.layer));
        Ok(passes)
    }
}

/// Every layer's place, in the page's order.
fn places(layers: &[Layer]) -> Vec<Place<'_>> {
    fn walk<'a>(layers: &'a [Layer], above: &Place<'a>, places: &mut Vec<Place<'a>>) {
        for (index, layer) in layers.iter().enumerate() {
            let mut place = above.clone();
            place.push((layers, index));
            places.push(place.clone());
            walk(&layer.children, &place, places);
        }
    }
    let mut places = Vec::new();
    walk(layers, &Vec::new(), &mut places);
    places
}

/// The layer `place` is the place of.
fn at<'a>(place: &Place<'a>) -> &'a Layer {
    let &(siblings, index) = place.last().expect("a place has a depth");
    &siblings[index]
}

/// The place of `layer`, unless it's a mask.
fn find<'p, 'a>(places: &'p [Place<'a>], layer: LayerId) -> Option<&'p Place<'a>> {
    let place = places.iter().find(|place| at(place).id == layer)?;
    (!at(place).is_mask()).then_some(place)
}

/// Whether `layer` is or holds a text, a hidden one too, which is translated
/// in its order as well.
fn holds_text(layer: &Layer) -> bool {
    matches!(layer.kind(), LayerKind::Block | LayerKind::Text)
        || layer.children.iter().any(holds_text)
}

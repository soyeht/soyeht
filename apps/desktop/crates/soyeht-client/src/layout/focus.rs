//! Where the pane keys move the focus: to the pane beside the focused one, or to the next or
//! previous in the order the panes are drawn in. The Mac and the iPad do the same on their board
//! (`PaneBoard.neighbor`); the cases of `contracts/vectors/pane-focus.json` are passed by both.
//!
//! The desktop draws a tree with no rectangles of its own, so each pane's place is taken from the
//! tree's weights: a split shares its room among its children by weight.

use super::{Axis, Node};

/// Where a key points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// How far two edges may be apart and still touch. A split shares its room by weights, so the end
/// of one child and the start of the next are computed by different sums and can differ by a
/// rounding error (1e-16 of the board); the board is a few thousand units at most.
const TOUCH: f64 = 1e-6;

/// A pane's place on the board, y growing downward.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub pane_id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Region {
    /// Whether this region lies wholly on the `toward` side of `origin`.
    fn lies(&self, toward: Direction, origin: &Region) -> bool {
        match toward {
            Direction::Left => self.x + self.width <= origin.x + TOUCH,
            Direction::Right => self.x + TOUCH >= origin.x + origin.width,
            Direction::Up => self.y + self.height <= origin.y + TOUCH,
            Direction::Down => self.y + TOUCH >= origin.y + origin.height,
        }
    }

    /// The room between this region and `origin` in the direction, and how much of the other
    /// axis they share.
    fn score(&self, toward: Direction, origin: &Region) -> (f64, f64) {
        let shared = |start: f64, length: f64, other: f64, other_length: f64| {
            ((start + length).min(other + other_length) - start.max(other)).max(0.0)
        };
        match toward {
            Direction::Left => (
                origin.x - (self.x + self.width),
                shared(self.y, self.height, origin.y, origin.height),
            ),
            Direction::Right => (
                self.x - (origin.x + origin.width),
                shared(self.y, self.height, origin.y, origin.height),
            ),
            Direction::Up => (
                origin.y - (self.y + self.height),
                shared(self.x, self.width, origin.x, origin.width),
            ),
            Direction::Down => (
                self.y - (origin.y + origin.height),
                shared(self.x, self.width, origin.x, origin.width),
            ),
        }
    }
}

/// The pane next to `from` toward `toward`: among the regions that lie wholly on that side, the
/// nearest one, the one sharing the most of `from`'s extent on a tie. A region that shares part
/// of the extent is beside the pane and wins over one that is only diagonal. `None` when nothing
/// lies that way.
pub fn neighbor<'a>(regions: &'a [Region], from: &str, toward: Direction) -> Option<&'a str> {
    let origin = regions.iter().find(|region| region.pane_id == from)?;
    let beyond: Vec<(&Region, (f64, f64))> = regions
        .iter()
        .filter(|region| region.pane_id != from && region.lies(toward, origin))
        .map(|region| (region, region.score(toward, origin)))
        .collect();
    let beside: Vec<_> = beyond.iter().filter(|(_, score)| score.1 > TOUCH).collect();
    let candidates: Vec<_> = if beside.is_empty() {
        beyond.iter().collect()
    } else {
        beside
    };
    let mut best: Option<&(&Region, (f64, f64))> = None;
    for candidate in candidates {
        let better = best.is_none_or(|(_, held)| {
            let (gap, shared) = candidate.1;
            if (gap - held.0).abs() <= TOUCH {
                shared > held.1
            } else {
                gap < held.0
            }
        });
        if better {
            best = Some(candidate);
        }
    }
    best.map(|(region, _)| region.pane_id.as_str())
}

/// The place of every pane of `tree` on a board of one by one: a split shares its room among its
/// children by weight, side by side for a horizontal split and stacked for a vertical one.
pub fn regions(tree: &Node) -> Vec<Region> {
    let mut found = Vec::new();
    place(tree, (0.0, 0.0, 1.0, 1.0), &mut found);
    found
}

fn place(node: &Node, (x, y, width, height): (f64, f64, f64, f64), found: &mut Vec<Region>) {
    match node {
        Node::V0(leaf) => found.push(Region {
            pane_id: leaf.pane_id.clone(),
            x,
            y,
            width,
            height,
        }),
        Node::V1(split) => {
            let total: f64 = split.children.iter().map(|branch| branch.weight).sum();
            let mut offset = 0.0;
            for branch in &split.children {
                let share = if total > 0.0 {
                    branch.weight / total
                } else {
                    1.0 / split.children.len() as f64
                };
                let area = match split.axis {
                    Axis::Horizontal => (x + offset * width, y, share * width, height),
                    Axis::Vertical => (x, y + offset * height, width, share * height),
                };
                place(&branch.node, area, found);
                offset += share;
            }
        }
    }
}

/// The pane `toward` the key points from `from`, in the arrangement `tree` draws.
pub fn pane_toward(tree: &Node, from: &str, toward: Direction) -> Option<String> {
    neighbor(&regions(tree), from, toward).map(str::to_owned)
}

/// The pane `by` steps from `from` in the order the panes are drawn in, wrapping around; the first
/// (or, going back, the last) when `from` is not in the tree.
pub fn pane_after(tree: &Node, from: Option<&str>, by: isize) -> Option<String> {
    let ids = super::pane_ids(tree);
    let count = isize::try_from(ids.len()).ok().filter(|count| *count > 0)?;
    let index = from.and_then(|from| ids.iter().position(|id| *id == from));
    let target = match index.and_then(|index| isize::try_from(index).ok()) {
        Some(index) => (index + by).rem_euclid(count),
        None if by >= 0 => 0,
        None => count - 1,
    };
    ids.get(usize::try_from(target).ok()?)
        .map(|id| (*id).to_owned())
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::Result;

use crate::V3;

/// Boxes in boxes, to find the few things near a place or along a ray among a great many.
#[derive(Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    /// The things, those of one node beside each other.
    items: Vec<u32>,
}

/// With `many` things from `first` on, or with two nodes: the next one and `first`.
#[derive(Clone, Copy, Debug)]
struct Node {
    low: V3,
    high: V3,
    first: u32,
    many: u32,
}

/// A box of a [`Tree`] as a program on the card walks through it: see [`Tree::steps`].
#[derive(Clone, Copy, Debug)]
pub struct TreeStep {
    pub low: V3,
    pub high: V3,
    /// Where a walk goes on that has nothing to do in here. Otherwise it goes on at the next one.
    pub past: u32,
    /// So many of [`Tree::items`], from `first` on. None: there are boxes in it.
    pub first: u32,
    pub many: u32,
}

/// Things in one box, at most.
const FEW: usize = 4;
/// Sorting this many takes about a millisecond.
const MANY: usize = 1 << 16;

impl Tree {
    /// One box, low and high corner, for each thing. `stop` is asked now and then.
    pub fn new(boxes: &[[V3; 2]], stop: &dyn Fn() -> Result<()>) -> Result<Tree> {
        let mut tree = Tree {
            nodes: Vec::with_capacity(boxes.len()),
            items: (0..boxes.len() as u32).collect(),
        };
        let mut items = std::mem::take(&mut tree.items);
        if !items.is_empty() {
            tree.split(boxes, &mut items, 0, stop)?;
        }
        tree.items = items;
        Ok(tree)
    }

    /// Never deeper than the boxes can be halved.
    fn split(&mut self, boxes: &[[V3; 2]], items: &mut [u32], first: u32, stop: &dyn Fn() -> Result<()>) -> Result<()> {
        if items.len() > MANY {
            stop()?;
        }
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        let (mut from, mut to) = (low, high); // of the middles
        for i in items.iter() {
            let [a, b] = boxes[*i as usize];
            for k in 0..3 {
                (low[k], high[k]) = (low[k].min(a[k]), high[k].max(b[k]));
                let middle = a[k] + b[k];
                (from[k], to[k]) = (from[k].min(middle), to[k].max(middle));
            }
        }
        let me = self.nodes.len();
        self.nodes.push(Node {
            low,
            high,
            first,
            many: items.len() as u32,
        });
        if items.len() <= FEW {
            return Ok(());
        }
        let wide = |k: &usize| to[*k] - from[*k];
        let k = (0..3).max_by(|a, b| wide(a).total_cmp(&wide(b))).expect("three sides");
        let half = items.len() / 2;
        let middle = |i: &u32| boxes[*i as usize][0][k] + boxes[*i as usize][1][k];
        items.select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
        let (a, b) = items.split_at_mut(half);
        self.split(boxes, a, first, stop)?;
        let second = self.nodes.len() as u32;
        self.split(boxes, b, first + half as u32, stop)?;
        (self.nodes[me].first, self.nodes[me].many) = (second, 0);
        Ok(())
    }

    /// All boxes in the order of a walk that keeps nothing but the number of the one it is at, and only ever goes forward.
    pub fn steps(&self) -> Vec<TreeStep> {
        let mut past = vec![self.nodes.len() as u32; self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate().filter(|(_, node)| node.many == 0) {
            past[i + 1] = node.first;
            past[node.first as usize] = past[i];
        }
        let step = |(node, past): (&Node, u32)| TreeStep {
            low: node.low,
            high: node.high,
            past,
            first: node.first,
            many: node.many,
        };
        self.nodes.iter().zip(past).map(step).collect()
    }

    /// The things, those of one box beside each other.
    pub fn items(&self) -> &[u32] {
        &self.items
    }

    /// Goes through what may be nearer than `most`, roughly the nearest first. `how_far` says how far a box is away, `look`
    /// looks at a thing and gives how far anything of interest can still be.
    pub fn search(&self, mut most: f64, how_far: impl Fn(V3, V3) -> f64, mut look: impl FnMut(u32, f64) -> f64) {
        let far = |i: u32| how_far(self.nodes[i as usize].low, self.nodes[i as usize].high);
        let mut stack = Vec::with_capacity(32);
        if !self.nodes.is_empty() {
            stack.push((far(0), 0));
        }
        while let Some((at, i)) = stack.pop() {
            if at >= most {
                continue;
            }
            let node = self.nodes[i as usize];
            if node.many > 0 {
                for item in &self.items[node.first as usize..][..node.many as usize] {
                    most = look(*item, most);
                }
                continue;
            }
            let (a, b) = ((far(i + 1), i + 1), (far(node.first), node.first));
            let (near, off) = if b.0 < a.0 { (b, a) } else { (a, b) };
            stack.extend([off, near]);
        }
    }
}

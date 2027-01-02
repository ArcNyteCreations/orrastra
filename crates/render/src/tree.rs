// SPDX-License-Identifier: GPL-3.0-or-later
//! Things in pages, with our own tree over the boxes of each, as shaders/walk.slang goes through it.

use bytemuck::{Pod, Zeroable};
use orrastra_field::V3;

pub(crate) const NONE: u32 = u32::MAX;

/// See `Node` in shaders/shapes.slang.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Node {
    pub low: V3,
    pub past: u32,
    pub high: V3,
    pub thing: u32,
}

pub(crate) struct Tree {
    /// A box before what is in it, one page after the other. They name nodes and things as their page counts them.
    pub nodes: Vec<Node>,
    /// The things so that neighbors lie together: which one was where before.
    pub order: Vec<u32>,
    pub pages: Vec<Run>,
}

/// What is in a page: a run of `order` and one of `nodes`, and the box around it.
pub(crate) struct Run {
    pub things: std::ops::Range<usize>,
    pub nodes: std::ops::Range<usize>,
    pub around: [V3; 2],
}

impl Tree {
    /// The same boxes, without those that hold none of the things that are to be `kept`.
    pub fn pruned(nodes: &[Node], kept: impl Fn(u32) -> bool) -> Vec<Node> {
        let stays = |i: usize| nodes[i].thing != NONE && kept(nodes[i].thing);
        // how many things that stay, and how many boxes, come before each
        let mut before = Vec::with_capacity(nodes.len() + 1);
        before.push(0);
        (0..nodes.len()).for_each(|i| before.push(before[i] + u32::from(stays(i))));
        let holds = |i: usize| before[i] < before[nodes[i].past as usize];
        let mut place = Vec::with_capacity(nodes.len() + 1);
        place.push(0);
        (0..nodes.len()).for_each(|i| place.push(place[i] + u32::from(holds(i))));
        let all = nodes.iter().enumerate().filter(|(i, _)| holds(*i));
        all.map(|(_, node)| Node {
            past: place[node.past as usize],
            ..*node
        })
        .collect()
    }

    /// Pages hold `most` things at the most. They change nothing about the order. `middles` of the boxes say what lies together: counted from
    /// one place for all pictures, or what comes first would hang on where the eye is.
    pub fn new(boxes: &[[V3; 2]], middles: &[V3], most: usize) -> Tree {
        let mut tree = Tree {
            nodes: Vec::with_capacity(2 * boxes.len()),
            order: (0..boxes.len() as u32).collect(),
            pages: vec![],
        };
        let mut order = std::mem::take(&mut tree.order);
        if !order.is_empty() {
            tree.add(boxes, middles, &mut order, 0, most.max(1), None);
        }
        tree.order = order;
        tree
    }

    fn add(
        &mut self,
        boxes: &[[V3; 2]],
        middles: &[V3],
        order: &mut [u32],
        first: usize,
        most: usize,
        page: Option<[usize; 2]>,
    ) {
        let around = order.iter().fold([[f32::MAX; 3], [f32::MIN; 3]], |[low, high], &i| {
            let [a, b] = boxes[i as usize];
            [
                std::array::from_fn(|k| low[k].min(a[k])),
                std::array::from_fn(|k| high[k].max(b[k])),
            ]
        });
        // where the page begins among the things and the nodes, once all of this is in one
        let begins = page.is_none() && order.len() <= most;
        let me = self.nodes.len();
        let page = page.or(begins.then_some([first, me]));
        if let Some([first_thing, _]) = page {
            self.nodes.push(Node {
                low: around[0],
                past: 0,
                high: around[1],
                thing: if order.len() == 1 {
                    (first - first_thing) as u32
                } else {
                    NONE
                },
            });
        }
        let many = order.len();
        if order.len() > 1 {
            // in two halves along the side its middles are spread out most
            let middle = |i: u32, k: usize| middles[i as usize][k];
            let spread = |k: usize| {
                let ends = order.iter().fold((f32::MAX, f32::MIN), |(l, h), &i| {
                    (l.min(middle(i, k)), h.max(middle(i, k)))
                });
                ends.1 - ends.0
            };
            let k = (0..3).max_by(|&a, &b| spread(a).total_cmp(&spread(b))).expect("three");
            let half = order.len() / 2;
            order.select_nth_unstable_by(half, |&a, &b| middle(a, k).total_cmp(&middle(b, k)).then(a.cmp(&b)));
            let (a, b) = order.split_at_mut(half);
            self.add(boxes, middles, a, first, most, page);
            self.add(boxes, middles, b, first + half, most, page);
        }
        if let Some([_, first_node]) = page {
            self.nodes[me].past = (self.nodes.len() - first_node) as u32;
        }
        if begins {
            self.pages.push(Run {
                things: first..first + many,
                nodes: me..self.nodes.len(),
                around,
            });
        }
    }
}

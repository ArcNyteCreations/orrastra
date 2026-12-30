// SPDX-License-Identifier: GPL-3.0-or-later
//! The bridge to the C++ side: opening Qt, the two items that draw by themselves, and the hand of the trial.

use std::sync::Arc;

use crate::graph::{Drawing, Vertex};
use crate::pictures;

#[cxx::bridge]
pub mod ffi {
    /// The card's own handles (`orrastra_gpu::Raw`).
    struct Device {
        instance: u64,
        physical: u64,
        device: u64,
        family: u32,
    }

    /// A picture of the 3D view; no image while there is none.
    struct Picture {
        image: u64,
        width: i32,
        height: i32,
    }

    extern "Rust" {
        type Graph;
        fn graph() -> Box<Graph>;
        /// Another one for each drawing.
        fn version(self: &Graph) -> u64;
        fn pieces(self: &Graph) -> usize;
        /// Shown instead of the words when those would be too small to read.
        fn piece_far(self: &Graph, piece: usize) -> bool;
        fn piece_id(self: &Graph, piece: usize) -> u64;
        /// Four corners a box; a wire is a row of pairs.
        fn vertices(self: &Graph, piece: usize) -> &[u8];
        fn indices(self: &Graph, piece: usize) -> &[u32];
        fn cards(self: &Graph) -> usize;
        /// Changes when what is written on the card does.
        fn card_id(self: &Graph, card: usize) -> u64;
        fn card_box(self: &Graph, card: usize) -> [f32; 4];
        fn lines(self: &Graph, card: usize) -> usize;
        fn line(self: &Graph, card: usize, line: usize) -> Line;
    }

    /// Something written on a card.
    struct Line {
        text: String,
        at: [f32; 2],
        /// Where it has to end; it is aligned to there when `right`.
        width: f32,
        right: bool,
        title: bool,
        color: u32,
    }

    extern "Rust" {
        // from Qt's drawing thread
        fn draw_view(width: u32, height: u32) -> Picture;
        fn drawing_ends();
        fn picture_sent();
        fn picture_handed();
        // from the window's thread
        fn by_hand();
    }

    unsafe extern "C++" {
        include!("orrastra-qt/src/window.h");
        /// Makes Qt's application. Gives the name of the window system.
        fn begin() -> String;
        /// Opens the window on our card and stays until it is closed. False when it could not.
        fn show(device: &Device) -> bool;
        fn end();
        /// The hand of the trial: goes in where Qt takes the mouse and the keys of the system.
        fn mouse(x: f64, y: f64, button: i32, down: bool, moves: bool);
        fn type_text(text: &str);
    }
}

/// What the node editor draws, as it was when it was asked for.
pub struct Graph(Arc<Drawing>);

fn graph() -> Box<Graph> {
    Box::new(Graph(crate::graph::newest()))
}

impl Graph {
    fn version(&self) -> u64 {
        self.0.version
    }

    fn piece_far(&self, piece: usize) -> bool {
        self.0.pieces[piece].far
    }

    fn pieces(&self) -> usize {
        self.0.pieces.len()
    }

    fn piece_id(&self, piece: usize) -> u64 {
        self.0.pieces[piece].id
    }

    fn vertices(&self, piece: usize) -> &[u8] {
        bytemuck::cast_slice::<Vertex, u8>(&self.0.pieces[piece].vertices)
    }

    fn indices(&self, piece: usize) -> &[u32] {
        &self.0.pieces[piece].indices
    }

    fn cards(&self) -> usize {
        self.0.cards.len()
    }

    fn card_id(&self, card: usize) -> u64 {
        self.0.cards[card].id
    }

    fn card_box(&self, card: usize) -> [f32; 4] {
        self.0.cards[card].place
    }

    fn lines(&self, card: usize) -> usize {
        self.0.cards[card].lines.len()
    }

    fn line(&self, card: usize, line: usize) -> ffi::Line {
        let line = &self.0.cards[card].lines[line];
        ffi::Line {
            text: line.text.clone(),
            at: line.at,
            width: line.width,
            right: line.right,
            title: line.title,
            color: line.color,
        }
    }
}

fn draw_view(width: u32, height: u32) -> ffi::Picture {
    let [image, width, height] = pictures::draw([width, height]).unwrap_or_default();
    ffi::Picture {
        image,
        width: width as i32,
        height: height as i32,
    }
}

fn drawing_ends() {
    pictures::end();
}

fn picture_sent() {
    pictures::clocks(|c| c.sent());
}

fn picture_handed() {
    pictures::handed();
}

fn by_hand() {
    pictures::clocks(|c| c.happened(true));
}

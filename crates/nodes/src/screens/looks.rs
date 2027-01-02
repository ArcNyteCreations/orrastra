// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window looks like: colors, fonts and shapes that go together.

pub(super) type Rgb = [f64; 3];

/// Colors are light, as all numbers of the scene are.
#[derive(Clone, Debug)]
pub(super) struct Look {
    /// Borders, bars and lines.
    pub main: Rgb,
    pub text: Rgb,
    pub title: Rgb,
    pub dim: Rgb,
    pub good: Rgb,
    pub bad: Rgb,
    pub gold: Rgb,
    /// The panel at its foot and at its top.
    pub panel: [Rgb; 2],
    pub corner: &'static str,
    pub border: &'static str,
    pub heading: &'static str,
    pub font: String,
    pub title_font: String,
    /// Titles in capitals.
    pub capitals: bool,
    /// How far apart the letters of a title are.
    pub wide: f64,
    pub bar: &'static str,
}

/// The colors a text can name, in the order of their numbers.
pub(super) const NAMES: [&str; 7] = ["text", "title", "main", "dim", "good", "bad", "gold"];

impl Look {
    /// One of [`NAMES`].
    pub fn color(&self, name: &str) -> Rgb {
        match name {
            "title" => self.title,
            "main" => self.main,
            "dim" => self.dim,
            "good" => self.good,
            "bad" => self.bad,
            "gold" => self.gold,
            _ => self.text,
        }
    }

    pub fn of(name: &str) -> Look {
        let modern = Look {
            main: [0.07, 0.42, 1.0],
            text: [0.72, 0.86, 1.0],
            title: [0.85, 0.94, 1.0],
            dim: [0.22, 0.4, 0.62],
            good: [0.1, 0.9, 0.3],
            bad: [1.0, 0.09, 0.05],
            gold: [1.0, 0.55, 0.08],
            panel: [[0.004, 0.018, 0.06], [0.012, 0.05, 0.15]],
            corner: "round",
            border: "line",
            heading: "line under",
            font: "Inter".into(),
            title_font: "Inter Bold".into(),
            capitals: false,
            wide: 1.0,
            bar: "smooth",
        };
        let narrow = |look: Look| Look {
            font: "Rajdhani".into(),
            title_font: "Rajdhani Bold".into(),
            capitals: true,
            ..look
        };
        match name {
            "system" => narrow(Look {
                main: [0.03, 0.3, 1.0],
                text: [0.62, 0.86, 1.0],
                title: [0.75, 0.93, 1.0],
                dim: [0.14, 0.36, 0.75],
                panel: [[0.002, 0.012, 0.075], [0.004, 0.035, 0.17]],
                corner: "two cut",
                border: "double",
                heading: "brackets",
                wide: 1.2,
                ..modern
            }),
            "fantasy" => Look {
                main: [1.0, 0.5, 0.1],
                text: [1.0, 0.82, 0.55],
                title: [1.0, 0.68, 0.26],
                dim: [0.5, 0.31, 0.14],
                good: [0.35, 0.8, 0.2],
                bad: [0.9, 0.09, 0.05],
                gold: [1.0, 0.6, 0.12],
                panel: [[0.022, 0.009, 0.004], [0.05, 0.022, 0.009]],
                corner: "scooped",
                border: "ornate",
                heading: "middle",
                font: "EB Garamond".into(),
                title_font: "Cinzel".into(),
                capitals: true,
                wide: 1.1,
                ..modern
            },
            "sci-fi" => narrow(Look {
                main: [0.03, 0.85, 0.75],
                text: [0.6, 1.0, 0.93],
                title: [0.75, 1.0, 0.95],
                dim: [0.08, 0.42, 0.4],
                good: [0.25, 1.0, 0.25],
                bad: [1.0, 0.12, 0.06],
                gold: [1.0, 0.6, 0.08],
                panel: [[0.001, 0.02, 0.022], [0.003, 0.05, 0.05]],
                corner: "cut",
                border: "corners",
                heading: "bar",
                wide: 1.3,
                bar: "parts",
                ..modern
            }),
            "amber" => narrow(Look {
                main: [1.0, 0.4, 0.05],
                text: [1.0, 0.68, 0.34],
                title: [1.0, 0.78, 0.45],
                dim: [0.42, 0.2, 0.06],
                good: [0.75, 0.8, 0.16],
                bad: [1.0, 0.085, 0.025],
                gold: [1.0, 0.82, 0.5],
                panel: [[0.007, 0.0035, 0.0012], [0.016, 0.007, 0.002]],
                corner: "two cut",
                border: "corners",
                heading: "bar",
                wide: 1.2,
                bar: "parts",
                ..modern
            }),
            "warning" => narrow(Look {
                main: [1.0, 0.045, 0.02],
                text: [1.0, 0.66, 0.55],
                title: [1.0, 0.3, 0.18],
                dim: [0.55, 0.1, 0.06],
                gold: [1.0, 0.5, 0.05],
                panel: [[0.05, 0.002, 0.001], [0.12, 0.006, 0.003]],
                corner: "cut",
                border: "stripes",
                heading: "middle",
                wide: 1.4,
                bar: "slanted",
                ..modern
            }),
            _ => modern,
        }
    }
}

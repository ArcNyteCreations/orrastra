// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings strip beside a cut.

use orrastra_field::{Edge, Outline};

use crate::marks::{AMBER, Letters, Marks, gray};
use crate::part::{Cut, Kind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    Depth,
    Bevel,
    Corner,
    Floor,
    Width,
    Sides,
    Turn,
    Copies,
    Spacing,
}

impl Field {
    const ALL: [Field; 9] = [
        Field::Depth,
        Field::Bevel,
        Field::Corner,
        Field::Floor,
        Field::Width,
        Field::Sides,
        Field::Turn,
        Field::Copies,
        Field::Spacing,
    ];

    fn fits(self, cut: &Cut) -> bool {
        match self {
            Field::Corner => cut.outline != Outline::Circle,
            Field::Width => cut.kind == Kind::Groove,
            Field::Sides => matches!(cut.outline, Outline::Sides(_)),
            Field::Spacing => cut.copies > 1,
            _ => true,
        }
    }

    fn name(self, cut: &Cut) -> &'static str {
        match self {
            Field::Depth if cut.kind == Kind::Raise => "Height",
            Field::Depth => "Depth",
            Field::Bevel => "Bevel",
            Field::Corner => "Corners",
            Field::Floor if cut.kind == Kind::Raise => "Foot",
            Field::Floor => "Floor",
            Field::Width => "Line width",
            Field::Sides => "Sides",
            Field::Turn => "Turn",
            Field::Copies => "Copies",
            Field::Spacing => "Spacing",
        }
    }

    /// Least and most.
    fn range(self) -> (f32, f32) {
        match self {
            Field::Depth => (0.1, 400.0),
            Field::Bevel | Field::Floor => (0.0, 40.0),
            Field::Corner => (0.0, 100.0),
            Field::Width => (0.2, 20.0),
            Field::Sides => (3.0, 12.0),
            Field::Turn => (-180.0, 180.0),
            Field::Copies => (1.0, 24.0),
            Field::Spacing => (0.5, 200.0),
        }
    }

    pub fn get(self, cut: &Cut) -> f32 {
        let value = match self {
            Field::Depth => cut.depth,
            Field::Bevel => cut.bevel.size,
            Field::Corner => cut.corner.size,
            Field::Floor => cut.floor.size,
            Field::Width => cut.width,
            Field::Sides => match cut.outline {
                Outline::Sides(n) => n as f32,
                _ => 0.0,
            },
            Field::Turn => cut.turn,
            Field::Copies => cut.copies as f32,
            Field::Spacing => cut.spacing,
        };
        value.min(self.range().1)
    }

    pub fn set(self, cut: &mut Cut, to: f32) {
        let (least, most) = self.range();
        let to = to.clamp(least, most);
        match self {
            Field::Depth => cut.depth = to,
            Field::Bevel => cut.bevel.size = to,
            Field::Corner => cut.corner.size = to,
            Field::Floor => cut.floor.size = to,
            Field::Width => cut.width = to,
            Field::Sides => cut.outline = Outline::Sides(to.round() as u32),
            Field::Turn => cut.turn = to,
            Field::Copies => cut.copies = to.round() as u32,
            Field::Spacing => cut.spacing = to,
        }
    }

    /// The edge whose Flat button stands on this row.
    fn edge(self, cut: &mut Cut) -> Option<&mut Edge> {
        match self {
            Field::Bevel => Some(&mut cut.bevel),
            Field::Floor => Some(&mut cut.floor),
            Field::Corner if cut.outline == Outline::Box => Some(&mut cut.corner),
            _ => None,
        }
    }

    /// Where a value stands on its slider, 0 to 1. Small sizes get most of the room, since that is where care is needed.
    pub fn share(self, value: f32) -> f32 {
        let (least, most) = self.range();
        let part = ((value - least) / (most - least)).clamp(0.0, 1.0);
        if self.even() { part } else { part.powf(1.0 / 3.0) }
    }

    pub fn at_share(self, share: f32) -> f32 {
        let (least, most) = self.range();
        let part = share.clamp(0.0, 1.0);
        least + (most - least) * if self.even() { part } else { part * part * part }
    }

    fn even(self) -> bool {
        matches!(self, Field::Sides | Field::Turn | Field::Copies)
    }

    pub fn said(self, cut: &Cut) -> String {
        let v = self.get(cut);
        match self {
            Field::Sides | Field::Copies => format!("{v:.0}"),
            Field::Turn => format!("{v:.0} deg"),
            _ if v < 10.0 => format!("{v:.2} mm"),
            _ => format!("{v:.1} mm"),
        }
    }
}

/// What the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Panel,
    Shape(Outline),
    Kind(Kind),
    Slide(Field),
    Flat(Field),
    Through,
    Remove,
}

pub struct Strip {
    /// Left, top, right, bottom.
    pub area: [f32; 4],
    spots: Vec<(Spot, [f32; 4])>,
}

/// Deep enough to go through any part here.
pub const THROUGH: f32 = 400.0;

const SHAPES: [(&str, Outline); 3] = [
    ("Box", Outline::Box),
    ("Circle", Outline::Circle),
    ("Sides", Outline::Sides(6)),
];
const KINDS: [(&str, Kind); 3] = [("Cut", Kind::Cut), ("Groove", Kind::Groove), ("Raise", Kind::Raise)];

impl Strip {
    /// Laid out for a cut, with its top left corner at `at` and `unit` pixels to a point.
    pub fn new(cut: &Cut, at: [f32; 2], unit: f32) -> Strip {
        let [x, mut y] = at;
        let (wide, gap, row) = (232.0 * unit, 6.0 * unit, 24.0 * unit);
        let mut spots = vec![(Spot::Panel, [x, y, x + wide, y])];
        let (left, inner) = (x + gap, wide - 2.0 * gap);
        let mut place = |y: f32, from: f32, to: f32, spot: Spot| {
            spots.push((
                spot,
                [left + from * inner, y, left + to * inner - 1.0, y + row - 3.0 * unit],
            ));
        };
        y += gap;
        for i in 0..3 {
            let (a, b) = (i as f32 / 3.0, (i + 1) as f32 / 3.0);
            place(y, a, b, Spot::Shape(SHAPES[i].1));
            place(y + row, a, b, Spot::Kind(KINDS[i].1));
        }
        y += 2.0 * row + gap;
        for field in Field::ALL.into_iter().filter(|f| f.fits(cut)) {
            let edge = field.edge(&mut cut.clone()).is_some();
            place(y, 0.0, if edge { 0.8 } else { 1.0 }, Spot::Slide(field));
            if edge {
                place(y, 0.8, 1.0, Spot::Flat(field));
            }
            y += row;
        }
        y += gap;
        place(y, 0.0, 0.5, Spot::Through);
        place(y, 0.5, 1.0, Spot::Remove);
        y += row + gap;
        spots[0].1[3] = y;
        Strip {
            area: spots[0].1,
            spots,
        }
    }

    pub fn under(&self, p: [f32; 2]) -> Option<(Spot, [f32; 4])> {
        self.spots
            .iter()
            .rev()
            .find(|(_, a)| p[0] >= a[0] && p[0] < a[2] && p[1] >= a[1] && p[1] < a[3])
            .copied()
    }

    /// A press on a button. The sliders are the caller's, since they are dragged.
    pub fn press(spot: Spot, cut: &mut Cut) {
        match spot {
            Spot::Shape(outline) if std::mem::discriminant(&outline) != std::mem::discriminant(&cut.outline) => {
                if outline != Outline::Box && cut.outline == Outline::Box {
                    cut.half = [cut.half[0].min(cut.half[1]); 2];
                }
                cut.outline = outline;
            }
            Spot::Kind(kind) => cut.kind = kind,
            Spot::Through => cut.depth = THROUGH,
            Spot::Flat(field) => {
                if let Some(edge) = field.edge(cut) {
                    edge.flat = !edge.flat;
                }
            }
            _ => {}
        }
    }

    pub fn draw(
        &self,
        cut: &Cut,
        over: Option<Spot>,
        typed: Option<(Field, &str)>,
        letters: &Letters,
        unit: f32,
        to: &mut Marks,
    ) {
        for &(spot, area) in &self.spots {
            let [x, y, x2, y2] = area;
            let middle = [0.5 * (x + x2), 0.5 * (y + y2)];
            let lit = if over == Some(spot) { 0.08 } else { 0.0 };
            let mut button = |name: &str, on: bool| {
                let back = if on { AMBER } else { gray(0.27 + lit, 1.0) };
                to.boxed(area, 4.0 * unit, 0.0, back);
                to.text(letters, middle, 0.5, name, gray(if on { 0.1 } else { 0.9 }, 1.0));
            };
            match spot {
                Spot::Panel => {
                    to.boxed([x - 2.0, y, x2 + 2.0, y2 + 4.0], 8.0 * unit, 0.0, gray(0.0, 0.25));
                    to.boxed(area, 7.0 * unit, 0.0, gray(0.19, 0.97));
                }
                Spot::Shape(outline) => {
                    let same = |o: Outline| std::mem::discriminant(&o) == std::mem::discriminant(&outline);
                    let name = SHAPES.iter().find(|s| same(s.1)).map_or("", |s| s.0);
                    button(name, same(cut.outline));
                }
                Spot::Kind(kind) => {
                    let name = KINDS.iter().find(|k| k.1 == kind).map_or("", |k| k.0);
                    button(name, kind == cut.kind);
                }
                Spot::Through => button("Through", cut.depth >= THROUGH),
                Spot::Remove => button("Remove", false),
                Spot::Flat(field) => {
                    let flat = field.edge(&mut cut.clone()).is_some_and(|e| e.flat);
                    button(if flat { "Flat" } else { "Round" }, false);
                }
                Spot::Slide(field) => {
                    to.boxed(area, 4.0 * unit, 0.0, gray(0.24 + lit, 1.0));
                    let full = x + (x2 - x) * field.share(field.get(cut));
                    if full > x + 1.0 {
                        to.boxed([x, y, full, y2], 4.0 * unit, 0.0, gray(0.42 + lit, 1.0));
                    }
                    let typing = typed.filter(|t| t.0 == field);
                    if typing.is_some() {
                        to.boxed(area, 4.0 * unit, 1.5 * unit, AMBER);
                    }
                    to.text(
                        letters,
                        [x + 7.0 * unit, middle[1]],
                        0.0,
                        field.name(cut),
                        gray(0.9, 1.0),
                    );
                    let said = typing.map_or_else(|| field.said(cut), |t| format!("{}|", t.1));
                    to.text(letters, [x2 - 7.0 * unit, middle[1]], 1.0, &said, gray(1.0, 1.0));
                }
            }
        }
    }
}

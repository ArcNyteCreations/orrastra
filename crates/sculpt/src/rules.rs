// SPDX-License-Identifier: GPL-3.0-or-later
//! What each kind of brush does.

use std::sync::LazyLock;

use anyhow::{Result, bail};
use orrastra_field::dot;
use orrastra_scene::{Setting, Turn, V3, Value, back, flipped, lengths, minus, read_setting, way};
use orrastra_strokes::{Brush, Dab, Stroke};

use crate::carry::CARRIES;
use crate::grain::{Grain, noise};
use crate::mask::{CLEARS, INVERTS};
use crate::onto::PROJECTS;

static SETTINGS: LazyLock<Vec<Setting>> = LazyLock::new(|| {
    let all = Value::read(include_str!("settings.json")).expect("it is JSON");
    let all = all.map().expect("it is a map").iter();
    all.map(|(id, m)| read_setting(id, m.map().expect("each is a map")).expect("it has a default"))
        .collect()
});

/// What a brush for sculpting has besides the settings of every brush.
pub fn sculpt_settings() -> &'static [Setting] {
    &SETTINGS
}

/// The brushes that Orrastra comes with, those in sight first.
pub fn brushes() -> &'static [Brush] {
    static ALL: LazyLock<Vec<Brush>> = LazyLock::new(|| {
        let all = Value::read(include_str!("brushes.json")).expect("it is JSON");
        let read = |v: &Value| Brush::read(v.map().expect("each is a map")).expect("its settings fit");
        all.list().expect("it is a list").iter().map(read).collect()
    });
    &ALL
}

/// Whether a brush takes what is under it along into the open, and so follows the hand there and not on the surface.
pub fn pulls(brush: &Brush) -> bool {
    let does = Does::read(brush.get("does").text().unwrap_or_default());
    does.is_ok_and(|does| does.whole() || does == Does::SnakeHook)
}

/// By its name, `does` in a brush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Does {
    Draw,
    Inflate,
    Clay,
    Flatten,
    Fill,
    Scrape,
    Smooth,
    Crease,
    Pinch,
    Nudge,
    SnakeHook,
    Twist,
    Grab,
    Erase,
    Blob,
    Thumb,
    MultiplaneScrape,
    Rotate,
    Pose,
    Gather,
    Boolean,
    Thickness,
    Edge,
    Relax,
    Fillet,
    Randomize,
    Project,
    /// No brush: see [`crate::Carry`].
    Carry,
}

impl Does {
    fn read(name: &str) -> Result<Does> {
        Ok(match name {
            // those that mask never lay anything
            "" | "draw" | INVERTS | CLEARS => Does::Draw,
            CARRIES => Does::Carry,
            "inflate" => Does::Inflate,
            "clay" => Does::Clay,
            "flatten" => Does::Flatten,
            "fill" => Does::Fill,
            "scrape" => Does::Scrape,
            "smooth" => Does::Smooth,
            "crease" => Does::Crease,
            "pinch" => Does::Pinch,
            "nudge" => Does::Nudge,
            "snake_hook" => Does::SnakeHook,
            "twist" => Does::Twist,
            "grab" => Does::Grab,
            "erase" => Does::Erase,
            "blob" => Does::Blob,
            "thumb" => Does::Thumb,
            "multiplane_scrape" => Does::MultiplaneScrape,
            "rotate" => Does::Rotate,
            "pose" => Does::Pose,
            "gather" => Does::Gather,
            "boolean" => Does::Boolean,
            "thickness" => Does::Thickness,
            "edge" => Does::Edge,
            "relax" => Does::Relax,
            "fillet" => Does::Fillet,
            "randomize" => Does::Randomize,
            PROJECTS => Does::Project,
            _ => bail!("No brush of this Orrastra does \"{name}\""),
        })
    }

    /// Goes by a plane through the surface under the brush.
    pub fn levels(self) -> bool {
        matches!(
            self,
            Does::Clay | Does::Flatten | Does::Fill | Does::Scrape | Does::MultiplaneScrape | Does::Thumb
        )
    }

    /// One way of the whole stroke, from its first dab to the last.
    pub fn whole(self) -> bool {
        matches!(self, Does::Grab | Does::Rotate | Does::Pose)
    }

    /// Goes by the middle of what lies around a place.
    pub fn evens(self) -> bool {
        matches!(self, Does::Smooth | Does::Edge | Does::Relax | Does::Fillet)
    }

    /// Moves what is there to the side. All of these moves of a stroke are added up and done once, on the surface as it was when
    /// the stroke began: done one after the other, each would blur it a little.
    pub fn moves(self) -> bool {
        matches!(
            self,
            Does::Draw
                | Does::Crease
                | Does::Pinch
                | Does::Nudge
                | Does::SnakeHook
                | Does::Twist
                | Does::Blob
                | Does::Thumb
                | Does::Gather
        )
    }

    /// What it does adds up from dab to dab, and has no end that it goes toward.
    fn adds_up(self) -> bool {
        matches!(
            self,
            Does::Pinch | Does::Nudge | Does::SnakeHook | Does::Twist | Does::Thumb | Does::Gather
        )
    }
}

/// A stroke as its dabs need it.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub does: Does,
    /// 1, or -1 when it takes away what the brush would add.
    pub sign: f64,
    pub height: f64,
    /// Goes on adding where the stroke comes by again.
    pub build_up: bool,
    pub plane_offset: f64,
    pub keep_plane: bool,
    pub pinch: f64,
    pub auto_smooth: f64,
    /// In radians.
    pub plane_tilt: f64,
    /// How far each plane of a ridge leans to its side, in radians.
    pub lean: f64,
    pub wall: f64,
    pub solid: Solid,
    pub seam: f64,
    pub grain: Option<Grain>,
    pub grain_size: f64,
    pub cavity: f64,
    /// It doesn't matter to it which way the surface faces.
    pub all_around: bool,
    pub connected: bool,
    /// How far Project looks for what it goes onto, as a part of the radius.
    pub distance: f64,
    /// Whether it takes the surface inward there, and outward.
    pub goes: [bool; 2],
    /// How fine its cells are.
    pub fine: i32,
}

/// What *Boolean* joins to the shape or cuts out of it, by its name in `solid`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Solid {
    Ball,
    Cube,
    Claws,
    Blade,
    Mace,
    Knuckles,
    Branch,
}

/// The half angles of a claw and of a blade.
const CLAW: f64 = 0.35;
const BLADE: f64 = 0.14;

impl Solid {
    fn read(name: &str) -> Solid {
        match name {
            "cube" => Solid::Cube,
            "claws" => Solid::Claws,
            "blade" => Solid::Blade,
            "mace" => Solid::Mace,
            "knuckles" => Solid::Knuckles,
            "branch" => Solid::Branch,
            _ => Solid::Ball,
        }
    }

    /// Something that hits, and so leaves its print.
    fn is_tool(self) -> bool {
        !matches!(self, Solid::Ball | Solid::Cube)
    }

    /// Whether it is drawn along from dab to dab. What has a front and a back stands only where a dab is.
    fn slides(self) -> bool {
        !matches!(self, Solid::Cube | Solid::Mace | Solid::Knuckles)
    }

    /// How far a place is from it, when it is one large: X goes along the stroke, Z out of the surface. Never too much.
    fn distance(self, p: V3) -> f64 {
        let ball = |at: V3, radius: f64| {
            let off = minus(p, at);
            dot(off, off).sqrt() - radius
        };
        // a point that looks down and grows wider upward, as far as half above the surface
        let point = |y: f64, deep: f64, angle: f64| {
            let (sin, cos) = angle.sin_cos();
            let wide = p[0].hypot(p[1] - y);
            (wide * cos - (p[2] + deep) * sin).max(p[2] - 0.5)
        };
        let least = |all: &[f64]| all.iter().copied().fold(f64::INFINITY, f64::min);
        match self {
            Solid::Ball => ball([0.0; 3], 1.0),
            Solid::Cube => {
                let over = p.map(|x| x.abs() - 1.0);
                let out = over.map(|x| x.max(0.0));
                dot(out, out).sqrt() + over.into_iter().fold(f64::NEG_INFINITY, f64::max).min(0.0)
            }
            Solid::Claws => {
                least(&[(-0.75, 0.25), (-0.25, 0.35), (0.27, 0.33), (0.73, 0.22)].map(|(y, deep)| point(y, deep, CLAW)))
            }
            Solid::Blade => point(0.0, 0.6, BLADE),
            Solid::Mace => {
                let high = [0.0, 0.0, 0.45];
                let mut far = ball(high, 0.7);
                for i in 0..7 {
                    // one spike straight down, six around it
                    let (sin, cos) = (std::f64::consts::TAU * f64::from(i) / 6.0).sin_cos();
                    let way = if i == 6 {
                        [0.0, 0.0, -1.0]
                    } else {
                        [0.64 * cos, 0.64 * sin, -0.77]
                    };
                    let off = minus(p, high);
                    let on = dot(off, way);
                    let wide = (dot(off, off) - on * on).max(0.0).sqrt();
                    let (sin, cos) = CLAW.sin_cos();
                    far = far.min((wide * cos - (1.0 - on) * sin).max(-on));
                }
                far
            }
            Solid::Knuckles => least(
                &[(-0.75, 0.1), (-0.25, 0.05), (0.25, 0.05), (0.75, 0.12)].map(|(y, high)| ball([0.0, y, high], 0.27)),
            ),
            Solid::Branch => least(&[
                ball([0.0, 0.0, 0.0], 0.13),
                ball([0.0, 0.42, 0.04], 0.07),
                ball([0.0, -0.3, 0.03], 0.06),
            ]),
        }
    }
}

/// *Boolean* reaches so many times as far as its solid is large, for the corners of a cube and the seam.
pub(crate) const SOLID: f64 = 2.75;
/// *Pose* turns what lies so many times as far as its radius around its pivot.
pub(crate) const POSE: f64 = 2.0;

/// Cells smaller than 8 thousandths of a millimeter, or larger than 1 km, are a mistake.
pub(crate) const FINES: [i32; 2] = [-10, 17];

impl Rule {
    pub fn of(stroke: &Stroke, world: &Turn) -> Result<Rule> {
        let brush = &stroke.brush;
        let of = |id: &str| match brush.get(id) {
            Value::Null => {
                let usual = SETTINGS.iter().find(|s| &*s.id == id).map(|s| s.default.clone());
                usual.expect("it is one of ours")
            }
            value => value,
        };
        for setting in &*SETTINGS {
            if let Some(why) = setting.refuses(&of(&setting.id)) {
                bail!(why);
            }
        }
        let number = |id: &str| of(id).number().unwrap_or_default();
        let radius = stroke.points.first().map_or(1.0, |p| p.radius);
        // the brush is round in the world: in the shape it is as small as the object was made large
        let small = radius / lengths(world).into_iter().fold(0.0, f64::max);
        let fine = (number("detail") / small).log2().ceil();
        let does = Does::read(brush.get("does").text().unwrap_or_default())?;
        let solid = Solid::read(of("solid").text().unwrap_or_default());
        let cuts = does == Does::Boolean && solid.is_tool();
        Ok(Rule {
            does,
            // a tool goes in, and only turned round it leaves the same standing out
            sign: if stroke.invert != cuts { -1.0 } else { 1.0 },
            height: number("height"),
            build_up: brush.is("build_up"),
            plane_offset: number("plane_offset"),
            keep_plane: of("keep_plane") == Value::Bool(true),
            pinch: number("pinch"),
            auto_smooth: number("auto_smooth"),
            plane_tilt: number("plane_tilt").to_radians(),
            lean: (90.0 - 0.5 * number("ridge")).to_radians(),
            wall: number("wall"),
            solid,
            seam: number("seam"),
            grain: of("grain").text().and_then(Grain::read),
            grain_size: number("grain_size"),
            cavity: number("cavity"),
            all_around: !brush.is("front_only"),
            connected: of("connected") == Value::Bool(true),
            distance: number("distance"),
            goes: ["out", "in"].map(|other| of("sides").text() != Some(other)),
            fine: (fine as i32).clamp(FINES[0], FINES[1]),
        })
    }

    /// How much of a dab reaches a place.
    pub fn reach(&self, press: &Press, p: V3) -> f64 {
        if self.build_up || self.does.adds_up() {
            press.dab.reaches(p)
        } else {
            press.passes(p)
        }
    }

    /// The part that is left of a dab by its grain and by how the surface bends here: `bend` is how far the middle of the six
    /// beside a place lies above it, in cells.
    pub fn left(&self, press: &Press, p: V3, bend: impl FnOnce() -> f64) -> f64 {
        let grain = self.grain.map_or(1.0, |grain| {
            let size = self.grain_size * press.dab.radius * press.longest();
            grain.at(minus(p, press.dab.at).map(|x| x / size))
        });
        if self.cavity == 0.0 {
            return grain;
        }
        let hollow = (-24.0 * bend()).clamp(-1.0, 1.0);
        grain * (0.5 + 2.0 * hollow * self.cavity).clamp(0.0, 1.0).powi(2)
    }

    /// How much of its strength a dab lays, for one that ends at the strength. That much more than its share brings it there
    /// while the middle of the brush goes by: afterwards less of the brush is there, and it would stay below.
    pub fn quick(&self) -> f64 {
        if self.build_up { 1.0 } else { 3.0 }
    }

    /// The part of the way that a dab goes toward what it is after, so that a whole pass goes as far as the strength says.
    pub fn part(&self, dab: &Dab) -> f64 {
        let part = 1.0 - (1.0 - 0.98 * dab.strength).powf(4.0 * dab.share);
        part * dab.flow
    }
}

/// A plane that a brush levels to, in the shape's own space: a place in it, and the way it faces, one long.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plane {
    pub at: V3,
    pub out: V3,
}

impl Plane {
    /// How far a place is above it.
    pub fn over(&self, p: V3) -> f64 {
        dot(minus(p, self.at), self.out)
    }
}

/// A dab with what is worked out once for all places.
#[derive(Clone, Debug)]
pub(crate) struct Press {
    pub dab: Dab,
    /// From the brush's own space back into the shape's.
    pub back: Turn,
    /// Turns the steepness of a value in the shape's space into that in the brush's.
    pub slope: Turn,
    /// The way from the last dab to this one, in the shape's space.
    pub step: V3,
    /// The same way in the brush's own space.
    pub here: V3,
    pub plane: Plane,
    /// The box it stays in.
    pub reach: [V3; 2],
    /// Its middle goes from the first of these to the second.
    pub goes: [V3; 2],
    /// It has no end up and down.
    through: bool,
}

impl Press {
    pub fn new(dab: Dab, step: V3, through: Option<[V3; 2]>) -> Press {
        let back = back(&dab.frame).expect("a stroke lies on something with a size");
        // the tip can be square, and as thick as it is wide
        let far: V3 = std::array::from_fn(|k| dab.radius * back[k].iter().map(|x| x.abs()).sum::<f64>());
        let short = (0..3).all(|k| step[k].abs() < far[k]);
        let near = |k: usize| if short { step[k] } else { 0.0 };
        let own: [V3; 2] = [
            std::array::from_fn(|k| dab.at[k] - far[k] - near(k).max(0.0)),
            std::array::from_fn(|k| dab.at[k] + far[k] - near(k).min(0.0)),
        ];
        // the surface can have come a little out of where it was, and a ground has no end
        const MORE: f64 = 4.0;
        const MOST: f64 = 1000.0;
        let reach = through.map_or(own, |[low, high]| {
            [
                std::array::from_fn(|k| (low[k] - MORE * far[k]).clamp(dab.at[k] - MOST * far[k], own[0][k])),
                std::array::from_fn(|k| (high[k] + MORE * far[k]).clamp(own[1][k], dab.at[k] + MOST * far[k])),
            ]
        });

        Press {
            plane: Plane {
                at: dab.at,
                out: orrastra_field::unit(way(&flipped(&dab.frame), [0.0, 0.0, 1.0])),
            },
            goes: [std::array::from_fn(|k| dab.at[k] - near(k)), dab.at],
            through: through.is_some(),
            slope: flipped(&back),
            back,
            here: way(&dab.frame, step),
            step,
            reach,
            dab,
        }
    }

    /// Whether it may reach into a box around this middle, with these half sides.
    pub fn comes_to(&self, middle: V3, half: V3) -> bool {
        let mut at = way(&self.dab.frame, minus(middle, self.goes[0]));
        let mut goes = way(&self.dab.frame, minus(self.goes[1], self.goes[0]));
        let mut wide: V3 = std::array::from_fn(|r| (0..3).map(|k| (self.dab.frame[r][k] * half[k]).abs()).sum());
        if self.through {
            (at[2], goes[2], wide[2]) = (0.0, 0.0, 0.0);
        }
        let whole = dot(goes, goes);
        let on = if whole > 0.0 {
            (dot(at, goes) / whole).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let off: V3 = std::array::from_fn(|k| at[k] - on * goes[k]);
        // a tip can be square
        let far = 2f64.sqrt() * self.dab.radius + dot(wide, wide).sqrt();
        dot(off, off) <= far * far
    }

    /// How much of the brush reaches a place on its way here from the last dab. That way is short, but going by the dabs alone
    /// would leave waves as long as it is.
    pub fn passes(&self, p: V3) -> f64 {
        let dab = &self.dab;
        let step = self.here;
        let far = dot(step, step);
        if far == 0.0 || far > (0.5 * dab.radius).powi(2) {
            return dab.reaches(p);
        }
        let before = (-dot(way(&dab.frame, minus(p, dab.at)), step) / far).clamp(0.0, 1.0);
        dab.reaches(std::array::from_fn(|k| p[k] + before * self.step[k]))
    }

    /// A step in the brush's own space, in meters of the world, as one in the shape's.
    pub fn there(&self, step: V3) -> V3 {
        way(&self.back, step)
    }

    /// How long a meter of the world is in the shape at most.
    pub fn longest(&self) -> f64 {
        lengths(&self.back).into_iter().fold(0.0, f64::max)
    }

    /// How long it is there at least.
    fn shortest(&self) -> f64 {
        lengths(&self.back).into_iter().fold(f64::INFINITY, f64::min)
    }

    /// How far a place is from the solid of *Boolean* on its way here from the last dab, in the shape's space.
    pub fn solid(&self, solid: Solid, p: V3) -> f64 {
        let step = self.here;
        let here = way(&self.dab.frame, minus(p, self.dab.at));
        let far = dot(step, step);
        let before = if !solid.slides() || far == 0.0 || far > self.dab.radius.powi(2) {
            0.0
        } else {
            (-dot(here, step) / far).clamp(0.0, 1.0)
        };
        let half = self.dab.radius / SOLID;
        let mut q: V3 = std::array::from_fn(|k| (here[k] + before * step[k]) / half);
        if solid == Solid::Branch {
            // crooked: how far aside it is goes by the place, so each dab begins where the last one ended
            let size = 0.8 * half * self.longest();
            let aside = |at: V3, n: f64| noise([at[0] / size, at[1] / size, at[2] / size + 7.0 * n]) - 0.5;
            let at = |n: f64| {
                let [now, was] = [self.dab.at, minus(self.dab.at, self.step)].map(|at| aside(at, n));
                now + before * (was - now)
            };
            q[1] -= 0.5 * at(0.0);
            q[2] -= 0.25 * at(1.0);
            // and so a step along it can be this much longer than it looks
            return 0.7 * half * solid.distance(q) * self.shortest();
        }
        half * solid.distance(q) * self.shortest()
    }
}

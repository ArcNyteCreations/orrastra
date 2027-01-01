// SPDX-License-Identifier: GPL-3.0-or-later
//! What moves while the shutter of a camera is open, worked out from the scene: as few moments as each thing needs.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_jobs::Job;
use orrastra_nodes::camera::{Lens, Shot, shutter_curve};
use orrastra_nodes::light::Light;
use orrastra_render::{Exposure, Lamp, Lines, Moves, Rolling, Rows, Subject, View};
use orrastra_scene::{
    Matrix, Name, Rotation, STILL, Scene, Time, V3, after, back, flipped, minus, nearest, unit, volume,
};

use crate::engine::{lamp, rows};
use crate::parts::{Parts, is_lit_by_keys};

/// When a picture gets its light.
#[derive(Clone, Debug, PartialEq)]
pub struct Shutter {
    /// It opens and closes so many frames after the one it shows.
    pub open: [f64; 2],
    curve: Vec<[f64; 2]>,
    rolling: Option<Rolling>,
}

impl Shutter {
    /// That of the scene's renders, or of a camera with one of its own. None when nothing is to blur.
    pub fn of(scene: &Scene, lens: Option<&Lens>) -> Result<Option<Shutter>> {
        if scene.render_setting("motion_blur") != &true.into() {
            return Ok(None);
        }
        let own = lens.filter(|lens| lens.get("own_shutter") == &true.into());
        let get = |id: &str| own.map_or_else(|| scene.render_setting(id), |lens| lens.get(id));
        let (word, number) = (
            |id| get(id).text().unwrap_or_default(),
            |id| get(id).number().unwrap_or_default(),
        );
        let long = match own {
            Some(_) => number("shutter_angle") / 360.0,
            None => number("shutter"),
        };
        let from = match word("shutter_at") {
            "start" => 0.0,
            "end" => -long,
            _ => -0.5 * long,
        };
        let lines = match word("rolling") {
            "top_bottom" => Some(Lines::Top),
            "bottom_top" => Some(Lines::Bottom),
            "left_right" => Some(Lines::Left),
            "right_left" => Some(Lines::Right),
            _ => None,
        };
        Ok(Some(Shutter {
            open: [from, from + long],
            curve: shutter_curve(word("shutter_curve"))?,
            rolling: lines.map(|from| Rolling {
                from,
                line: number("rolling_share") as f32,
            }),
        }))
    }

    /// The time of the frame itself, from 0 as it opens to 1 as it closes.
    fn frame(&self) -> f64 {
        let [from, to] = self.open;
        (-from / (to - from).max(1e-9)).clamp(0.0, 1.0)
    }

    /// The camera at moments evenly apart while it is open, or none when it stands still. `at` tells how it is at a frame. Where it jumps, it stays
    /// as it is at `frame`.
    pub fn shots(&self, frame: f64, at: impl Fn(f64) -> Shot) -> Vec<Shot> {
        /// So that the way of one that shakes or goes along with something that turns is smooth.
        const MANY: usize = 32;
        let [from, to] = self.open;
        let mut all: Vec<Shot> = (0..=MANY)
            .map(|i| at(frame + from + (to - from) * i as f64 / MANY as f64))
            .collect();
        let ahead = |shot: &Shot| unit(minus(shot.target, shot.eye)).unwrap_or_default();
        hold(&mut all, self.frame(), |a, b| long(minus(a.eye, b.eye)));
        hold(&mut all, self.frame(), |a, b| {
            long(minus(ahead(a), ahead(b))) + long(minus(a.up, b.up))
        });
        if all.windows(2).all(|two| two[0] == two[1]) {
            all.clear();
        }
        all
    }

    /// How a picture is taken through it, from a camera at these moments.
    pub fn exposure(&self, views: Vec<View>) -> Exposure {
        Exposure {
            views,
            frame: self.frame() as f32,
            curve: self.curve.clone(),
            rolling: self.rolling,
        }
    }
}

/// Where something is at one moment, and the light it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pose {
    pub place: Matrix,
    pub light: Option<Light>,
}

/// One of the things that can move.
struct Course {
    /// The box around it, in its own space.
    around: [V3; 2],
    /// At moments evenly apart, the first as the shutter opens.
    all: Vec<Pose>,
    /// At two that no even part comes to, so what turns around once in every step isn't taken for still.
    odd: Vec<(f64, Pose)>,
}

/// Apart from all halves, thirds and quarters.
const ODD: [f64; 2] = [0.382, 0.809];
/// Of its size or its way, whichever is longer: how far off something may be between two moments.
const OFF: f64 = 0.002;
/// Into so many steps a shutter's time is cut at most to ask the scene, and so many moments the engine gets.
const STEPS: usize = 64;
const MOMENTS: usize = 256;
/// The engine goes straight from moment to moment, so what turns gets one every so many degrees.
const DEGREES: f64 = 3.0;

fn long(v: V3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// From one place to the next with its turn apart: an axis and how many degrees about it, and how it is stretched.
struct Step {
    from: Matrix,
    to: Matrix,
    /// None when it can't be told apart: then it goes straight.
    turns: Option<([f64; 4], [[f64; 3]; 3])>,
}

impl Step {
    fn new(from: &Matrix, to: &Matrix) -> Step {
        let by = back(&from.turn).map(|back| after(&to.turn, &back));
        Step {
            from: *from,
            to: *to,
            turns: by.filter(|by| volume(by) > 0.0).map(|by| {
                let turn = nearest(&by);
                let Rotation::AxisAngle(about) = Rotation::AxisAngle([0.0, 0.0, 0.0, 1.0]).with(&turn) else {
                    unreachable!("it is written the same way");
                };
                (about, after(&flipped(&turn), &by))
            }),
        }
    }

    fn degrees(&self) -> f64 {
        self.turns.map_or(0.0, |([degrees, ..], _)| degrees.abs())
    }

    fn at(&self, share: f64) -> Matrix {
        let mixed = |a: f64, b: f64| a + (b - a) * share;
        let all = |a: &[V3; 3], b: &[V3; 3]| -> [V3; 3] {
            std::array::from_fn(|r| std::array::from_fn(|c| mixed(a[r][c], b[r][c])))
        };
        Matrix {
            turn: match self.turns {
                _ if share <= 0.0 => self.from.turn,
                _ if share >= 1.0 => self.to.turn,
                Some(([degrees, x, y, z], stretch)) => {
                    let turn = Rotation::AxisAngle([degrees * share, x, y, z]).turn();
                    after(&after(&turn, &all(&STILL, &stretch)), &self.from.turn)
                }
                None => all(&self.from.turn, &self.to.turn),
            },
            at: std::array::from_fn(|k| mixed(self.from.at[k], self.to.at[k])),
        }
    }
}

/// Where a jump comes, what is on the other side of it from the frame is as next to it: nothing smears over a jump. It is one when it goes further in
/// one step than in any other by far.
fn hold<T: Clone>(all: &mut [T], frame: f64, far: impl Fn(&T, &T) -> f64) {
    let steps: Vec<f64> = all.windows(2).map(|two| far(&two[0], &two[1])).collect();
    let Some((i, most)) = steps.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)) else {
        return;
    };
    let others = steps.iter().enumerate().filter(|(k, _)| *k != i);
    let other = others.map(|(_, x)| *x).fold(0.0, f64::max);
    if most <= 8.0 * other {
        return;
    }
    let (before, past) = all.split_at_mut(i + 1);
    if (frame * steps.len() as f64).round() as usize <= i {
        past.fill(before[i].clone());
    } else {
        before.fill(past[0].clone());
    }
}

impl Course {
    fn corners(&self, place: &Matrix) -> [V3; 8] {
        let [low, high] = self.around;
        std::array::from_fn(|i| place.point(std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] })))
    }

    fn far(&self, a: &Matrix, b: &Matrix) -> f64 {
        let both = self.corners(a).into_iter().zip(self.corners(b));
        both.map(|(a, b)| long(minus(a, b))).fold(0.0, f64::max)
    }

    fn is_still(&self) -> bool {
        let first = &self.all[0];
        self.all
            .iter()
            .chain(self.odd.iter().map(|(_, s)| s))
            .all(|s| s == first)
    }

    /// Whether the moments there are tell where it was at these, too.
    fn tells<'a>(&self, others: impl IntoIterator<Item = &'a (f64, Pose)>) -> bool {
        let first = self.corners(&self.all[0].place);
        let size = long(minus(first[0], first[7]));
        let way = self.all.iter().map(|s| self.far(&self.all[0].place, &s.place));
        let off = OFF * way.fold(size, f64::max) + 1e-9;
        others.into_iter().all(|(time, stood)| {
            let at = time * (self.all.len() - 1) as f64;
            let i = (at as usize).min(self.all.len() - 2);
            let step = Step::new(&self.all[i].place, &self.all[i + 1].place);
            self.far(&step.at(at - i as f64), &stood.place) <= off
        })
    }

    /// As the engine gets it: straight from one to the next.
    fn finely(&self) -> Vec<Pose> {
        let steps: Vec<Step> = self
            .all
            .windows(2)
            .map(|two| Step::new(&two[0].place, &two[1].place))
            .collect();
        let most = steps.iter().map(Step::degrees).fold(0.0, f64::max);
        let pieces = ((most / DEGREES).ceil() as usize).clamp(1, MOMENTS / steps.len());
        let mut all = vec![self.all[0].clone()];
        for (step, two) in steps.iter().zip(self.all.windows(2)) {
            all.extend((1..=pieces).map(|k| Pose {
                place: step.at(k as f64 / pieces as f64),
                light: two[usize::from(2 * k >= pieces)].light,
            }));
        }
        all
    }
}

/// How these went while the shutter was open, or None for what stood still. `at` tells where those of the given numbers were at a time from 0 to 1.
pub(crate) fn courses(
    around: &[[V3; 2]],
    frame: f64,
    mut at: impl FnMut(&[usize], f64) -> Result<Vec<Pose>>,
) -> Result<Vec<Option<Vec<Pose>>>> {
    let mut done: Vec<Option<Vec<Pose>>> = vec![None; around.len()];
    let mut left: Vec<usize> = (0..around.len()).collect();
    if left.is_empty() {
        return Ok(done);
    }
    let mut first = vec![];
    for time in [0.0, 0.5, 1.0, ODD[0], ODD[1]] {
        first.push(at(&left, time)?.into_iter());
    }
    let mut all: Vec<Course> = around
        .iter()
        .map(|around| {
            let mut next = |i: usize| first[i].next().expect("one for each");
            Course {
                around: *around,
                all: [0, 1, 2].map(&mut next).to_vec(),
                odd: vec![(ODD[0], next(3)), (ODD[1], next(4))],
            }
        })
        .collect();
    left.retain(|i| {
        let course = &all[*i];
        let is_done = course.is_still() || course.tells(&course.odd);
        if is_done && !course.is_still() {
            done[*i] = Some(course.finely());
        }
        !is_done
    });
    let mut steps = 2;
    while !left.is_empty() {
        let mut new: Vec<Vec<(f64, Pose)>> = vec![vec![]; left.len()];
        for k in 0..steps {
            let time = (k as f64 + 0.5) / steps as f64;
            for (new, stood) in new.iter_mut().zip(at(&left, time)?) {
                new.push((time, stood));
            }
        }
        steps *= 2;
        let mut new = new.into_iter();
        left.retain(|i| {
            let (course, new) = (&mut all[*i], new.next().expect("one for each"));
            let mut is_done = steps >= STEPS || course.tells(new.iter().chain(&course.odd));
            let mut between = new.into_iter().map(|(_, stood)| stood);
            let before = std::mem::take(&mut course.all);
            course.all = before
                .into_iter()
                .flat_map(|s| [Some(s), between.next()])
                .flatten()
                .collect();
            if steps >= 16 {
                let here = course.all.clone();
                let size = Course {
                    all: vec![],
                    odd: vec![],
                    ..*course
                };
                hold(&mut course.all, frame, |a, b| size.far(&a.place, &b.place));
                is_done |= here != course.all;
            }
            if is_done && course.all.iter().any(|s| *s != course.all[0]) {
                done[*i] = Some(course.finely());
            }
            !is_done
        });
    }
    Ok(done)
}

impl Parts {
    /// What of a subject made of these moves while the shutter is open: objects and lamps by their own places. For jobs only.
    pub fn moves(&self, subject: &Subject, scene: &Scene, shutter: &Shutter, job: &Arc<Job>) -> Result<Moves> {
        let movers = scene.movers();
        let moves = |id: &Name| movers.contains(id);
        let parts = self.all.iter().zip(0..).filter(|(part, _)| moves(&part.object));
        let parts: Vec<(u32, &Name)> = parts.map(|(part, number)| (number, &part.object)).collect();
        let lit = self.empties.iter().filter(|e| e.light.is_some()).zip(0..);
        let lit = lit.filter(|(e, _)| {
            let object = scene.objects().get(&e.object);
            moves(&e.object) || object.is_some_and(|object| is_lit_by_keys(scene, object))
        });
        let lamps: Vec<(u32, &Name)> = lit.map(|(e, number)| (number, &e.object)).collect();
        let of_part = |(number, _): &(u32, &Name)| {
            let object = subject.objects.get(*number as usize).copied().unwrap_or_default();
            [object.low, object.high].map(|p| p.map(f64::from))
        };
        let around: Vec<[V3; 2]> = parts
            .iter()
            .map(of_part)
            .chain(lamps.iter().map(|_| [[-0.5; 3], [0.5; 3]]))
            .collect();
        let names: Vec<&Name> = parts.iter().chain(&lamps).map(|(_, name)| *name).collect();
        let [from, to] = shutter.open;
        let ways = courses(&around, shutter.frame(), |ids, time| {
            let time = Time {
                frame: self.of.1.frame + from + (to - from) * time,
                ..self.of.1
            };
            self.poses(scene, time, ids.iter().map(|i| names[*i].clone()).collect(), job)
        })?;
        let mut ways = ways.into_iter();
        let by_part: HashMap<u32, Vec<Pose>> = parts
            .iter()
            .zip(ways.by_ref())
            .filter_map(|((number, _), way)| Some((*number, way?)))
            .collect();
        let taken = |way: &[Pose], part: u32, own: &Rows| -> Vec<Rows> {
            let back = &self.all[part as usize].back;
            way.iter().map(|s| rows(&s.place.of(back), own)).collect()
        };
        let things = subject.things.iter().zip(0..).filter_map(|(thing, number)| {
            let way = by_part.get(&thing.id)?;
            Some((number, taken(way, thing.id, &thing.place)))
        });
        let object = |(part, way): (&u32, &Vec<Pose>)| (*part, way.iter().map(|s| rows(&s.place, &OWN)).collect());
        let lamps = lamps.iter().zip(ways).filter_map(|((number, _), way)| {
            let all: Option<Vec<Lamp>> = way?.iter().map(|s| Some(lamp(s.light.as_ref()?, &s.place))).collect();
            Some((*number, all?))
        });
        Ok(Moves {
            things: things.collect(),
            objects: by_part.iter().map(object).collect(),
            lamps: lamps.collect(),
        })
    }
}

const OWN: Rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

#[cfg(test)]
mod tests {
    use super::*;

    /// Something a meter wide, and how it goes, asked of the scene so many times.
    fn course(frame: f64, go: impl Fn(f64) -> Matrix) -> (Option<Vec<Pose>>, usize) {
        let mut asked = 0;
        let all = courses(&[[[-0.5; 3], [0.5; 3]]], frame, |_, time| {
            asked += 1;
            Ok(vec![Pose {
                place: go(time),
                light: None,
            }])
        });
        (all.unwrap().remove(0), asked)
    }

    fn turned(degrees: f64) -> Matrix {
        Matrix {
            turn: Rotation::AxisAngle([degrees, 0.0, 0.0, 1.0]).turn(),
            at: [3.0, 0.0, 0.0],
        }
    }

    #[test]
    fn each_gets_the_moments_it_needs() {
        let (way, asked) = course(0.5, |t| Matrix::moved([t, 0.0, 0.0]));
        assert_eq!((way.unwrap().len(), asked), (3, 5));
        assert!(course(0.5, |_| Matrix::NONE).0.is_none());
        // a wheel that turns around twice, which is back where it was at every even moment
        let (way, _) = course(0.5, |t| turned(720.0 * t));
        let way = way.unwrap();
        let share = |i: usize| i as f64 / (way.len() - 1) as f64;
        assert!(way.len() > 200);
        for (i, stood) in way.iter().enumerate() {
            assert!(stood.place.same(&turned(720.0 * share(i)), 1e-3), "{i}: {stood:?}");
        }
    }

    #[test]
    fn nothing_smears_over_a_jump() {
        // it is elsewhere from the frame on, or right after it
        for (frame, jumps, stays) in [(0.5, 0.5, 9.0), (0.5, 0.501, 0.0), (0.0, 0.7, 0.0), (1.0, 1.0, 9.0)] {
            let (way, _) = course(frame, |t| Matrix::moved([if t < jumps { 0.0 } else { 9.0 }, 0.0, 0.0]));
            assert!(way.is_none(), "{way:?} {stays}");
        }
        // one that moves on the way jumps too: each side of it goes on as it went
        let (way, _) = course(0.5, |t| Matrix::moved([if t < 0.6 { t } else { 50.0 + t }, 0.0, 0.0]));
        let way = way.unwrap();
        assert!(way.iter().all(|s| s.place.at[0] <= 0.6) && way.last().unwrap().place.at[0] > 0.5);
    }
}

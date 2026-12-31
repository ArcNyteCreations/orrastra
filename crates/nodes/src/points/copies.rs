// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies that stay light: made, moved, taken apart and made real. How a geometry holds them is in `orrastra_geometry::copies`.

use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::copies::{AXES, Copy, DEEPEST, LOST, NO_TURN, Turn, WHICH, both, turned};
use orrastra_geometry::random::Random;
use orrastra_geometry::vector::{Vector, cross, dot, less, long, plus, times};
use orrastra_geometry::{
    Bench, Bits, Build, Column, ColumnKind, CopyChange, Cuts, Domain, Formula, Geometry, Here, Take, ValueKind,
};
use orrastra_scene::Kind;

use super::change::only_points;
use super::make::cube;
use super::{code, domain, group, only_bits};
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    code("change_copy", Sort::Rows, change),
    code("copy_to_points", Sort::Whole(boxes_need), boxes),
    code("instance_make", Sort::Rows, make),
    code("instance_on_points", Sort::Rows, on_points),
    code("instance_realize", Sort::Whole(copies_need), realize),
    code("instance_set_transform", Sort::Rows, set_transform),
    code("instance_split", Sort::Whole(split_needs), split),
    code("instance_to_points", Sort::Rows, to_points),
    code("instance_transform", Sort::Rows, transform),
];

/// The numbers of formulas in one row.
pub(super) struct Row<'a> {
    columns: &'a [&'a [f32]],
    k: usize,
    /// Which row it is of all.
    pub row: u64,
}

impl Row<'_> {
    pub fn one(&self, i: usize) -> f64 {
        f64::from(self.columns[i][self.k])
    }

    pub fn many<const N: usize>(&self, i: usize) -> [f64; N] {
        std::array::from_fn(|n| f64::from(self.columns[i][N * self.k + n]))
    }

    /// A rotation as a matrix.
    pub fn turn(&self, i: usize) -> Turn {
        let q = self.many::<4>(i);
        let size = q.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-30);
        let [w, x, y, z] = q.map(|x| x / size);
        [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - w * z),
                2.0 * (x * z + w * y),
            ],
            [
                2.0 * (x * y + w * z),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - w * x),
            ],
            [
                2.0 * (x * z - w * y),
                2.0 * (y * z + w * x),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ]
    }
}

/// `turn` after a scale along the three axes.
pub(super) fn sized(turn: &Turn, scale: Vector) -> Turn {
    turn.map(|row| std::array::from_fn(|k| row[k] * scale[k]))
}

/// Points that stand for `things`, block by block. `each` gets what the formulas give and what the point is now, and says what it
/// is then.
pub(super) fn placed(
    call: &Call,
    points: Geometry,
    things: Vec<Arc<Geometry>>,
    of: &[Formula],
    each: impl Fn(Row, Copy) -> Copy + Send + Sync + 'static,
) -> Result<Geometry> {
    let from = Here::new(&points, call.bench, Domain::Point).columns(of)?;
    let old = points.clone();
    let three = ColumnKind::Real(3);
    let kinds = [ColumnKind::Whole, three, three, three, three];
    let made = Column::several(call.bench, &points.points.cuts, kinds, from, move |i, rows, from| {
        let columns: Vec<&[f32]> = from.iter().map(|c| &**c).collect();
        let (mut which, mut numbers) = (vec![], [const { vec![] }; 4]);
        for (k, copy) in old.copies_in(i)?.into_iter().enumerate() {
            let row = Row {
                columns: &columns,
                k,
                row: rows.start + k as u64,
            };
            let new = each(row, copy);
            which.push(new.thing.map_or(-1, |thing| thing as i64));
            for (all, three) in numbers
                .iter_mut()
                .zip([new.place, new.turn[0], new.turn[1], new.turn[2]])
            {
                all.extend(three.map(|x| x as f32));
            }
        }
        let [place, x, y, z] = numbers.map(|all| bytemuck::cast_slice(&all).to_vec());
        Ok([bytemuck::cast_slice(&which).to_vec(), place, x, y, z])
    })?;
    let mut new = points;
    new.things = things.into();
    let names = [WHICH, "P", AXES[0], AXES[1], AXES[2]];
    names
        .into_iter()
        .zip(made)
        .for_each(|(name, column)| new.points.set(name, column));
    Ok(new)
}

/// All things as copies on one place, each once.
pub(super) fn once_each(call: &Call, things: Vec<Arc<Geometry>>, at: [f64; 3]) -> Result<Geometry> {
    let many = things.len();
    let cuts = Cuts::even(many as u64);
    let place = at.map(|x| x as f32).repeat(many);
    let points = Geometry::points(Column::from_vec(call.bench, &cuts, 3, place)?, cuts);
    points.standing_for(call.bench, things, (0..many as i64).collect(), &vec![NO_TURN; many])
}

/// What copies are made of. A box stands for one that is lost, with its name in the attribute [`LOST`].
pub(super) fn things(call: &Call) -> Result<Vec<Arc<Geometry>>> {
    let all = call.all("things").filter_map(|data| match data {
        Data::Geometry(geometry) => Some(Ok(geometry.clone())),
        Data::Lost(name) => Some(lost(call.bench, name).map(Arc::new)),
        _ => None,
    });
    all.collect()
}

/// The box that stands for something lost, which was called so.
pub(crate) fn lost(bench: &Bench, name: &str) -> Result<Geometry> {
    let mut stands = cube(bench, [0.2; 3], [0.0, 0.0, 0.1])?;
    let name = Arc::<str>::from(name);
    let name = Column::texts(bench, &stands.whole.cuts, move |_| Ok(vec![name.clone()]))?;
    stands.whole.set(LOST, name);
    Ok(stands)
}

fn make(call: &Call) -> Result<Vec<Data>> {
    let things = things(call)?;
    Ok(vec![once_each(call, things, call.numbers("move"))?.into()])
}

/// The turn that points `front` of a thing along `way`, its top toward `up` or the sky. Nothing without a way. A thing whose front
/// is its z has its y on top.
fn facing(front: &str, way: Vector, up: Vector) -> Turn {
    let far = long(way);
    if far < 1e-9 {
        return NO_TURN;
    }
    let way = times(way, 1.0 / far);
    let mut up = if long(up) > 1e-9 { up } else { [0.0, 0.0, 1.0] };
    // the top at a right angle to the way; where that is straight up or down, x or y takes its place
    let right = |up: Vector| plus(up, way, -dot(up, way));
    for other in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        if long(right(up)) < 1e-3 * long(up) {
            up = other;
        }
    }
    let top = right(up);
    let top = times(top, 1.0 / long(top).max(1e-30));
    let axis = match front.trim_start_matches('-') {
        "x" => 0,
        "y" => 1,
        _ => 2,
    };
    let sign = if front.starts_with('-') { -1.0 } else { 1.0 };
    let (own_way, own_top) = (times(NO_TURN[axis], sign), NO_TURN[if axis == 2 { 1 } else { 2 }]);
    let (side, own_side) = (cross(way, top), cross(own_way, own_top));
    std::array::from_fn(|i| std::array::from_fn(|k| way[i] * own_way[k] + top[i] * own_top[k] + side[i] * own_side[k]))
}

/// A thing on every point. A copy keeps the attributes of its point.
fn on_points(call: &Call) -> Result<Vec<Data>> {
    let points = call.geometry("points")?;
    ensure!(call.all("things").next().is_some(), "Nothing is wired into things");
    let mut things = things(call)?;
    if things.is_empty() {
        return Ok(vec![Geometry::empty().into()]);
    }
    if call.on("together") && things.len() > 1 {
        things = vec![once_each(call, things, [0.0; 3])?.into()];
    }
    let mut loose = Geometry::empty();
    loose.points = points.points.clone();
    loose.whole = points.whole.clone();
    let here = |name: &str| loose.points.get(name).is_some();
    let read = |name: &str| Formula::attribute(name, ValueKind::Vector, [0.0; 3]);
    let front = Some(call.word("face").to_string()).filter(|front| front != "off");
    for name in ["heading", "v", "up"] {
        let size = loose.points.get(name).map_or(3, Column::size);
        ensure!(
            front.is_none() || size == 3,
            "{name} must be a vector on each point; it has {size} numbers"
        );
    }
    let pick = call.wired("pick", ValueKind::Whole);
    let mut of = vec![
        pick.unwrap_or_else(|| call.value("pick").to(ValueKind::Whole)),
        call.turn("rotation"),
        call.vector("scale"),
        match call.on("point_size") && here("pscale") {
            true => Formula::attribute("pscale", ValueKind::Number, [0.0; 3]),
            false => Formula::number(1.0),
        },
    ];
    if front.is_some() {
        of.extend(["heading", "v", "up"].map(read));
    }
    let (turn, size) = (call.number("random_turn").to_radians(), call.number("random_size"));
    let begin = Random::new(&[call.number("seed") as u64]);
    let many = things.len() as i64;
    // drawn for each point by itself: more points, and the first ones keep theirs
    let by_chance = move |row: u64| {
        let mut random = begin.clone();
        random.skip(2 * row);
        random.numbers::<2>()
    };
    let only = only_bits(call, &loose, Domain::Point)?;
    let made = placed(call, loose, things, &of, move |row, copy| {
        let pick = row.one(0) as i64;
        let thing = if pick < 0 { row.row as i64 } else { pick } % many;
        let mut new = sized(&row.turn(1), row.many(2));
        if let Some(front) = &front {
            let heading = row.many::<3>(4);
            let way = if long(heading) > 1e-9 { heading } else { row.many(5) };
            new = both(&facing(front, way, row.many(6)), &new);
        }
        if turn > 0.0 || size > 0.0 {
            let [a, b] = by_chance(row.row);
            let (sin, cos) = (turn * a).sin_cos();
            let spin = [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]];
            new = sized(&both(&new, &spin), [1.0 + size * (2.0 * b - 1.0); 3]);
        }
        Copy {
            thing: Some(thing as usize),
            place: copy.place,
            turn: sized(&new, [row.one(3); 3]),
        }
    })?;
    Ok(vec![match only.many() == made.points.many() {
        true => made.into(),
        false => made.kept(call.bench, Domain::Point, only)?.into(),
    }])
}

/// Other places and turns for the copies where `where` is yes.
pub(super) fn moved(
    call: &Call,
    mut of: Vec<Formula>,
    each: impl Fn(&Row, Copy) -> Copy + Send + Sync + 'static,
) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let label = &call.kind.name;
    ensure!(
        geometry.points.many() == 0 || geometry.copied(call.bench)?.many() > 0,
        "{label} changes copies, and there are none here; make them with Instance on Points or Geometry to Instance"
    );
    let only = call.wired("where", ValueKind::Yes);
    let last = of.len();
    of.push(only.unwrap_or_else(|| Formula::number(1.0)));
    let made = placed(
        call,
        geometry.clone(),
        geometry.things.to_vec(),
        &of,
        move |row, copy| match copy.thing.is_some() && row.one(last) > 0.5 {
            true => each(&row, copy),
            false => copy,
        },
    )?;
    Ok(vec![made.into()])
}

/// Scales, turns and moves every copy by its own values.
fn transform(call: &Call) -> Result<Vec<Data>> {
    let own = call.word("space") == "own";
    let of = vec![
        call.vector("move"),
        call.turn("rotation"),
        call.vector("scale"),
        call.vector("pivot"),
    ];
    moved(call, of, move |row, copy| {
        let turn = sized(&row.turn(1), row.many(2));
        let pivot = row.many(3);
        let by = less(plus(pivot, row.many(0), 1.0), turned(&turn, pivot));
        let (place, turn) = match own {
            true => (plus(copy.place, turned(&copy.turn, by), 1.0), both(&copy.turn, &turn)),
            false => (plus(by, turned(&turn, copy.place), 1.0), both(&turn, &copy.turn)),
        };
        Copy { place, turn, ..copy }
    })
}

/// Puts every copy where a matrix says.
fn set_transform(call: &Call) -> Result<Vec<Data>> {
    let matrix = call.matrix("matrix")?;
    let of = matrix[..3].iter().flatten().cloned().collect();
    moved(call, of, |row, copy| Copy {
        place: std::array::from_fn(|i| row.one(4 * i + 3)),
        turn: std::array::from_fn(|i| std::array::from_fn(|k| row.one(4 * i + k))),
        ..copy
    })
}

/// Other numbers for a single copy. The rest is what comes in, block for block.
fn change(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let way = call
        .word("copy")
        .split('/')
        .map(|id| id.trim().parse())
        .collect::<Result<Vec<i64>, _>>();
    let way = way.ok().filter(|way| way.len() <= DEEPEST);
    let way = way.ok_or_else(|| anyhow!("Copy takes the ids of a copy with / between, such as 12/7. Point at it in the view and right click to change it"))?;
    let material = call.word("material").trim();
    let change = CopyChange {
        moved: call.numbers("move"),
        turn: orrastra_scene::turned(call.numbers("rotate")),
        size: call.numbers("scale"),
        hidden: call.on("hide"),
        material: (!material.is_empty()).then(|| material.into()),
    };
    // one that is gone changes nothing
    let made = geometry.with_copy_changed(call.bench, &way, &change)?;
    Ok(vec![made.unwrap_or_else(|| geometry.clone()).into()])
}

/// A plain point where each copy was, with the copy's attributes.
fn to_points(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let (copies, only) = (geometry.copied(call.bench)?, only_bits(call, geometry, Domain::Point)?);
    let stays = Bits::of((0..geometry.points.many()).map(|row| copies.get(row) && only.get(row)));
    let sized = geometry.set(call.bench, Domain::Point, &[("pscale", call.value("size"))], None)?;
    let kept = sized.kept(call.bench, Domain::Point, stays)?;
    Ok(vec![kept.without_copies().into()])
}

fn copies_need(call: &Call) -> Result<u64> {
    let one = call.geometries("geometry").next();
    Ok(one.map_or(0, |g| g.points.many() * size_of::<Copy>() as u64))
}

/// Copies as points and faces that can be changed one by one.
fn realize(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let levels = match call.number("levels") as usize {
        0 => DEEPEST,
        levels => levels,
    };
    let only = match call.any("where") {
        Some(_) => Some(only_bits(call, geometry, Domain::Point)?),
        None => None,
    };
    Ok(vec![geometry.real_in(call.bench, only.as_ref(), levels)?.into()])
}

fn split_needs(call: &Call) -> Result<u64> {
    let one = call.geometries("geometry").next();
    Ok(one.map_or(0, |g| g.held_needs(2) + g.order_needs(domain(call, "on"))))
}

/// A copy for each group of faces or points. The number of the group stays on it as `split_group`.
fn split(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let on = domain(call, "on");
    let of = call.wired("group", ValueKind::Whole);
    let of = of.unwrap_or_else(|| call.value("group").to(ValueKind::Whole));
    let numbers = Here::new(&geometry, call.bench, on).whole(&of)?;
    let only = only_bits(call, &geometry, on)?;
    let mut rows = only.rows(0..only.many());
    rows.sort_by_key(|row| numbers[*row as usize]);
    let held = geometry.held(call.bench)?;
    let (mut parts, mut names) = (vec![], vec![]);
    for rows in rows.chunk_by(|a, b| numbers[*a as usize] == numbers[*b as usize]) {
        names.push(numbers[rows[0] as usize]);
        let build = match on {
            Domain::Point => only_points(rows.to_vec()),
            _ => {
                let corners: Vec<u64> = rows
                    .iter()
                    .flat_map(|face| held.face(*face as usize))
                    .map(|c| c as u64)
                    .collect();
                let mut points: Vec<u64> = corners.iter().map(|c| held.point[*c as usize] as u64).collect();
                let of = points.clone();
                points.sort_unstable();
                points.dedup();
                let new = |p: &u64| points.binary_search(p).expect("just put there") as u64;
                let mut start = vec![0];
                for face in rows {
                    start.push(start[start.len() - 1] + held.face(*face as usize).len() as u64);
                }
                Build {
                    point: of.iter().map(new).collect(),
                    start,
                    closed: rows.iter().map(|face| held.closed[*face as usize]).collect(),
                    points: Take::These(points),
                    corners: Take::These(corners),
                    faces: Take::These(rows.to_vec()),
                }
            }
        };
        parts.push(Arc::new(geometry.rebuilt(call.bench, build)?));
    }
    let mut made = once_each(call, parts, [0.0; 3])?;
    let names = Column::from_vec(call.bench, &made.points.cuts, 1, names)?;
    made.points.set("split_group", names);
    let number = Formula::attribute("split_group", ValueKind::Whole, [0.0; 3]);
    Ok(vec![made.into(), Data::Value(number)])
}

/// More rigid boxes than this no solver can hold.
const MOST_BOXES: u64 = 1_000_000;

fn boxes_need(call: &Call) -> Result<u64> {
    let one = call.geometries("geometry").next();
    Ok(one.map_or(0, |g| 100 * g.points.many()))
}

/// A box for a rigid solver on every point: a row for each, its `name`, `half_extents`, `density`, `velocity`, `rotation` and
/// `sound_material` as attributes. What the points say themselves goes before the settings. One without a name of its own gets its
/// number, as in `.0003`: the full name begins with the id of the node, which is not known here.
fn boxes(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let bench = call.bench;
    let mut points = Geometry::empty();
    points.points = geometry.points.clone();
    let mut numbers = Column::make(bench, &points.points.cuts, 1, |rows| {
        Ok(rows.map(|row| row as i64).collect())
    })?;
    if let Some(group) = group(call, &geometry, Domain::Point)? {
        points.points.set("", numbers);
        points = points.kept(bench, Domain::Point, group.bits(bench)?)?;
        numbers = points.points.get("").expect("just set").clone();
    }
    let many = points.points.many();
    ensure!(
        many <= MOST_BOXES,
        "{many} points would make too many rigid boxes; {MOST_BOXES} is the most. Scatter fewer points or use a group"
    );
    let numbers = numbers.all::<i64>()?;
    let from = points.points.clone();
    let read = |name: &str, size: usize| -> Result<Option<Formula>> {
        let Some(column) = from.get(name) else { return Ok(None) };
        let what = if size == 1 { "number" } else { "vector" };
        ensure!(
            column.kind != ColumnKind::Text && column.size() == size,
            "The point attribute {name} should be a {what}"
        );
        let kind = if size == 1 {
            ValueKind::Number
        } else {
            ValueKind::Vector
        };
        Ok(Some(Formula::attribute(name, kind, [0.0; 3])))
    };
    let mut half = Formula::vector(call.numbers("half_extents"));
    for (name, size) in [("pscale", 1), ("scale", 3)] {
        if let Some(by) = read(name, size)? {
            half = half * by;
        }
    }
    let none = || Formula::vector([0.0; 3]);
    let density = read("density", 1)?.unwrap_or_else(|| Formula::number(call.number("density")));
    let of = [
        half,
        density,
        read("v", 3)?.unwrap_or_else(none),
        read("rotation", 3)?.unwrap_or_else(none),
    ];
    let [half, density, velocity, rotation] = points.numbers(bench, Domain::Point, of)?;
    let setting = |id: &str| {
        let mut all = call.kind.settings.iter();
        &all.find(|s| &*s.id == id).expect("a setting of this type").kind
    };
    if let Kind::Number(may) = setting("density") {
        let fits = |x: &f32| (may.min..=may.max).contains(&f64::from(*x));
        if let Some(row) = density.iter().position(|x| !fits(x)) {
            bail!(
                "Point {} has a density of {}; it has to be from {} to {} kg for each cubic meter",
                numbers[row],
                density[row],
                may.min,
                may.max
            );
        }
    }
    let texts = |name: &str| -> Result<Vec<Arc<str>>> {
        match from.get(name).filter(|column| column.kind == ColumnKind::Text) {
            Some(column) => column.all_texts(),
            None => Ok(vec!["".into(); many as usize]),
        }
    };
    let mut seen = std::collections::HashSet::new();
    let (mut names, mut sounds) = (texts("name")?, texts("sound_material")?);
    for (name, number) in names.iter_mut().zip(&numbers) {
        if name.is_empty() {
            *name = format!(".{number:04}").into();
        }
        ensure!(
            seen.insert(name.clone()),
            "Two points are named {name}; each name must be there once"
        );
    }
    let Kind::Choice(known) = setting("sound_material") else {
        bail!("It is not known which materials sound how");
    };
    for sound in &mut sounds {
        if sound.is_empty() {
            *sound = call.word("sound_material").into();
        } else if !known.iter().any(|choice| **choice == **sound) {
            *sound = "auto".into();
        }
    }
    let half = half.iter().map(|x| x.abs().clamp(0.005, 50.0)).collect();
    let mut made = Geometry::empty();
    made.points = orrastra_geometry::Rows::new(from.cuts.clone());
    made.points.ids = from.ids.clone();
    made.points
        .set("P", from.get("P").expect("points have a place").clone());
    let real = |size, numbers| Column::from_vec(bench, &from.cuts, size, numbers);
    made.points.set("half_extents", real(3, half)?);
    made.points.set("density", real(1, density)?);
    made.points.set("velocity", real(3, velocity)?);
    made.points.set("rotation", real(3, rotation)?);
    for (name, all) in [("name", names), ("sound_material", sounds)] {
        let column = Column::texts(bench, &from.cuts, move |rows| {
            Ok(all[rows.start as usize..rows.end as usize].to_vec())
        })?;
        made.points.set(name, column);
    }
    Ok(vec![Data::Objects(Arc::new(made))])
}

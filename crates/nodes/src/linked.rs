// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene used as one object in another. Whoever shows it holds what came out of it, never its recipe: that is read by the job
//! that needs it, and let go with it.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::SystemTime;

use anyhow::{Result, bail, ensure};
use orrastra_geometry::copies::Turn;
use orrastra_geometry::{Column, Cuts, Geometry, Ids};
use orrastra_scene::outside::{self, Print};
use orrastra_scene::{Frames, Matrix, Name, Object, Scene, Value};
use orrastra_store::Sum;

use crate::channels::{at, places};
use crate::engine::Broke;
use crate::left_out::Left;
use crate::light::never_a_shape;
use crate::plan::{Codes, Plan, Within};
use crate::points::lost;
use crate::shapes::to_mesh::{How, mesh};
use crate::upstream::came;
use crate::{Call, Data, Key, NodeCode, Reads, Sort, Time, Wrong};

const TYPE: &str = "linked_scene";
/// Links in links in links. Copies of copies go no deeper.
const DEEPEST: usize = 12;

pub(crate) const CODES: &[NodeCode] = &[NodeCode {
    of: TYPE,
    version: 1,
    reads: &[Reads::Scene("path")],
    sort: Sort::Upstream,
    work,
}];

/// What has to be known of a scene file to tell whether its result is still the same. Kept for as long as the program runs, by what
/// is in the file.
struct About {
    /// The files it reads, and whether each is a linked scene.
    files: Vec<(Name, bool)>,
    /// It is the same at every frame, the scenes it links left out.
    still: bool,
}

/// How a file was when it was looked at. None: it was not there, or is on a server that nobody said may be looked at.
pub(crate) type Seen = Option<(u64, SystemTime)>;

pub(crate) fn seen(path: &Path) -> Seen {
    if path.to_str().is_some_and(|path| outside::waits(path).is_some()) {
        return None;
    }
    let about = path.metadata().ok()?;
    Some((about.len(), about.modified().ok()?))
}

/// What a scene file is made from, with all that it links.
#[derive(Clone)]
pub(crate) struct Look {
    /// Another one means that something in it is another.
    pub sum: Sum,
    pub still: bool,
    /// All files it goes by.
    pub files: Arc<BTreeSet<PathBuf>>,
}

/// Looks at a scene file and at all it reads. Fails when it can't be a part of the scenes that are being worked out, `within`, and
/// then also gives the files where that can be mended.
pub(crate) fn look(
    codes: &Codes,
    path: &str,
    time: Time,
    within: &[Name],
) -> Result<Look, (anyhow::Error, BTreeSet<PathBuf>)> {
    let (mut way, mut known) = (within.to_vec(), HashMap::new());
    look_in(codes, path, time, &mut way, &mut known).map_err(|e| {
        // the way still leads to where it failed
        let mut files: BTreeSet<_> = way.iter().map(|file| PathBuf::from(&**file)).collect();
        files.insert(path.into());
        (e, files)
    })
}

type Known = HashMap<Name, Look>;

fn look_in(codes: &Codes, path: &str, time: Time, within: &mut Vec<Name>, known: &mut Known) -> Result<Look> {
    let name = outside::file_name(path);
    if within.iter().any(|one| **one == *path) {
        bail!("{name} is made from itself: its links go in a circle");
    }
    ensure!(
        within.len() < DEEPEST,
        "{name} is a scene in a scene in a scene, more than {DEEPEST} deep. Link it further out"
    );
    if let Some(look) = known.get(path) {
        return Ok(look.clone());
    }
    let mut files = BTreeSet::from([PathBuf::from(path)]);
    let gone = |files| Look {
        sum: Sum::of(b"gone"),
        still: true,
        files: Arc::new(files),
    };
    if outside::waits(path).is_some() {
        return Ok(gone(files));
    }
    let Ok(print) = Print::of(Path::new(path)) else {
        return Ok(gone(files));
    };
    let mut key = blake(&print);
    let mut still = true;
    within.push(path.into());
    // one that can't be read says so when it is worked out
    if let Ok(about) = about(codes, path, &print, time, within) {
        still = about.still;
        for (file, is_scene) in &about.files {
            if *is_scene {
                let look = look_in(codes, file, time, within, known)?;
                key.extend(look.sum.0);
                still &= look.still;
                files.extend(look.files.iter().cloned());
            } else {
                let there = outside::waits(file).is_none().then(|| Print::of(Path::new(&**file)));
                key.extend(there.and_then(Result::ok).map_or(vec![0], |print| blake(&print)));
                files.insert(PathBuf::from(&**file));
            }
        }
    }
    within.pop();
    let look = Look {
        sum: Sum::of(&key),
        still,
        files: files.into(),
    };
    known.insert(path.into(), look.clone());
    Ok(look)
}

/// With its date and size: of a big file not all is read.
fn blake(print: &Print) -> Vec<u8> {
    [&print.sum.0[..], &print.size.to_le_bytes(), &print.date.to_le_bytes()].concat()
}

fn about(codes: &Codes, path: &str, print: &Print, time: Time, within: &[Name]) -> Result<Arc<About>> {
    /// More than anyone links. Then it begins anew.
    const MANY: usize = 100_000;
    static ALL: LazyLock<Mutex<HashMap<Sum, Arc<About>>>> = LazyLock::new(Mutex::default);
    let all = || ALL.lock().unwrap_or_else(PoisonError::into_inner);
    // where the file is counts too: what it reads is told by the way from there
    let key = Sum::of(&[&blake(print), path.as_bytes()].concat());
    if let Some(known) = all().get(&key) {
        return Ok(known.clone());
    }
    let mut scene = orrastra_scene::open(Path::new(path), |_| Ok(()))?;
    scene.set_home(Path::new(path).parent());
    let mut plan = Plan::new(codes, inside(&scene, time, within));
    let shown = shown(&scene, time);
    let mut frames = Frames::ALL;
    for (_, object) in &shown {
        frames = frames.and(object.node().map_or(Frames::ALL, |node| plan.spec(node).frames));
    }
    let movers = scene.movers();
    let blinks = scene.all_driven(&["render"]);
    let blink = scene.objects().iter().any(|(_, object)| blinks(object.all()));
    let moves = blink || frames != Frames::ALL || shown.iter().any(|(id, _)| movers.contains(*id));
    let mut links: BTreeSet<Name> = scene
        .nodes()
        .iter()
        .filter_map(|(_, node)| linked(node.setting("path"), &node.kind))
        .collect();
    let opened = inside(&scene, time, within);
    links.extend(
        opened
            .scene()
            .nodes()
            .iter()
            .filter_map(|(_, node)| linked(node.setting("path"), &node.kind)),
    );
    let files = scene
        .outside()
        .into_keys()
        .filter(|file| !links.contains(file))
        .map(|file| (file, false));
    let files = files.chain(links.iter().map(|link| (link.clone(), true)));
    let about = Arc::new(About {
        files: files.collect(),
        still: !moves,
    });
    let mut all = all();
    if all.len() > MANY {
        all.clear();
    }
    all.insert(key, about.clone());
    Ok(about)
}

fn linked(path: Option<&Value>, kind: &str) -> Option<Name> {
    path?
        .text()
        .filter(|path| kind == TYPE && !path.is_empty())
        .map(Into::into)
}

fn inside(scene: &Scene, time: Time, links: &[Name]) -> Within {
    Within {
        links: links.into(),
        ..Within::new(scene.clone(), time)
    }
}

/// The objects with a shape that a render shows. What stands in the scene only to work with stays there.
fn shown(scene: &Scene, time: Time) -> Vec<(&Name, &Arc<Object>)> {
    let (shows, blinks) = (scene.all_shown("render"), scene.all_driven(&["render"]));
    let now = at(time).object;
    // a camera is only of use in its own scene, and the lights of another one don't come along yet
    let all = scene.objects().iter();
    let all = all.filter(|(_, object)| object.node().is_some_and(|node| !never_a_shape(scene, node)));
    all.filter(|(id, object)| match blinks(object.all()) {
        true => shows(&now(scene, id, object, time)),
        false => shows(object),
    })
    .collect()
}

/// An object of the scene, as a copy of what its node makes.
struct Stands {
    id: Name,
    label: Name,
    place: Matrix,
    node: Name,
}

fn work(call: &Call) -> Result<Vec<Data>> {
    let path = call.file("path")?;
    let bench = call.bench;
    let mut scene = orrastra_scene::open(&path, |_| bench.job.check())?;
    scene.set_home(path.parent());
    let upstream = call.upstream();
    let time = upstream.within.time;
    let mut links = upstream.within.links.to_vec();
    links.push(call.word("path").into());
    let within = inside(&scene, time, &links);
    let mut stand = places(&scene, time);
    let mut all = vec![];
    for (id, object) in shown(&scene, time) {
        let (Some(place), Some(node)) = (stand.world(id), object.node()) else {
            continue;
        };
        // a scale of zero: nothing to see
        if place.back().is_some() {
            all.push(Stands {
                id: id.clone(),
                label: object.label().unwrap_or(id).clone(),
                place,
                node: node.clone(),
            });
        }
    }
    drop(stand);
    let (engine, job, cells) = (upstream.engine.clone(), bench.clone(), call.number("resolution"));
    // what is the same is worked out once, however many objects show it
    let mut plan = Plan::new(engine.codes(), within.clone());
    let mut known: HashMap<Key, usize> = HashMap::new();
    let mut specs = vec![];
    let mut of = |node: &Name| {
        let spec = plan.spec(node);
        *known.entry(spec.key).or_insert_with(|| {
            specs.push(spec);
            specs.len() - 1
        })
    };
    let whose: Vec<usize> = all.iter().map(|stands| of(&stands.node)).collect();
    let mut labels = vec![Name::from(""); specs.len()];
    all.iter()
        .zip(&whose)
        .for_each(|(stands, i)| labels[*i] = stands.label.clone());
    let whose_is = labels.clone();
    let made = bench.job.share(specs.len(), move |i| {
        let how = How {
            cells,
            sharp: true,
            quads: false,
            bounds: None,
        };
        let mut without = None;
        let made = came(&engine, &job, &specs[i], &mut HashMap::new()).and_then(|came| {
            without = came.without.first().cloned();
            let is_shown = |data: &&Data| matches!(data, Data::Geometry(_) | Data::Field(_));
            match came.iter().find(is_shown) {
                Some(Data::Geometry(geometry)) => Ok(Some(geometry.clone())),
                Some(Data::Field(shape)) => Ok(Some(Arc::new(mesh(&job, shape, how)?))),
                _ => Ok(None),
            }
        });
        let made = match made {
            Err(e) if matches!(Broke::of(&e), Broke::Here(_)) => {
                job.job.check()?;
                Ok(Some(Arc::new(lost(&job, &whose_is[i])?)))
            }
            made => made,
        };
        Ok((made?, without))
    })?;
    let missing = made
        .iter()
        .zip(&labels)
        .filter_map(|((_, left), label)| Some((left.as_ref()?, label)));
    let missing = missing.map(|(left, label)| format!("{label} in it lacks {}: {}", left.title, left.why));
    if let Some(why) = missing.reduce(|all, one| format!("{all}. {one}")) {
        upstream.lacks(&[Left {
            node: upstream.node.clone(),
            title: upstream.scene().title(upstream.node).into(),
            why: Wrong::Failed(why.into()),
            again: made
                .iter()
                .any(|(_, left)| left.as_ref().is_some_and(|left| left.again)),
        }]);
    }
    let (mut things, mut which, mut turns, mut place) = (vec![], vec![], Vec::<Turn>::new(), vec![]);
    let (mut ids, mut names) = (vec![], vec![]);
    let mut places = HashMap::new();
    for (stands, from) in all.iter().zip(whose) {
        let Some(thing) = &made[from].0 else { continue };
        which.push(*places.entry(from).or_insert_with(|| {
            things.push(thing.clone());
            things.len() as i64 - 1
        }));
        turns.push(stands.place.turn);
        place.extend(stands.place.at.map(|x| x as f32));
        ids.push(id_of(&stands.id));
        names.push(Arc::<str>::from(&*stands.label));
    }
    let cuts = Cuts::even(which.len() as u64);
    let mut points = Geometry::points(Column::from_vec(bench, &cuts, 3, place)?, cuts.clone());
    points.points.ids = Ids::Kept(Column::from_vec(bench, &cuts, 1, ids)?);
    let names = Column::texts(bench, &cuts, move |rows| {
        Ok(names[rows.start as usize..rows.end as usize].to_vec())
    })?;
    points.points.set("name", names);
    Ok(vec![points.standing_for(bench, things, which, &turns)?.into()])
}

/// The number that the copy of an object goes by, always the same one.
fn id_of(object: &str) -> i64 {
    let sum = Sum::of(object.as_bytes()).0;
    i64::from_le_bytes(sum[..8].try_into().expect("eight bytes")) & i64::MAX
}

#[cfg(all(test, target_os = "linux"))] // here such a path leads to an own folder, so it would be found
mod tests {
    use super::*;

    #[test]
    fn a_server_is_not_asked_before_the_person_says_so() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let there = format!("/{}", file.path().display());
        assert!(seen(file.path()).is_some() && seen(Path::new(&there)).is_none());
        outside::trust(&there);
        assert!(seen(Path::new(&there)).is_some());
    }
}

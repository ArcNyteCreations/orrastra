// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Instant;

use anyhow::{Result, ensure};
use orrastra_color::Colors;
use orrastra_field::{Gauge, Shape};
use orrastra_geometry::{Bench, CELLS, Dots, Geometry, LightPicture, Picture};
use orrastra_gpu::Card;
use orrastra_levels::{Levels, MeshKind};
use orrastra_nodes::fog::{fog_of, fogs};
use orrastra_nodes::light::front::{InFront, has_pictures};
use orrastra_nodes::light::{Light, Shines, light_of, lights};
use orrastra_nodes::sky::{Sky, skies, sky_of};
use orrastra_nodes::smoke::{smoke_of, smokes};
use orrastra_nodes::{Data, Results, Time, Want};
use orrastra_render::{
    Crowd, CrowdPlaced, Doors, Fog, Form, Front, Kind, Lamp, LampKind, Large, Object, Point, Projection, Quality, Rows,
    Slide, Smoke, Strands, Subject, Thing, View,
};
use orrastra_scene::{Matrix, Name, STILL, Scene, across, dot, unit};

use crate::coats::Coats;
use crate::columns::{self, Known};
use crate::deep::Deep;
use crate::laid::{Laid, NotLaid, is_too_much};
use crate::materials::{Asks, Materials};
use crate::meet::copy_place;
use crate::moved::shapes::Became;
use crate::moved::{self, Moved};
use crate::parts::{self, Bodies, MM, Parts, Source};
use crate::surfaces::Surfaces;
use crate::viewer::Eye;

/// What the engine needs to draw a view.
#[derive(Clone)]
pub struct Rendering {
    /// The same one as before means that nothing in it changed.
    pub subject: Arc<Subject>,
    /// What the subject was made of.
    pub parts: Parts,
    /// It follows light, and that is shown so. None for a plain view.
    pub colors: Option<Arc<Colors>>,
    /// Then the grain is taken out while it moves.
    pub denoise: bool,
    /// Paint is on something, or about to be: the engine gets ready for that.
    pub paints: bool,
    /// How that light is softened; its number of samples counts for nothing here.
    pub quality: Quality,
    /// Where whoever draws it says how long it lags behind.
    pub lag: Arc<Lag>,
}

/// How long a picture that follows light has been on its way. The window says so to the person.
#[derive(Debug, Default)]
pub struct Lag(Mutex<Option<Late>>);

/// A picture that is not there yet.
#[derive(Clone, Copy, Debug)]
pub struct Late {
    pub since: Instant,
    /// How many programs the card's driver makes for it first, and how many of them it has made.
    pub programs: Option<[u32; 2]>,
    /// What [`Card::programs`] said when it began.
    had: Option<u32>,
}

impl Lag {
    /// It is not there. `card`: what it is drawn with, once there is something to draw.
    pub fn waits(&self, card: Option<&Card>) {
        let mut late = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let late = late.get_or_insert_with(|| Late {
            since: Instant::now(),
            programs: None,
            had: None,
        });
        if let Some([made, begun]) = card.map(Card::programs) {
            let had = *late.had.get_or_insert(made);
            late.programs = (made < begun).then(|| [made - had, begun - had]);
        }
    }

    /// A new one came.
    pub fn came(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub fn now(&self) -> Option<Late> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Eye {
    /// The same for the engine.
    pub fn view(&self) -> View {
        let mut view = View::plain(self.at, self.axes, self.half);
        if self.flat {
            view.kind = Projection::Flat {
                half: self.half,
                before: self.before,
            };
            view.clip[0] = -self.before; // what is behind the eye is seen too
        }
        view
    }
}

/// What the engine gets for each view, made for the last [`Parts`]. What stays the same from one to the next is the same for the engine.
#[derive(Clone, Default)]
pub struct Subjects {
    all: Vec<(Left, Arc<Subject>)>,
    geometries: Geometries,
    coats: Coats,
    /// What of the materials can't be drawn as it says, and why.
    pub wrong: Vec<String>,
    /// One for all that come from each other.
    pub by_rays: Arc<ByRays>,
}

/// What whoever draws plain views and whoever works out [`Parts`] tell each other.
#[derive(Default)]
pub struct ByRays {
    /// The engine failed at one, and [`Viewer`](crate::Viewer) draws instead.
    pub refused: AtomicBool,
    /// The engine has shown a picture, and so many windows still wait for their first. Until then `Viewer` draws those.
    pub shown: AtomicBool,
    pub waiting: AtomicUsize,
}

impl ByRays {
    /// Whether the engine draws all there is, so that nothing needs a mesh that it has steps for.
    pub fn is_all(&self) -> bool {
        self.shown.load(Ordering::Relaxed)
            && self.waiting.load(Ordering::Relaxed) == 0
            && !self.refused.load(Ordering::Relaxed)
    }
}

/// What a view leaves out, and what it tells of surfaces.
pub type Left = (Arc<HashSet<Name>>, Tells);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tells {
    /// Only the shapes.
    Plain,
    /// Their materials, in the light.
    Lit,
    /// One of [`orrastra_nodes::CHANNELS`] alone, without light.
    Channel(usize),
    /// What a node of a mask lets through, without light. What doesn't wear it is black.
    Mask(Name),
}

impl Subjects {
    /// Those for views that leave these out. There is none for a plain view of a scene that is too large, or whose
    /// smooth surfaces have no tiles yet ([`Surfaces::with_tiles`]). For jobs only, see
    /// [`Parts::subject`].
    pub fn next(
        &self,
        parts: &Parts,
        scene: &Scene,
        results: &Results,
        views: &[Left],
        surfaces: &Surfaces,
        bench: &Bench,
    ) -> Result<Subjects> {
        let laid = &surfaces.laid;
        let (mut geometries, mut coats) = (Geometries::default(), Coats::default());
        let (mut all, mut wrong): (Vec<(Left, Arc<Subject>)>, Vec<String>) = (vec![], vec![]);
        for (hidden, tells) in views {
            let plain = *tells == Tells::Plain;
            if plain && parts.is_for_viewer(hidden) {
                continue;
            }
            let before = plain.then(|| (geometries.clone(), coats.clone()));
            let gathered = Gathered {
                room: Some(if plain {
                    [THINGS, PLAIN_CORNERS]
                } else {
                    [THINGS, CORNERS]
                }),
                laid: plain.then(|| laid.clone()),
                old: self.geometries.clone(),
                geometries: std::mem::take(&mut geometries),
                ..Default::default()
            };
            let materials = Materials::new(
                (!plain).then_some(results),
                std::mem::take(&mut coats),
                &self.coats,
                tells,
            );
            let (subject, used);
            (subject, used, geometries) = match (parts.gathered(scene, materials, hidden, gathered, bench), before) {
                (Err(e), Some(before)) if e.is::<TooLarge>() || e.is::<NotLaid>() => {
                    (geometries, coats) = before; // what the others are made of stays known
                    continue;
                }
                (gathered, _) => gathered?,
            };
            let why = used.wrong;
            coats = used.coats;
            wrong.extend(why.into_iter().filter(|w| !wrong.contains(w)).collect::<Vec<_>>());
            let all_known = all.iter().chain(&self.all);
            let known = if !plain {
                all_known.map(|(_, s)| s).find(|s| s.same(&subject, true))
            } else {
                // its own first: one that follows light is another for each step of a light that is dragged
                let own = self.all.iter().filter(|((_, tells), _)| *tells == Tells::Plain);
                own.chain(all_known).map(|(_, s)| s).find(|s| s.same(&subject, false))
            };
            let subject = known.cloned().unwrap_or_else(|| Arc::new(subject));
            all.push(((hidden.clone(), tells.clone()), subject));
        }
        coats.remember(&self.coats);
        Ok(Subjects {
            all,
            geometries,
            coats,
            wrong,
            by_rays: self.by_rays.clone(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// The one for a view that leaves these out.
    pub fn get(&self, (hidden, tells): &Left) -> Option<&Arc<Subject>> {
        let one = self.all.iter().find(|((h, l), _)| Arc::ptr_eq(h, hidden) && l == tells);
        one.map(|(_, subject)| subject)
    }
}

impl Parts {
    /// All that is drawn of a scene, as the engine knows it, with its lights, each
    /// made of what `scene` says. A thing's id is its place in [`Parts::all`], the same for all copies in it. Geometry comes as it is, without its plainer patches, and so does the
    /// mesh of a shape that the engine has no steps for. It may be read from the disk: for jobs only.
    ///
    /// `results` has what [`Parts::looks`] wants. What of the materials can't be drawn as it says comes beside it, in words.
    /// With `only`, the others are left out.
    pub fn subject(
        &self,
        scene: &Scene,
        results: &Results,
        only: Option<&HashSet<Name>>,
        bench: &Bench,
    ) -> Result<(Subject, Vec<String>)> {
        let old = Coats::default();
        let others = self.all.iter().map(|part| &part.object);
        let others = others.filter(|id| only.is_some_and(|only| !only.contains(*id)));
        let hidden: HashSet<Name> = others.cloned().collect();
        let materials = Materials::new(Some(results), Coats::default(), &old, &Tells::Lit);
        let (subject, used, _) = self.gathered(scene, materials, &hidden, Gathered::default(), bench)?;
        Ok((subject, used.wrong.into_iter().collect()))
    }

    /// The same for one plain view of it all, by someone who can wait: what smooth surfaces need is made here. For jobs only.
    pub fn plain_subject(&self, scene: &Scene, bench: &Bench) -> Result<Subject> {
        let mut surfaces = Surfaces::default();
        while surfaces.lacks_tiles(self) {
            surfaces = surfaces.with_tiles(self, bench)?;
        }
        let all = Gathered {
            room: Some([THINGS, PLAIN_CORNERS]),
            laid: Some(surfaces.laid.clone()),
            ..Gathered::default()
        };
        let old = Coats::default();
        let materials = Materials::new(None, Coats::default(), &old, &Tells::Plain);
        Ok(self.gathered(scene, materials, &HashSet::new(), all, bench)?.0)
    }

    fn gathered<'a>(
        &self,
        scene: &Scene,
        mut materials: Materials<'a>,
        hidden: &HashSet<Name>,
        mut all: Gathered,
        bench: &Bench,
    ) -> Result<(Subject, Materials<'a>, Geometries)> {
        let mut objects = vec![];
        for (id, part) in self.all.iter().enumerate() {
            if hidden.contains(&part.object) {
                objects.push(Object::default()); // the others keep their numbers
                continue;
            }
            let object = scene.objects().get(&part.object).map(|o| &**o);
            materials.wears(object, &part.shape.from, bench)?;
            let id = id as u32;
            let boxes = part.shape.bodies.iter().map(|b| b.bounds);
            let around = boxes.reduce(|[a, b], [c, d]| {
                [
                    std::array::from_fn(|k| a[k].min(c[k])),
                    std::array::from_fn(|k| b[k].max(d[k])),
                ]
            });
            let [low, high] = around.unwrap_or_default().map(|p| p.map(|x| x as f32));
            objects.push(Object {
                place: standing(&part.place),
                low,
                high,
                random: chance(&part.object),
                throws: object.is_some_and(|object| object.is("caustics")),
                ..Object::default()
            });
            let own = part.shape.drawn();
            let drawn = objects[id as usize];
            let moved = match &part.shape.from {
                Source::Shape(shape) => {
                    let mut of = MadeOf {
                        materials: &mut materials,
                        scene,
                        object,
                        said: None,
                        drawn,
                    };
                    match all.moved_shape(shape, own, &mut of, bench)? {
                        None => all.laid_shape(shape, &own.too_much, bench)?,
                        moved => moved,
                    }
                }
                Source::Geometry(_) => None,
            };
            let recipes = moved.as_deref().unwrap_or(&own.recipes);
            let first = match &moved {
                Some(recipes) => recipes.iter().map(|(form, _)| all.form(form)).collect(),
                None => {
                    let first = all.recipes(&part.shape, recipes);
                    (first..).take(recipes.len()).collect::<Vec<_>>()
                }
            };
            for (form, (what, places)) in first.into_iter().zip(recipes) {
                let Kind::Recipe(written) = &what.kind else { continue };
                let said = written.made_of.as_deref();
                let is_smooth = moved.is_some() && materials.moves(scene, object, said).is_some();
                let material = materials.with(scene, object, said, &[], is_smooth);
                all.takes(0, places.len() as u64)?;
                if all.is_crowd(places.len() as u64) {
                    let crowd = all.crowd_of_one(what, places);
                    all.crowds.push(CrowdPlaced {
                        crowd,
                        place: rows(&part.place, &SAME),
                        materials: vec![material],
                        id,
                        object: id,
                    });
                    continue;
                }
                all.things.extend(places.iter().map(|own| Thing {
                    form,
                    place: rows(&part.place, own),
                    material,
                    id,
                    object: id,
                }));
            }
            let Source::Geometry(geometry) = &part.shape.from else {
                continue;
            };
            for placed in &part.shape.bodies {
                let parts::Look::Levels(levels, inner) = &placed.look else {
                    continue;
                };
                let place = inner.as_ref().map_or(part.place, |inner| part.place.of(inner));
                let mut of = MadeOf {
                    materials: &mut materials,
                    scene,
                    object,
                    said: placed.made_of.as_deref(),
                    drawn,
                };
                all.geometry(levels, Some(geometry), &place, id, &mut of, bench)?;
            }
        }
        let mut subject = Subject {
            forms: all.forms,
            things: all.things,
            crowds: all.crowds,
            larges: all.larges,
            objects,
            materials: std::mem::take(&mut materials.all),
            strands: match scene.render_setting("curve_shape").text() {
                Some("ribbons") => Strands::Ribbons,
                Some("thick_linear") => Strands::Straight,
                _ => Strands::Round,
            },
            ..Subject::default()
        };
        self.lamps(scene, hidden, &mut materials, &mut subject);
        self.skies(scene, hidden, &mut materials, &mut subject);
        self.smokes(scene, hidden, &mut materials, &mut subject);
        Ok((subject, materials, all.geometries))
    }

    /// The number of an object among all, and where it stands.
    pub(crate) fn placed(&self, object: &Name) -> Option<(u32, Rows)> {
        let id = *self.places.get(object)?;
        Some((id, standing(&self.all[id as usize].place)))
    }

    /// Whether a plain view is better left to `Viewer`: shapes with bevels are seen, with no sculpt over them, which take the engine seven times as
    /// long, and it has them all by their recipes. Where it has only a mesh of one, such as a block with a tilted top, that is too rough for a small bevel.
    fn is_for_viewer(&self, hidden: &HashSet<Name>) -> bool {
        let has = |(form, _): &(Arc<Form>, _)| matches!(&form.kind, Kind::Recipe(written) if written.is_slow());
        let seen = self.all.iter().filter(|part| !hidden.contains(&part.object));
        let mut beveled = seen
            .filter(|part| part.shape.drawn().recipes.iter().any(has))
            .peekable();
        beveled.peek().is_some() && beveled.all(|part| !part.shape.is_meshed())
    }

    /// The lights of a scene, and for one that has none and no sky the sun that everything stands in. Having one that is hidden is having
    /// one: whoever hides a light wants it dark.
    fn lamps(&self, scene: &Scene, hidden: &HashSet<Name>, materials: &mut Materials, to: &mut Subject) {
        for empty in self.empties.iter().filter(|e| !hidden.contains(&e.object)) {
            let Some(light) = &empty.light else { continue };
            let in_front = match in_front(scene, &empty.object, materials) {
                Ok(in_front) => in_front,
                // it shines as it is, and that is told
                Err(why) => {
                    let object = scene.objects().get(&empty.object);
                    let name = object.and_then(|o| o.label()).map_or("A light", |name| name);
                    let said = format!("{name} shines without its pattern and its IES file for now: {why}");
                    materials.wrong.insert(said);
                    InFront::default()
                }
            };
            let lamp = lamp(light, &in_front, &empty.frame, &mut to.light_pictures);
            to.lamps.push(lamp);
        }
        if !to.lamps.is_empty() || lights(scene).chain(skies(scene)).next().is_some() {
            return;
        }
        let kind = LampKind::Sun {
            to: [0.4, -0.3, 0.85],
            wide: 3.0,
        };
        to.lamps.push(Lamp::new([2.2; 3], kind));
    }

    /// What comes from endlessly far away. A scene that has no sky has an even gray one. In a plain view nothing of it is seen.
    fn skies(&self, scene: &Scene, hidden: &HashSet<Name>, materials: &mut Materials, to: &mut Subject) {
        const EVEN: [f32; 3] = [0.25; 3];
        if skies(scene).next().is_none() {
            to.sky = EVEN;
            return;
        }
        for empty in self.empties.iter().filter(|e| !hidden.contains(&e.object)) {
            let object = scene.objects().get(&empty.object);
            let Some(node) = object.and_then(|object| sky_of(scene, object)) else {
                continue;
            };
            if scene.nodes().get(node).is_some_and(|node| node.muted()) {
                continue;
            }
            match materials.given(node, "sky") {
                Ok(Some(Data::Sky(sky))) => shines(&sky, &empty.frame, to),
                // gray stands for it, and is told
                Err(why) => {
                    to.sky = EVEN;
                    let name = object.and_then(|o| o.label()).map_or("The sky", |name| name);
                    materials.wrong.insert(format!("{name} is gray for now: {why}"));
                }
                _ => to.sky = EVEN,
            }
        }
    }

    fn smokes(&self, scene: &Scene, hidden: &HashSet<Name>, materials: &mut Materials, to: &mut Subject) {
        for empty in self.empties.iter().filter(|e| !hidden.contains(&e.object)) {
            let object = scene.objects().get(&empty.object);
            let node = object.and_then(|object| {
                let smoke = smoke_of(scene, object).map(|node| (node, "smoke"));
                smoke.or_else(|| Some((fog_of(scene, object)?, "fog")))
            });
            let Some((node, out)) = node else {
                continue;
            };
            if scene.nodes().get(node).is_some_and(|node| node.muted()) {
                continue;
            }
            match materials.given(node, out) {
                Ok(Some(Data::Smoke(smoke))) => to.smokes.push(Smoke {
                    place: of_cells(&empty.frame, smoke.bricks.bricks()),
                    bricks: smoke.bricks.clone(),
                    thick: smoke.density as f32,
                    color: smoke.color.map(|x| x as f32),
                    leans: smoke.anisotropy as f32,
                    bright: smoke.bright as f32,
                }),
                Ok(Some(Data::Fog(fog))) => to.fogs.push(Fog {
                    thick: fog.density as f32,
                    color: fog.color.map(|x| x as f32),
                    leans: fog.anisotropy as f32,
                    level: empty.frame.at[2],
                    fades: fog.height,
                }),
                Err(why) => {
                    let name = object.and_then(|o| o.label()).map_or("Smoke", |name| name);
                    materials.wrong.insert(format!("{name} is left out for now: {why}"));
                }
                _ => {}
            }
        }
    }

    /// What has to be worked out to know how the materials look, beside [`Parts::all_wanted`]. Only the picture engine asks for it.
    pub fn looks(&self, scene: &Scene, time: Time) -> Vec<Want> {
        let used = crate::parts::seen(scene, time, self.renders).map(|(_, object)| scene.material_of(object));
        let mut used: HashMap<_, _> = used.collect(); // each once, of a thousand objects
        // what faces say they are made of is known once they are worked out, so all that the nodes name come along
        let named = scene.materials_in_nodes();
        used.extend(
            named
                .iter()
                .filter_map(|id| Some((Some(scene.materials().full(id)?.0), &**scene.materials().get(id)?))),
        );
        let skies = skies(scene).filter_map(|id| sky_of(scene, scene.objects().get(id)?));
        let smokes = smokes(scene).filter_map(|id| smoke_of(scene, scene.objects().get(id)?));
        let fogs = fogs(scene).filter_map(|id| fog_of(scene, scene.objects().get(id)?));
        let on_top = used.values().flat_map(|m| m.layers_of());
        let on_top: Vec<_> = on_top
            .filter_map(|id| Some((Some(scene.materials().full(id)?.0), &**scene.materials().get(id)?)))
            .collect();
        used.extend(on_top);
        let feeds = used.values().flat_map(|m| m.feeds()).map(|(_, node, _)| node);
        let paint = crate::parts::seen(scene, time, self.renders).filter_map(|(_, object)| object.paint());
        let outputs = scene.output_shaders().map(|node| &**node);
        let lights = lights(scene).filter_map(|id| light_of(scene, scene.objects().get(id)?));
        let lights = lights.filter(|id| scene.nodes().get(id).is_some_and(|node| has_pictures(scene, node)));
        let nodes = feeds.chain(outputs);
        let nodes = nodes.chain(paint.chain(skies).chain(smokes).chain(fogs).chain(lights).map(|p| &**p));
        let nodes = nodes.filter_map(|node| Some(scene.nodes().full(node)?.0));
        let nodes: BTreeSet<&Name> = nodes.collect();
        let want = |node: &Name| Want {
            node: node.clone(),
            facts: false,
        };
        nodes.into_iter().map(want).collect()
    }
}

/// From the cells of smoke, counted from its first corner, to the world. Its frame goes from -1 to 1.
fn of_cells(frame: &Matrix, bricks: [usize; 3]) -> Rows {
    std::array::from_fn(|r| {
        let row = frame.turn[r];
        let [x, y, z] = std::array::from_fn(|k| row[k] * 2.0 / (bricks[k] * CELLS) as f64);
        [x, y, z, frame.at[r] - row.iter().sum::<f64>()]
    })
}

/// Adds a sky to what gives light, as its object turns it.
fn shines(sky: &Sky, frame: &Matrix, to: &mut Subject) {
    let axis = |i: usize| unit(frame.turn.map(|row| row[i]));
    // only turned, however its object is sized
    let z = axis(2).unwrap_or(STILL[2]);
    let level = |v: [f64; 3]| {
        let off = dot(v, z);
        unit(std::array::from_fn(|k| v[k] - z[k] * off))
    };
    let x = axis(0).and_then(level).or_else(|| STILL.into_iter().find_map(level));
    let x = x.unwrap_or(STILL[0]);
    let y = across(z, x);
    let out = |own: [f64; 3]| std::array::from_fn(|k| x[k] * own[0] + y[k] * own[1] + z[k] * own[2]);
    let single = |light: [f64; 3]| light.map(|x| x as f32);
    let is_whole = sky.seen && sky.shares == [1.0; 3] && sky.background.is_none();
    if sky.picture.is_none() && is_whole {
        let light = single(sky.light);
        (0..3).for_each(|k| to.sky[k] += light[k]);
        return;
    }
    let mut add = |light, picture: &Option<Arc<LightPicture>>, turn: f64, seen, shares| {
        let (sin, cos) = turn.to_radians().sin_cos();
        let axes = [out([cos, sin, 0.0]), out([-sin, cos, 0.0]), out([0.0, 0.0, 1.0])];
        let picture = numbered(picture.as_ref().unwrap_or(&EVEN_LIGHT), &mut to.light_pictures);
        to.lamps.push(Lamp {
            seen,
            shares,
            ..Lamp::new(single(light), LampKind::Sky { picture, axes })
        });
    };
    let itself = sky.seen && sky.background.is_none();
    add(sky.light, &sky.picture, sky.turn, itself, sky.shares);
    if let Some(behind) = sky.background.as_ref().filter(|_| sky.seen) {
        add(behind.light, &behind.picture, behind.turn, true, [0.0; 3]);
    }
    to.lamps.extend(sky.sun.map(|sun| Lamp {
        seen: itself,
        shares: sky.shares,
        ..Lamp::new(
            single(sun.light),
            LampKind::Sun {
                to: out(sun.to),
                wide: sun.angle,
            },
        )
    }));
}

/// The same light from everywhere, for a sky of one color of which not all is seen.
static EVEN_LIGHT: LazyLock<Arc<LightPicture>> = LazyLock::new(|| {
    Arc::new(LightPicture::new(
        &Picture::new(1, Dots::Reals(vec![[1.0; 4]])),
        false,
        1.0,
    ))
});

/// What nodes say of the pictures in front of a light.
pub(crate) fn in_front(scene: &Scene, object: &Name, materials: &Materials) -> Result<InFront, String> {
    let node = scene.objects().get(object).and_then(|object| light_of(scene, object));
    let is = |node: &&Name| scene.nodes().get(node).is_some_and(|node| has_pictures(scene, node));
    match node
        .filter(is)
        .map_or(Ok(None), |node| materials.given(node, "light"))?
    {
        Some(Data::Light(light)) => Ok(light.1),
        _ => Ok(InFront::default()),
    }
}

/// The place of a picture among those of a subject.
fn numbered(picture: &Arc<LightPicture>, all: &mut Vec<Arc<LightPicture>>) -> u32 {
    let known = all.iter().position(|p| Arc::ptr_eq(p, picture));
    let number = known.unwrap_or(all.len());
    if known.is_none() {
        all.push(picture.clone());
    }
    number as u32
}

/// A light as the engine has it, from where it stands with axes of length 1.
///
/// `pictures`: of its subject, and gets those that are in front of it.
pub(crate) fn lamp(light: &Light, in_front: &InFront, frame: &Matrix, pictures: &mut Vec<Arc<LightPicture>>) -> Lamp {
    let light = light.with(in_front.profile.as_ref());
    let axis = |i: usize| frame.turn.map(|row| row[i]);
    let (at, back, watts) = (frame.at, axis(2), light.watts());
    let slide = light.slide().zip(in_front.slide.as_ref()).map(|(slide, picture)| {
        let (size, middle) = slide.lies();
        Slide {
            picture: numbered(picture, pictures),
            before: slide.before,
            focus: slide.focus,
            size,
            middle,
            turn: slide.turn,
            strength: slide.strength,
            repeats: slide.repeats,
            inverted: slide.inverted,
        }
    });
    let front = Front {
        at,
        axes: [axis(0), axis(1), back],
        slide,
        profile: in_front.profile.as_ref().map(|p| numbered(&p.picture, pictures)),
        doors: light.doors.map(|d| Doors {
            long: d.long,
            open: d.open,
        }),
    };
    let is_covered = front.slide.is_some() || front.profile.is_some() || front.doors.is_some();
    Lamp {
        light: std::array::from_fn(|k| (light.color[k] * light.gel[k] * watts) as f32),
        kind: match light.shape {
            Shines::Sun { angle } => LampKind::Sun { to: back, wide: angle },
            Shines::Point { radius } => LampKind::Point { at, radius },
            Shines::Spot { radius, angle, blend } => LampKind::Spot {
                at,
                radius,
                way: back.map(|x| -x),
                wide: angle,
                blend,
            },
            Shines::Area { size, round, spread } => LampKind::Area {
                at,
                axes: [axis(0), axis(1)],
                size,
                round,
                spread,
            },
        },
        shadow: light.shadow,
        seen: light.seen,
        throws: light.caustics,
        shares: light.shares,
        front: is_covered.then_some(front),
    }
}

/// What the engine draws of a shape.
pub(crate) struct Drawn {
    /// None where something is too much.
    recipes: Recipes,
    /// What in it has more steps than a card gets through. It is drawn from tiles.
    too_much: Vec<Arc<Shape>>,
}

impl Subjects {
    /// Whether the engine draws each of the plain views that leave these out.
    pub fn has_all(&self, views: &[Arc<HashSet<Name>>]) -> bool {
        views
            .iter()
            .all(|hidden| self.get(&(hidden.clone(), Tells::Plain)).is_some())
    }
}

impl Drawn {
    /// A shape without any mesh. None when the engine has no steps for a part of it.
    pub(crate) fn by_steps(gauge: &Gauge) -> Option<Drawn> {
        let (recipes, is_all) = Form::all_in(gauge);
        let too_much = vec![];
        is_all.then_some(Drawn { recipes, too_much })
    }
}

impl Bodies {
    fn drawn(&self) -> &Drawn {
        self.drawn.get_or_init(|| {
            let surfaces = self.bodies.iter().filter_map(|placed| placed.surface());
            let too_much = surfaces.filter(|surface| is_too_much(&surface.gauge));
            let too_much: Vec<_> = too_much.map(|surface| surface.shape.clone()).collect();
            let recipes = match &self.from {
                Source::Shape(shape) if too_much.is_empty() => Form::all_of(shape),
                _ => vec![],
            };
            Drawn { recipes, too_much }
        })
    }
}

/// From the millimeters of a form to meters.
const METERS: Rows = [
    [1.0 / MM, 0.0, 0.0, 0.0],
    [0.0, 1.0 / MM, 0.0, 0.0],
    [0.0, 0.0, 1.0 / MM, 0.0],
];

/// Each form is there once, however often it is seen.
#[derive(Default)]
struct Gathered {
    /// For a view that doesn't follow light: smooth surfaces are as near as their tiles.
    laid: Option<Arc<Laid>>,
    forms: Vec<Arc<Form>>,
    things: Vec<Thing>,
    crowds: Vec<CrowdPlaced>,
    larges: Vec<Large>,
    recipes: HashMap<*const Bodies, u32>,
    /// Where in `forms` those of geometries are.
    known: HashMap<*const Form, u32>,
    geometries: Geometries,
    /// Of the subject before.
    old: Geometries,
    /// How many more things and corners it takes. None: any number.
    room: Option<[u64; 2]>,
}

/// Forms of a shape, each with where it stands in the shape's space.
pub(crate) type Recipes = Vec<(Arc<Form>, Vec<Rows>)>;

/// A shape, held so that no other can lie there, and what is drawn of it with its tiles. None: it needs none.
type LaidShape = (Arc<Shape>, Option<Arc<Recipes>>);

/// A shape, and what it is once moved. Else it stays as it was, and whether that is because it is too thin.
type MovedShape = (Arc<Shape>, Result<Arc<Recipes>, bool>);

type Held = (Arc<Levels>, Option<Arc<Geometry>>, Arc<Drawable>);
/// What faces say they are made of, each once.
type Said = Arc<[Arc<str>]>;

/// What was made of geometries, by where they lie: they are held so that no other can lie there.
#[derive(Clone, Default)]
struct Geometries {
    /// By the levels, the geometry if it is asked itself, and what its faces say with the columns that are read.
    all: HashMap<(usize, usize, Vec<columns::Of>), Held>,
    /// What the faces of a geometry say they are made of.
    said: HashMap<usize, (Arc<Geometry>, Said)>,
    /// How materials move faces.
    moved: Vec<Known>,
    /// Shapes that were moved: by where the shape lies, and how each of its parts moves.
    shapes: HashMap<(usize, Vec<Option<Known>>), MovedShape>,
    /// Shapes with tiles, by where the shape lies, and whether the view doesn't follow light. None: it needs none.
    laid: HashMap<(usize, bool), LaidShape>,
    /// By where what is in them lies.
    crowds: HashMap<Vec<usize>, (Inside, Arc<Crowd>)>,
    /// Those that the engine gets as levels of detail, by the levels.
    larges: HashMap<usize, (Arc<Levels>, Arc<Deep>)>,
}

/// What a crowd was made of.
#[derive(Clone)]
enum Inside {
    Form { _held: Arc<Form> },
    Geometry { _held: Vec<Arc<Drawable>> },
}

/// What a geometry is made of: its object's material, if that names one, or else what its faces say.
struct MadeOf<'a, 'b> {
    materials: &'a mut Materials<'b>,
    scene: &'a Scene,
    object: Option<&'a orrastra_scene::Object>,
    /// What the shape says of all of it.
    said: Option<&'a str>,
    /// The same object for the engine.
    drawn: Object,
}

/// What a geometry is for the engine.
struct Drawable {
    /// Its own triangles, lines and dots, each with the number of what it is made of in the key.
    forms: Vec<(usize, Arc<Form>)>,
    /// Its copies: of which of its things, and where that stands in it.
    copies: Vec<(usize, Matrix)>,
    /// How many copies there are of each of its things. Counted once: a drag beside them asks for each picture.
    used: BTreeMap<usize, u64>,
}

/// A geometry or a thing in one, however often it stands there.
struct Nest {
    drawable: Arc<Drawable>,
    /// Where its forms stand in it.
    middle: Matrix,
    /// What each of its forms is made of.
    materials: Vec<u32>,
    /// Its things, each by its place in the list of all. None: there is nothing to see of it.
    things: Vec<Option<usize>>,
    /// How many things for the engine are in it, its copies included.
    many: u64,
}

/// The nests of a geometry: what is in one comes before it, and the geometry itself last.
#[derive(Default)]
struct Nests {
    all: Vec<Nest>,
    /// By the levels, and the geometry if there is one.
    known: HashMap<(usize, usize), Option<usize>>,
}

impl Nests {
    /// Every form in this one: the nest it is in, its number there, and where that stands.
    fn each(&self, nest: usize, place: &Matrix, with: &mut dyn FnMut(usize, usize, &Matrix)) {
        // of one that is flat there is nothing to see, as in the view
        if place.back().is_none() {
            return;
        }
        let Nest { drawable, things, .. } = &self.all[nest];
        let own = place.of(&self.all[nest].middle);
        (0..drawable.forms.len()).for_each(|form| with(nest, form, &own));
        for (thing, at) in &drawable.copies {
            if let Some(thing) = things[*thing] {
                self.each(thing, &place.of(at), with);
            }
        }
    }
}

/// From this many things on, copies that stay as they are to each other are a [`Crowd`] in a plain view. Each costs every ray a look, so there
/// are not many, and small ones are not worth it.
const CROWD: u64 = 1 << 12;
const CROWDS: usize = 32;

const SAME: Rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// So many things and corners of triangles a view gives the engine at most, some 3 GB. There they are as fine as they come, and all at once;
/// what is far away can only be plainer once the engine picks levels of detail (piece 10).
const THINGS: u64 = 4 << 20;
const CORNERS: u64 = 64 << 20;
/// The same of corners for a plain view. A geometry with more than `LARGE`, or with so many things, comes as levels of detail, and so do all
/// for which no room is left. Each costs every ray a look: with more than `LARGES` the old `Viewer` draws the view.
const PLAIN_CORNERS: u64 = 1 << 22;
const LARGE: u64 = 1 << 18;
const LARGE_THINGS: u64 = 1 << 19;
const LARGES: usize = 1 << 9;

/// There is no room for all of a scene.
#[derive(Debug)]
struct TooLarge;

impl std::error::Error for TooLarge {}

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("This scene is too large to draw like this. Hide a part of it, or go on in Solid")
    }
}

impl Gathered {
    /// Takes so many out of what there is room for.
    fn takes(&mut self, what: usize, many: u64) -> Result<()> {
        let Some(room) = &mut self.room else { return Ok(()) };
        room[what] = room[what].checked_sub(many).ok_or(TooLarge)?;
        Ok(())
    }

    fn form(&mut self, form: &Arc<Form>) -> u32 {
        *self.known.entry(Arc::as_ptr(form)).or_insert_with(|| {
            self.forms.push(form.clone());
            self.forms.len() as u32 - 1
        })
    }

    /// The number of the first of a shape's recipes. Objects of the same shape share them.
    fn recipes(&mut self, shape: &Arc<Bodies>, recipes: &[(Arc<Form>, Vec<Rows>)]) -> u32 {
        *self.recipes.entry(Arc::as_ptr(shape)).or_insert_with(|| {
            self.forms.extend(recipes.iter().map(|(form, _)| form.clone()));
            (self.forms.len() - recipes.len()) as u32
        })
    }

    fn is_crowd(&self, things: u64) -> bool {
        self.laid.is_some() && things >= CROWD && self.crowds.len() < CROWDS
    }

    /// A form that stands in many places of its shape.
    fn crowd_of_one(&mut self, form: &Arc<Form>, places: &[Rows]) -> Arc<Crowd> {
        let key = vec![Arc::as_ptr(form).addr()];
        let held = Inside::Form { _held: form.clone() };
        self.crowd(key, held, || Crowd {
            forms: vec![form.clone()],
            things: places.iter().map(|place| inside(0, *place, 0)).collect(),
        })
    }

    /// The one that was made of the same before, if there is one.
    fn crowd(&mut self, key: Vec<usize>, held: Inside, make: impl FnOnce() -> Crowd) -> Arc<Crowd> {
        let known = self.geometries.crowds.get(&key).or_else(|| self.old.crowds.get(&key));
        let crowd = known.map_or_else(|| Arc::new(make()), |(_, crowd)| crowd.clone());
        self.geometries.crowds.insert(key, (held, crowd.clone()));
        crowd
    }

    /// A way to move faces with a number of its own. The same as in the subject before has the same number, so what it moved stays.
    fn moved(&mut self, how: Moved) -> Known {
        let known = self.geometries.moved.iter().chain(&self.old.moved);
        let last = known.clone().map(|k| k.0).max();
        let same = known.clone().find(|k| *k.1 == how).cloned();
        let known = same.unwrap_or_else(|| Known(last.map_or(0, |last| last + 1), Arc::new(how)));
        if !self.geometries.moved.contains(&known) {
            self.geometries.moved.push(known.clone());
        }
        known
    }

    /// What is drawn of a shape once its materials have moved it. None: they don't.
    fn moved_shape(
        &mut self,
        shape: &Arc<Shape>,
        own: &Drawn,
        of: &mut MadeOf,
        bench: &Bench,
    ) -> Result<Option<Arc<Recipes>>> {
        let said = own.recipes.iter().filter_map(|(form, _)| match &form.kind {
            Kind::Recipe(written) => Some(written.made_of.as_deref()),
            _ => None,
        });
        let unknown = (!own.too_much.is_empty()).then(|| Gauge::new(shape));
        let unknown = unknown
            .iter()
            .flat_map(|gauge| gauge.materials())
            .map(|of| Some(of.name.as_str()));
        let all = (!own.too_much.is_empty()).then_some(None);
        if !said
            .chain(unknown)
            .chain(all)
            .any(|said| of.materials.moves(of.scene, of.object, said).is_some())
        {
            return Ok(None);
        }
        let gauge = Arc::new(Gauge::new(shape));
        let named = gauge.materials().iter().map(|of| Some(of.name.as_str()));
        let ways = named.chain([None]).map(|said| {
            let moves = of.materials.moves(of.scene, of.object, said)?;
            Some(self.moved(Moved::new(moves, &of.drawn)))
        });
        let key = (Arc::as_ptr(shape).addr(), ways.collect::<Vec<_>>());
        let known = self.geometries.shapes.get(&key).or_else(|| self.old.shapes.get(&key));
        let held = match known {
            Some(held) => held.clone(),
            None => {
                let ways = key.1.iter().map(|way| way.as_ref().map(|known| known.1.clone()));
                let ways = ways.collect();
                let became = match own.too_much.is_empty() {
                    true => moved::shapes::moved(shape, &gauge, ways, bench)?,
                    false => moved::shapes::alone(shape, &gauge, ways, bench)?.map_or(Became::Same, Became::Moved),
                };
                let moved = match became {
                    Became::Moved(moved) => Ok(Arc::new(Form::all_of(&moved))),
                    Became::Same => Err(false),
                    Became::TooThin => Err(true),
                };
                (shape.clone(), moved)
            }
        };
        let recipes = held.1.clone();
        if let Err(true) = recipes {
            let name = of.object.and_then(|o| o.label()).map_or("A shape", |name| name);
            of.materials.wrong.insert(format!(
                "{name} is too thin for its size to be moved for real by its material, so it only looks bumpy. Make it thicker, or smaller"
            ));
        }
        self.geometries.shapes.insert(key, held);
        Ok(recipes.ok())
    }

    /// What is drawn of a shape that needs tiles, for its smooth surfaces where the view doesn't follow light, or as some of it is too much.
    /// None: it needs none. Fails with [`NotLaid`].
    fn laid_shape(
        &mut self,
        shape: &Arc<Shape>,
        too_much: &[Arc<Shape>],
        bench: &Bench,
    ) -> Result<Option<Arc<Recipes>>> {
        if self.laid.is_none() && too_much.is_empty() {
            return Ok(None);
        }
        let key = (Arc::as_ptr(shape).addr(), self.laid.is_some());
        let known = self.geometries.laid.get(&key).or_else(|| self.old.laid.get(&key));
        let held = match known {
            Some(held) => held.clone(),
            None => {
                let laid = match &self.laid {
                    Some(laid) if laid.has(too_much) => laid.clone(),
                    Some(_) => return Err(NotLaid.into()),
                    None => Arc::new(Laid::exact(too_much, bench)?),
                };
                let recipes = laid.shape(shape)?.map(|made| Arc::new(Form::all_of(&made)));
                (shape.clone(), recipes)
            }
        };
        let recipes = held.1.clone();
        self.geometries.laid.insert(key, held);
        Ok(recipes)
    }

    /// What the faces of it say they are made of, each once.
    fn said(&mut self, geometry: &Arc<Geometry>) -> Result<Said> {
        let key = Arc::as_ptr(geometry).addr();
        let known = self.geometries.said.get(&key).or_else(|| self.old.said.get(&key));
        let said = match known {
            Some((_, said)) => said.clone(),
            None => columns::said(geometry)?.into(),
        };
        self.geometries.said.insert(key, (geometry.clone(), said.clone()));
        Ok(said)
    }

    /// `from`: the geometry itself, where it is one.
    fn geometry(
        &mut self,
        levels: &Arc<Levels>,
        from: Option<&Arc<Geometry>>,
        place: &Matrix,
        id: u32,
        of: &mut MadeOf,
        bench: &Bench,
    ) -> Result<()> {
        if place.back().is_none() {
            return Ok(());
        }
        let deep = (self.laid.is_some() && !levels.patches.is_empty()).then(|| self.deep(levels));
        let left = self.room.map_or(u64::MAX, |[_, corners]| corners.min(LARGE));
        if let Some(deep) = deep.as_ref().filter(|deep| deep.corners() > left) {
            return self.large(deep, place, id, of);
        }
        let mut nests = Nests::default();
        let Some(whole) = self.nest(levels, from, of, &mut nests, bench)? else {
            return Ok(());
        };
        let many = nests.all[whole].many;
        if let Some(deep) = deep.as_ref().filter(|_| many > LARGE_THINGS) {
            return self.large(deep, place, id, of);
        }
        self.takes(0, many)?;
        let mut drawn = nests.all.iter().flat_map(|nest| &nest.drawable.forms);
        if self.is_crowd(many) && !drawn.any(|(_, form)| form.kind.is_thickened()) {
            let crowd = self.crowd_of(&nests, whole);
            self.crowds.push(CrowdPlaced {
                crowd,
                place: rows(place, &SAME),
                materials: nests.all.iter().flat_map(|nest| nest.materials.clone()).collect(),
                id,
                object: id,
            });
            return Ok(());
        }
        nests.each(whole, place, &mut |nest, form, at| {
            let nest = &nests.all[nest];
            let thing = Thing {
                form: self.form(&nest.drawable.forms[form].1),
                place: rows(at, &METERS),
                material: nest.materials[form],
                id,
                object: id,
            };
            self.things.push(thing);
        });
        Ok(())
    }

    /// The levels of a geometry for the engine, the same as before.
    fn deep(&mut self, levels: &Arc<Levels>) -> Arc<Deep> {
        let key = Arc::as_ptr(levels).addr();
        let known = self.geometries.larges.get(&key).or_else(|| self.old.larges.get(&key));
        let deep = known.map_or_else(|| Arc::new(Deep::new(levels)), |(_, deep)| deep.clone());
        self.geometries.larges.insert(key, (levels.clone(), deep.clone()));
        deep
    }

    /// Has the engine take as much of a geometry as the eye needs. Its levels know nothing of what single faces are made of.
    fn large(&mut self, deep: &Arc<Deep>, place: &Matrix, id: u32, of: &mut MadeOf) -> Result<()> {
        ensure!(self.larges.len() < LARGES, TooLarge);
        self.larges.push(Large {
            detail: deep.clone(),
            place: rows(place, &SAME),
            material: (of.materials).with(of.scene, of.object, of.said, &[], false),
            id,
            object: id,
        });
        Ok(())
    }

    /// All of a geometry, in its own space.
    fn crowd_of(&mut self, nests: &Nests, whole: usize) -> Arc<Crowd> {
        let held: Vec<_> = nests.all.iter().map(|nest| nest.drawable.clone()).collect();
        let key = held.iter().map(|drawable| Arc::as_ptr(drawable).addr()).collect();
        self.crowd(key, Inside::Geometry { _held: held }, || {
            let (mut forms, mut first) = (vec![], vec![]);
            for nest in &nests.all {
                first.push(forms.len());
                forms.extend(nest.drawable.forms.iter().map(|(_, form)| form.clone()));
            }
            let mut things = vec![];
            nests.each(whole, &Matrix::moved([0.0; 3]), &mut |nest, form, at| {
                // each form has a number in the list of materials too
                let number = (first[nest] + form) as u32;
                things.push(inside(number, rows(at, &METERS), number));
            });
            Crowd { forms, things }
        })
    }

    /// Adds a geometry to the nests, and all that is in it, each once. None: there is nothing to see of it.
    fn nest(
        &mut self,
        levels: &Arc<Levels>,
        from: Option<&Arc<Geometry>>,
        of: &mut MadeOf,
        nests: &mut Nests,
        bench: &Bench,
    ) -> Result<Option<usize>> {
        let place = (
            Arc::as_ptr(levels).addr(),
            from.map_or(0, |from| Arc::as_ptr(from).addr()),
        );
        if let Some(known) = nests.known.get(&place) {
            return Ok(*known);
        }
        if levels.patches.is_empty() {
            return Ok(None);
        }
        let all_one = of.object.is_some_and(|o| of.scene.has_material(o));
        let said = match from.filter(|_| !all_one) {
            Some(geometry) => self.said(geometry)?,
            None => [].into(),
        };
        let mut part = |of: &mut MadeOf, named: Option<&Arc<str>>| {
            let said = named.map(|said| &**said).or(of.said);
            // only what has faces can be cut finer
            let faces = from.filter(|geometry| geometry.faces.many() > 0);
            let moves = faces.and_then(|_| of.materials.moves(of.scene, of.object, said));
            let is_smooth = moves.as_ref().is_some_and(|moves| !moves.and_bumps);
            let asks = of.materials.asks(of.scene, of.object, said, is_smooth);
            let columns = |asks: &Asks| from.map_or(vec![], |geometry| columns::columns(geometry, asks));
            let moved = moves.map(|moves| {
                let how = self.moved(Moved::new(moves, &of.drawn));
                let reads = columns(&how.1.asks());
                (how, reads)
            });
            columns::Of {
                said: named.cloned(),
                columns: columns(&asks),
                moved,
            }
        };
        let parts: Vec<_> = match said.is_empty() {
            true => vec![part(of, None)],
            false => said.iter().map(|said| part(of, Some(said))).collect(),
        };
        // the levels know nothing of columns, balls, parts and what moves
        let is_more = |part: &columns::Of| !part.columns.is_empty() || part.moved.is_some();
        let asked = from.filter(|g| parts.len() > 1 || is_more(&parts[0]) || columns::has_balls(g));
        let key = (
            Arc::as_ptr(levels).addr(),
            asked.map_or(0, |g| Arc::as_ptr(g).addr()),
            parts,
        );
        if !self.geometries.all.contains_key(&key) {
            let moved = key.2.iter().filter(|part| part.moved.is_some()).count() as u64;
            self.takes(1, levels.whole_corners() + moved * moved::CORNERS)?;
        }
        let drawable = match self.geometries.all.get(&key).or_else(|| self.old.all.get(&key)) {
            Some((.., drawable)) => drawable.clone(),
            None => {
                let forms = match asked {
                    Some(geometry) => columns::forms(geometry, levels.patches[0].middle, &key.2, bench)?,
                    None => whole(levels)?.into_iter().map(|form| (0, form)).collect(),
                };
                let (copies, mut used) = (copies(levels)?, BTreeMap::new());
                for (thing, _) in &copies {
                    *used.entry(*thing).or_default() += 1;
                }
                Arc::new(Drawable {
                    forms: forms.into_iter().map(|(part, form)| (part, Arc::new(form))).collect(),
                    copies,
                    used,
                })
            }
        };
        let held = (levels.clone(), asked.cloned(), drawable.clone());
        let material = |(part, _): &(usize, _)| {
            let part = &key.2[*part];
            let said = part.said.as_deref().or(of.said);
            let is_smooth = part.moved.as_ref().is_some_and(|(how, _)| how.1.is_smooth());
            (of.materials).with(of.scene, of.object, said, &part.columns, is_smooth)
        };
        let materials = drawable.forms.iter().map(material).collect();
        self.geometries.all.insert(key, held);
        let mut things = vec![None; levels.things.len()];
        for &thing in drawable.used.keys() {
            let from = from.and_then(|geometry| geometry.things.get(thing));
            things[thing] = self.nest(&levels.things[thing], from, of, nests, bench)?;
        }
        let copies = drawable
            .used
            .iter()
            .filter_map(|(thing, copies)| Some((things[*thing]?, copies)));
        let many = copies.fold(drawable.forms.len() as u64, |many, (thing, copies)| {
            many.saturating_add(nests.all[thing].many.saturating_mul(*copies))
        });
        nests.all.push(Nest {
            drawable,
            middle: Matrix::moved(levels.patches[0].middle),
            materials,
            things,
            many,
        });
        let number = Some(nests.all.len() - 1);
        nests.known.insert(place, number);
        Ok(number)
    }
}

/// A thing in a crowd.
fn inside(form: u32, place: Rows, material: u32) -> Thing {
    Thing {
        form,
        place,
        material,
        id: 0,
        object: 0,
    }
}

/// All that the view has of its own triangles, lines and dots, in one form each.
fn whole(levels: &Levels) -> Result<Vec<Form>> {
    let mut forms = vec![];
    for whole in levels.whole()? {
        // in millimeters, as recipes are
        let mut points: Vec<Point> = bytemuck::allocation::cast_vec(whole.points);
        points.iter_mut().for_each(|p| p.at = p.at.map(|x| x * MM as f32));
        let corners = &whole.corners;
        let form = match whole.kind {
            MeshKind::Triangles => Form::plain(Kind::Triangles, &points, corners.as_chunks::<3>().0),
            MeshKind::Lines => Form::plain(Kind::Lines, &points, corners.as_chunks::<2>().0),
            MeshKind::Dots => Form::plain(Kind::Dots, &points, corners.as_chunks::<1>().0),
        };
        forms.extend(form?);
    }
    Ok(forms)
}

fn copies(levels: &Levels) -> Result<Vec<(usize, Matrix)>> {
    let mut copies = vec![];
    for (i, patch) in levels.patches.iter().enumerate() {
        if patch.copies == 0 || !patch.finer().is_empty() {
            continue;
        }
        let held = levels.read(i)?;
        for group in held.groups() {
            let thing = &levels.things[group.thing as usize];
            if thing.patches.is_empty() {
                continue;
            }
            let spots = &held.spots()[group.first as usize..][..group.many as usize];
            copies.extend(
                spots
                    .iter()
                    .map(|spot| (group.thing as usize, copy_place(patch, spot, thing))),
            );
        }
    }
    Ok(copies)
}

/// From a form's own space to the world.
pub(crate) fn rows(place: &Matrix, own: &Rows) -> Rows {
    std::array::from_fn(|r| {
        let on = |c: usize| (0..3).map(|k| place.turn[r][k] * own[k][c]).sum::<f64>();
        [on(0), on(1), on(2), on(3) + place.at[r]]
    })
}

fn standing(place: &Matrix) -> Rows {
    std::array::from_fn(|r| {
        let [x, y, z] = place.turn[r];
        [x, y, z, place.at[r]]
    })
}

/// A number from 0 to 1 that an object keeps, so that no two look the same.
fn chance(object: &Name) -> f32 {
    let sum = blake3::hash(object.as_bytes());
    let [a, b, c, ..] = *sum.as_bytes();
    f32::from(a) / 256.0 + f32::from(b) / 65536.0 + f32::from(c) / 16_777_216.0
}

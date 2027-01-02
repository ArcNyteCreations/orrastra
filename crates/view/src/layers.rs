// SPDX-License-Identifier: GPL-3.0-or-later
//! What lies on a material, for the picture engine: how its surface was worked, and layers of other matter with a thickness.
//!
//! At each place the layers are worked out from the top: how much is worn away there, which of them that leaves and how thick, and what
//! of the light gets through those. What comes out is a mixture, each surface as often as it is seen. So two of them never blend into a
//! third, however far away they are seen from.

use orrastra_geometry::{Compare, Formula, Math, MathTwo, ValueKind};
use orrastra_nodes::{Results, along_normal};
use orrastra_render::{Lobe, Look, Material, Mixed, Mixture, Relief, Slot, UNDER};
use orrastra_scene::{Finish, Layer, Material as Kept, Scene, Value};

use crate::materials::{by_nodes, displacement, given, set_all, slot};
use crate::paint::{forget, given as own};

/// A material with all that lies on it, and what the picture leaves out of it, in words. `by`: light falls on it as if its surface lay so
/// far elsewhere. `is_cut`: some shape says where its layers lie (*Coat Here*), and a cut may go through them.
pub(crate) fn dressed(
    scene: &Scene,
    kept: &Kept,
    by: Option<&Formula>,
    results: &Results,
    gain: f64,
    is_cut: bool,
) -> Result<(Material, Option<String>), String> {
    let mut told = vec![];
    let mut stack = vec![];
    for layer in kept.layers() {
        match scene.materials().get(layer.material) {
            Some(of) => stack.push((layer, &**of)),
            None => told.push("what one of its layers is made of is gone, so that is left out".to_owned()),
        }
    }
    let said = |path: &str, typed: f64| -> Result<Formula, String> {
        let Some((node, out)) = kept.fed(path) else {
            return Ok(typed.into());
        };
        Ok(match given(results, node, out)? {
            Some(orrastra_nodes::Data::Value(f)) => f.to(ValueKind::Number),
            _ => typed.into(),
        })
    };
    let of_layer = |layer: &Layer, name: &str, typed: f64| match layer.id {
        "" => Ok(typed.into()),
        id => said(&format!("layers.{id}.{name}"), typed),
    };
    let worn = kept.setting("worn").and_then(Value::number).unwrap_or(0.0);
    let worn = said("worn", worn)?.max(0.0);
    let mut lies = vec![];
    for (layer, of) in &stack {
        let thick = of_layer(layer, "thickness", layer.thickness)?.max(0.0);
        let covers = of_layer(layer, "coverage", layer.coverage)?.max(0.0).min(1.0);
        lies.push(Lies {
            thick,
            covers,
            by: displacement(of, results)?,
        });
    }

    // where a layer ends there is a step as high as it is thick
    let high = lies.iter().fold(-&worn, |sum, l| sum + &l.covers * &l.thick);
    let steps = high.everywhere().is_none().then(|| along_normal(&high));
    let sum = |a: Option<Formula>, b: Option<Formula>| match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    };
    let below = sum(by.cloned(), steps);

    let worked = |kept: &Kept, by: Option<&Formula>, told: &mut Vec<String>| -> Result<Material, String> {
        let (mut made, later) = by_nodes(kept, by, results, gain)?;
        told.extend(later);
        for finish in kept.finishes() {
            let amount = match kept.fed(&format!("finishes.{}.amount", finish.id)) {
                Some((node, out)) if !finish.id.is_empty() => match given(results, node, out)? {
                    Some(orrastra_nodes::Data::Value(f)) => f.to(ValueKind::Number).max(0.0).min(1.0),
                    _ => finish.amount.into(),
                },
                _ => finish.amount.into(),
            };
            made = finished(made, &finish, &amount);
        }
        Ok(made)
    };
    let base = worked(kept, below.as_ref(), &mut told)?;
    // nothing can lie where the material itself has a hole
    let ground = Ground {
        alpha: base.mixture.is_none().then(|| one(&base, Slot::ALPHA)),
        solid: match base.mixture.as_ref().and_then(|m| m.open.as_ref()) {
            Some(open) => 1.0 - mean(open).max(0.0).min(1.0),
            None => 1.0.into(),
        },
    };
    let mut made = base;
    let mut above: Vec<Formula> = vec![];
    for l in lies.iter().rev() {
        above.push(above.last().map_or(0.0.into(), Formula::clone) + &l.covers * &l.thick);
    }
    let under = is_cut.then(|| Formula::attribute(UNDER, ValueKind::Number, [0.0; 3]));
    for (k, ((_, of), l)) in stack.iter().zip(&lies).enumerate() {
        let top = match (lies.len() - 1 - k).checked_sub(1) {
            Some(i) => above[i].clone(),
            None => 0.0.into(),
        };
        let left = top + &l.thick - &worn;
        // the side of a layer that was cut through shows what it is made of, in full
        let bared = match &under {
            Some(deep) => &left - deep,
            None => left.clone(),
        };
        let left = flat(left.max(0.0).min(&l.thick));
        let is_there = flat(bared.max(0.0).min(&l.thick))
            .is(Compare::Greater, 0.0)
            .choose(&1.0.into(), &0.0.into());
        let covers = flat(&l.covers * &ground.solid * is_there);
        if same(&covers, 0.0) {
            continue;
        }
        let by = sum(below.clone(), l.by.clone());
        let layer = worked(of, by.as_ref(), &mut told)?;
        made = laid(made, layer, &covers, &left, &ground);
    }
    told.sort();
    told.dedup();
    Ok((made, (!told.is_empty()).then(|| told.join("; "))))
}

/// How a layer lies, where no number of it was worked out yet.
struct Lies {
    thick: Formula,
    covers: Formula,
    /// What its own nodes move its surface by.
    by: Option<Formula>,
}

struct Ground {
    alpha: Option<Formula>,
    solid: Formula,
}

/// One number for all places, where it is that.
fn flat(f: Formula) -> Formula {
    match f.everywhere() {
        Some(all) => Formula::fixed(&all.iter().map(|x| f64::from(*x)).collect::<Vec<_>>(), f.kind()),
        None => f,
    }
}

fn same(f: &Formula, x: f32) -> bool {
    f.everywhere().is_some_and(|all| all.iter().all(|a| *a == x))
}

/// One after the other. Nothing where one of them is nothing everywhere, whatever the other is.
fn of_both(a: &Formula, b: &Formula) -> Formula {
    match same(a, 0.0) || same(b, 0.0) {
        true => 0.0.into(),
        false => flat(a * b),
    }
}

fn mean(f: &Formula) -> Formula {
    match f.size() {
        3 => f.picks::<3>().iter().fold(Formula::number(0.0), |sum, x| sum + x) / 3.0,
        _ => f.clone(),
    }
}

fn exp(f: Formula) -> Formula {
    f.math(Math::Exponent)
}

/// Each color alone.
fn each(f: impl Fn(usize) -> Formula) -> Formula {
    flat(Formula::join([0, 1, 2].map(f)).to(ValueKind::Color))
}

/// A number of a look: what a formula gives there, or what it says itself.
fn one(of: &Material, at: Slot) -> Formula {
    own(of, at, 1).unwrap_or_else(|| f64::from(of.plain_numbers(at, 1)[0]).into())
}

fn three(of: &Material, at: Slot) -> Formula {
    own(of, at, 3).unwrap_or_else(|| {
        let all: Vec<f64> = of.plain_numbers(at, 3).iter().map(|x| f64::from(*x)).collect();
        Formula::fixed(&all, ValueKind::Color)
    })
}

/// Sets a number by what it is called in each model, whatever gave it before.
fn put(of: &mut Material, names: [&str; 2], f: &Formula) {
    let name = names[usize::from(matches!(of.look, Look::OpenPbr(_)))];
    if let Some((slot, many, _)) = slot(&of.look, name) {
        forget(of, slot, many);
    }
    set_all(of, &[(name, f)]);
}

/// The surfaces that it is made of, each with how much there is of it.
fn apart(of: Material) -> (Material, Mixture) {
    let mut of = of;
    match of.mixture.take() {
        Some(mixture) => (of, mixture),
        None => {
            let much = Formula::number(1.0);
            let parts = vec![Mixed { much, of: of.clone() }];
            (
                of,
                Mixture {
                    parts,
                    ..Default::default()
                },
            )
        }
    }
}

/// The other way round. What the material says of its sides and its shadows is that of `outer`.
fn together(outer: Material, mut all: Mixture) -> Material {
    all.parts.retain(|p| !same(&p.much, 0.0));
    let alone = all.open.is_none() && all.glow.is_none() && all.bend.is_none();
    if let ([one], true) = (&all.parts[..], alone)
        && same(&one.much, 1.0)
    {
        let of = one.of.clone();
        return Material {
            look: of.look,
            given: of.given,
            reliefs: of.reliefs,
            lobe: of.lobe,
            mixture: None,
            ..outer
        };
    }
    Material {
        mixture: Some(all),
        ..outer
    }
}

/// A surface that was worked like this, in part or all over.
fn finished(of: Material, finish: &Finish, amount: &Formula) -> Material {
    if same(amount, 0.0) {
        return of;
    }
    let (outer, mut all) = apart(of);
    let mut parts = vec![];
    for part in all.parts {
        let mut worked = part.of.clone();
        work(&mut worked, finish);
        if same(amount, 1.0) {
            parts.push(Mixed { of: worked, ..part });
            continue;
        }
        parts.push(Mixed {
            much: flat(&part.much * amount),
            of: worked,
        });
        parts.push(Mixed {
            much: flat(&part.much * (1.0 - amount)),
            of: part.of,
        });
    }
    all.parts = parts;
    together(outer, all)
}

fn work(of: &mut Material, finish: &Finish) {
    let model = match of.look {
        Look::Principled(_) => "principled",
        Look::OpenPbr(_) => "openpbr",
    };
    for (name, value) in finish.look(model).into_iter().flat_map(|all| all.iter()) {
        let f = match (value.number(), value.numbers::<3>()) {
            (Some(x), _) => Formula::number(x),
            (_, Some(all)) => Formula::fixed(&all, ValueKind::Color),
            _ => continue,
        };
        put(of, [name; 2], &f);
    }
    of.reliefs.clear(); // the last tool takes the marks of the one before away
    let Some(grain) = finish.grain else { return };
    let waves = 1.0 / grain.wide.max(1e-7);
    // of three sizes, so that no two marks are alike. Lines are some eighty times as long as wide
    for (offset, finer, much) in [(1.0, 1.0, 0.5), (5.0, 0.41, 0.6), (9.0, 1.96, 0.3)] {
        let scale = std::array::from_fn(|k| (waves * finer * if grain.along == Some(k) { 0.012 } else { 1.0 }) as f32);
        of.reliefs.push(Relief {
            place: Formula::attribute("sh_own", ValueKind::Vector, [0.0; 3]),
            scale,
            offset: [offset; 3],
            octaves: 1,
            roughness: 0.5,
            high: (grain.high * much) as f32,
        });
    }
    if let Some(k) = grain.along {
        let row = |name| Formula::attribute(name, ValueKind::Vector, [0.0; 3]).pick(k);
        forget(of, Slot::TANGENT, 3);
        of.set(
            Slot::TANGENT,
            Formula::join(["obj_back_x", "obj_back_y", "obj_back_z"].map(row)),
        );
    }
}

/// What a layer does to light that wants through it.
struct Through {
    /// How much of the surface is there, without what is clear.
    solid: Formula,
    /// Of light that falls on it, as much comes back as from one without an end, by color.
    hides: Formula,
    /// Of light that comes from below so much is sent back.
    back: Formula,
    /// Scattered light that comes out below.
    comes: Formula,
    /// Light that met nothing in it.
    straight: Formula,
    /// How much of the surface is clear.
    clear: Formula,
    /// The color light has after it went through the clear part and back.
    tint: Formula,
}

/// Paint by Kubelka and Munk: light goes up and down in it, and is scattered as often as the look's radius says. One without light under
/// its surface hides all, however thin it is.
fn through(of: &Material, covers: &Formula, left: &Formula) -> Through {
    let clear = of_both(&flat(one(of, Slot::TRANSMISSION).max(0.0).min(1.0)), covers);
    let solid = flat(covers - &clear);
    let under = one(of, Slot::SUBSURFACE).max(0.0).min(1.0);
    let (is_open, none, all) = (
        matches!(of.look, Look::OpenPbr(_)),
        Formula::number(0.0),
        Formula::number(1.0),
    );
    let (color, clear_color) = match is_open {
        true => (three(of, Slot::SUBSURFACE_COLOR), three(of, Slot::TRANSMISSION_COLOR)),
        false => (three(of, Slot::BASE_COLOR), three(of, Slot::BASE_COLOR)),
    };
    let depth = match &of.look {
        Look::Principled(p) => p.transmission_depth,
        Look::OpenPbr(p) => p.transmission_depth,
    };
    // there and back is twice
    let turns = match depth > 0.0 {
        true => left * (2.0 / f64::from(depth)),
        false if is_open => 2.0.into(),
        false => 1.0.into(),
    };
    let tint = match same(&clear, 0.0) {
        true => all.clone(),
        false => each(|k| clear_color.pick(k).max(1e-4).min(1.0).with(MathTwo::Power, &turns)),
    };
    let (mut hides, mut back, mut comes, mut straight) = (all.clone(), none.clone(), none.clone(), none);
    if !same(&under, 0.0) {
        let scale = one(of, Slot::SUBSURFACE_SCALE);
        let radius = three(of, Slot::SUBSURFACE_RADIUS);
        let times = |k: usize| left / (radius.pick(k) * &scale).max(1e-9);
        let gone = |k: usize| {
            let r = color.pick(k).max(1e-3).min(0.999);
            let a = (1.0 + &r * &r) / (&r * 2.0);
            let b = &a - &r;
            let x = exp((&b * times(k) * -0.75).max(-40.0));
            let (less, more) = (1.0 - &x * &x, 1.0 + &x * &x);
            let below = &a * &less + &b * more;
            (less / &below, r, &b * 2.0 * x / below)
        };
        hides = each(|k| {
            let (back, endless, _) = gone(k);
            1.0 - &under + &under * (back / endless).min(1.0)
        });
        back = each(|k| &under * gone(k).0);
        comes = each(|k| &under * gone(k).2);
        straight = each(|k| &under * exp(-times(k)));
    }
    Through {
        solid,
        hides,
        back,
        comes,
        straight,
        clear,
        tint,
    }
}

/// Lays one material on another. It covers so much of it, and `left` is how thick it is.
fn laid(below: Material, layer: Material, covers: &Formula, left: &Formula, ground: &Ground) -> Material {
    let (outer, mut all) = apart(below);
    let (_, top) = apart(layer);
    let mut parts = vec![];
    // what is not covered, and how much gets to what is below through each part of the layer
    let mut bare = 1.0
        - covers
            * top
                .open
                .as_ref()
                .map_or(1.0.into(), |open| 1.0 - mean(open).max(0.0).min(1.0));
    let mut ways = vec![];
    for part in &top.parts {
        let alpha = one(&part.of, Slot::ALPHA).max(0.0).min(1.0);
        let there = flat(covers * mean(&part.much) * &alpha);
        bare = bare + covers * mean(&part.much) * (1.0 - alpha);
        ways.push((through(&part.of, &there, left), part));
    }
    bare = flat(bare.max(0.0));

    for part in all.parts {
        let is_clear = one(&part.of, Slot::TRANSMISSION).max(0.0).min(1.0);
        let color = three(&part.of, Slot::BASE_COLOR);
        // light that has come through goes up and down between the two. Into something clear it goes once and doesn't come back
        let gets = |t: &Through| {
            each(|k| {
                let comes = t.comes.sized(3).pick(k);
                let again = 1.0 - t.back.sized(3).pick(k) * color.pick(k).max(0.0).min(1.0);
                &comes * &comes / again.max(1e-3) * (1.0 - &is_clear) + t.straight.sized(3).pick(k) * &is_clear
            })
        };
        parts.push(Mixed {
            much: of_both(&part.much, &bare),
            of: part.of.clone(),
        });
        for (t, top) in &ways {
            if !same(&t.clear, 0.0) {
                parts.push(Mixed {
                    much: of_both(&part.much, &t.clear),
                    of: coated(&part.of, &top.of, &t.tint),
                });
            }
            let gets = of_both(&t.solid, &gets(t));
            if !same(&gets, 0.0) {
                parts.push(Mixed {
                    much: of_both(&part.much, &gets),
                    of: coated(&part.of, &top.of, &1.0.into()),
                });
            }
        }
        // what is scattered in the paint goes on into what is clear below, to all sides
        for (t, _) in &ways {
            let glows = of_both(
                &of_both(&part.much, &t.solid),
                &of_both(&flat(is_clear.clone()), &flat((&t.comes - &t.straight).max(0.0))),
            );
            if !same(&glows, 0.0) {
                parts.push(Mixed {
                    much: glows,
                    of: veil(),
                });
            }
        }
    }
    for (t, part) in &ways {
        let mut of = part.of.clone();
        put(&mut of, ["transmission_weight"; 2], &0.0.into());
        // it is far thinner than light would go in it, and what gets through is counted above
        put(&mut of, ["subsurface_scale", "subsurface_radius"], &0.0.into());
        match &mut of.look {
            Look::Principled(p) => p.thin_wall = false,
            Look::OpenPbr(p) => p.geometry_thin_walled = false,
        }
        let alpha = ground.alpha.clone().unwrap_or_else(|| 1.0.into());
        put(&mut of, ["alpha", "geometry_opacity"], &alpha);
        parts.push(Mixed {
            much: of_both(&t.solid, &t.hides),
            of,
        });
    }
    let lit = |much: &Formula, glow: &Option<Formula>| glow.as_ref().map(|g| g * much);
    let (up, own) = (lit(&bare, &all.glow), lit(covers, &top.glow));
    all.glow = match (up, own) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    };
    all.parts = parts;
    together(outer, all)
}

/// What sends all light on to the other side and scatters it.
fn veil() -> Material {
    Material::new(Look::Principled(orrastra_render::Principled {
        base_color: [1.0; 3],
        specular_ior_level: 0.0,
        ior: 1.0,
        subsurface_weight: 1.0,
        subsurface_anisotropy: 1.0,
        thin_wall: true,
        ..Default::default()
    }))
}

/// A surface under something clear, which shines as that does and adds nothing else but its color.
fn coated(of: &Material, by: &Material, tint: &Formula) -> Material {
    let mut of = of.clone();
    if of.lobe != Lobe::All {
        return of; // these have other uses for the numbers of a coat
    }
    // a coat has no number for how strong it shines, so one that shines less is as if it bent light less
    let plain = if matches!(by.look, Look::OpenPbr(_)) { 1.0 } else { 0.5 };
    let (strong, ior) = (one(by, Slot::SPECULAR), one(by, Slot::IOR));
    let ior = match same(&strong, plain as f32) {
        true => ior,
        false => {
            let half = Formula::number(0.5);
            let back = (&ior - 1.0) / (&ior + 1.0);
            let back = (&back * &back * (strong / plain).max(0.0)).with(MathTwo::Power, &half);
            let back = back.min(0.99);
            (1.0 + &back) / (1.0 - back)
        }
    };
    // where it has a coat already the two are one: nothing is seen between varnish and varnish but their color
    let (coat, color) = (one(&of, Slot::COAT).max(0.0).min(1.0), three(&of, Slot::COAT_TINT));
    let tint = each(|k| tint.sized(3).pick(k) * (1.0 - &coat * (1.0 - color.pick(k))));
    for (names, f) in [
        (["coat_weight"; 2], 1.0.into()),
        (["coat_tint", "coat_color"], tint),
        (["coat_roughness"; 2], one(by, Slot::ROUGHNESS)),
        (["", "coat_roughness_anisotropy"], 0.0.into()),
        (["coat_ior"; 2], ior),
        (["", "coat_darkening"], 0.0.into()),
    ] {
        put(&mut of, names, &f);
    }
    forget(&mut of, Slot::COAT_NORMAL, 3);
    if let Some(normal) = own(by, Slot::NORMAL, 3) {
        of.set(Slot::COAT_NORMAL, normal);
    }
    of
}

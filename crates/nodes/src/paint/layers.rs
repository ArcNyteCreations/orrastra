// SPDX-License-Identifier: GPL-3.0-or-later
//! Layers of paint, and how they lie over each other and over the look of an object.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use orrastra_geometry::{Coat, Compare, Formula, RowMath, ValueKind, Words};
use orrastra_paint::{Path, Strokes};
use orrastra_scene::{Map, V3, Value};

use super::textures::{Texture, named, turned, wired};
use super::{ground, levels, masks};
use crate::materials::{along, normal, own, raised};
use crate::values::{blend, clamped, color, mixed, quick};
use crate::{Call, Data, NodeCode};

/// What can be painted, as the settings of a layer call it. A layer paints some of them and leaves the others as they are.
pub const CHANNELS: [&str; MANY] = [
    "albedo",
    "roughness",
    "metal",
    "specular",
    "normal",
    "height",
    "emission",
    "opacity",
    "coat",
    "anisotropy",
    "tangent",
];
const MANY: usize = 11;

/// Auto lays what only bends the surface on top of the bends below, and everything else in place of it. Detail adds what is above the
/// middle and takes away what is below it. The others are Blender's.
const WAYS: [&str; 21] = [
    "auto",
    "normal",
    "multiply",
    "add",
    "subtract",
    "screen",
    "overlay",
    "detail",
    "darken",
    "lighten",
    "burn",
    "dodge",
    "soft_light",
    "linear_light",
    "difference",
    "exclusion",
    "divide",
    "hue",
    "saturation",
    "colour",
    "value",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    Color,
    Glow,
    /// 0 to 1.
    Share,
    Height,
    Normal,
    Tangent,
}

fn holds(channel: usize) -> Holds {
    match CHANNELS[channel] {
        "albedo" => Holds::Color,
        "emission" => Holds::Glow,
        "height" => Holds::Height,
        "normal" => Holds::Normal,
        "tangent" => Holds::Tangent,
        _ => Holds::Share,
    }
}

/// Layers of paint, the lowest first.
#[derive(Clone, Default)]
pub struct Layers(pub Vec<Layer>);

#[derive(Clone)]
pub struct Layer {
    /// How much of it shows, 0 to 1.
    much: Formula,
    /// The same for one channel alone.
    each: [f64; MANY],
    does: Does,
}

#[derive(Clone)]
enum Does {
    Fill(Vec<Painted>),
    /// What a hand laid, and how each channel is blended. It is a fill once it is known what the strokes leave on a surface.
    Strokes(Strokes, [&'static str; MANY]),
    /// Lies on what is below, and then shows in part.
    Through(Layers),
    /// Is put together by itself first, and then laid on as one layer, each channel in its way.
    Apart(Layers, [&'static str; MANY]),
    /// Changes what is below: new formulas for these channels, which have the old one in them as the attribute [`BELOW`].
    Filter(Vec<(usize, Formula)>),
    /// Reads these channels of what is below so many meters away.
    Warp(Vec<usize>, Formula),
    /// Takes these channels of what is below as they are around a place, this far. With a number what is unlike that becomes more so.
    Blur(Vec<usize>, f64, Option<f64>),
}

#[derive(Clone)]
struct Painted {
    channel: usize,
    value: Formula,
    covers: Option<Formula>,
    way: &'static str,
}

const BELOW: &str = "paint_below";

/// What there is of a channel so far.
#[derive(Clone)]
struct Seen {
    value: Formula,
    /// How much of it is there. All, without one.
    covers: Option<Formula>,
    changed: bool,
}

impl Layers {
    /// White where this mask lets through, black where it doesn't.
    pub fn of_mask(mask: &Formula) -> Layers {
        let fill = |value: f64| Layer {
            much: 1.0.into(),
            each: [1.0; MANY],
            does: Does::Fill(vec![Painted {
                channel: 0,
                value: Formula::fixed(&[value; 3], ValueKind::Color),
                covers: None,
                way: "normal",
            }]),
        };
        let white = Layer {
            much: mask.clone(),
            ..fill(1.0)
        };
        Layers(vec![fill(0.0), white])
    }

    /// What is seen of a look with this paint on it, for each of [`CHANNELS`]: None where nothing paints that. Colors are linear
    /// Rec.709, the height is in millimeters, the normal and the tangent are in the world.
    pub fn over(&self, look: &[Formula; MANY]) -> [Option<Formula>; MANY] {
        let mut now = look.clone().map(|value| Seen {
            value,
            covers: None,
            changed: false,
        });
        self.lay(&mut now);
        now.map(|seen| seen.changed.then_some(seen.value))
    }

    /// The same for whoever draws it, with the height in the normal, on a surface that is smooth but for `normal`.
    pub fn drawn(&self, look: &[Formula; MANY]) -> [Option<Formula>; MANY] {
        let at = |id: &str| CHANNELS.iter().position(|c| *c == id).expect("it is one of them");
        let mut all = self.over(look);
        if let Some(height) = all[at("height")].take() {
            let normal = all[at("normal")].take();
            let normal = normal.as_ref().unwrap_or(&look[at("normal")]);
            all[at("normal")] = Some(raised(normal, &(height / 1000.0)));
        }
        all
    }

    /// The same on a surface: `find` says what strokes leave there.
    pub fn on(&self, find: &mut dyn FnMut(&Strokes) -> Result<Arc<Coat>>) -> Result<Layers> {
        let mut laid = vec![];
        for coat in self.awaited() {
            let strokes = coat.awaits().and_then(|what| what.downcast_ref::<Strokes>());
            let now = find(strokes.context("only strokes are laid later")?)?;
            laid.push((coat, now));
        }
        self.on_surface(find, &laid)
    }

    fn on_surface(
        &self,
        find: &mut dyn FnMut(&Strokes) -> Result<Arc<Coat>>,
        laid: &[(Arc<Coat>, Arc<Coat>)],
    ) -> Result<Layers> {
        let now = |f: &Formula| match laid.is_empty() {
            true => f.clone(),
            false => Formula::laid(std::slice::from_ref(f), laid).remove(0),
        };
        let one = |layer: &Layer| {
            let does = match &layer.does {
                Does::Strokes(strokes, ways) => Does::Fill(painted(strokes, &find(strokes)?, ways)),
                Does::Through(inside) => Does::Through(inside.on_surface(find, laid)?),
                Does::Apart(inside, ways) => Does::Apart(inside.on_surface(find, laid)?, *ways),
                Does::Fill(all) => Does::Fill(
                    all.iter()
                        .map(|one| Painted {
                            value: now(&one.value),
                            covers: one.covers.as_ref().map(now),
                            ..one.clone()
                        })
                        .collect(),
                ),
                Does::Filter(all) => Does::Filter(all.iter().map(|(channel, f)| (*channel, now(f))).collect()),
                Does::Warp(channels, by) => Does::Warp(channels.clone(), now(by)),
                Does::Blur(channels, size, sharpens) => Does::Blur(channels.clone(), *size, *sharpens),
            };
            Ok(Layer {
                much: now(&layer.much),
                each: layer.each,
                does,
            })
        };
        Ok(Layers(self.0.iter().map(one).collect::<Result<_>>()?))
    }

    /// The strokes of its masks, each once.
    fn awaited(&self) -> Vec<Arc<Coat>> {
        let all: Vec<Formula> = self.formulas().into_iter().cloned().collect();
        Formula::awaited(&all)
    }

    /// Whether something in it goes by where the surface is.
    pub fn has_strokes(&self) -> bool {
        fn lays(layers: &Layers) -> bool {
            layers.0.iter().any(|layer| match &layer.does {
                Does::Strokes(..) => true,
                Does::Through(inside) | Does::Apart(inside, _) => lays(inside),
                _ => false,
            })
        }
        lays(self) || !self.awaited().is_empty()
    }

    /// The normal, the height and the tangent of a surface that says nothing of them.
    pub fn bare() -> [(&'static str, Formula); 3] {
        [
            ("normal", normal()),
            ("height", 0.0.into()),
            ("tangent", along(&normal())),
        ]
    }

    fn lay(&self, now: &mut [Seen; MANY]) {
        for layer in &self.0 {
            let much = |channel: usize| match layer.each[channel] {
                1.0 => layer.much.clone(),
                part => &layer.much * part,
            };
            match &layer.does {
                Does::Fill(coats) => {
                    for coat in coats {
                        let much = much(coat.channel);
                        let much = coat.covers.as_ref().map_or(much.clone(), |covers| much * covers);
                        now[coat.channel].put(coat.channel, &coat.value, &much, coat.way);
                    }
                }
                Does::Strokes(..) => {} // no surface is known yet
                Does::Through(inside) => {
                    let mut made = now.clone();
                    made.iter_mut().for_each(|seen| seen.changed = false);
                    inside.lay(&mut made);
                    for (channel, made) in made.iter().enumerate().filter(|(_, made)| made.changed) {
                        now[channel].toward(channel, made, &much(channel));
                    }
                }
                Does::Apart(inside, ways) => {
                    let mut made = std::array::from_fn(|channel| Seen {
                        value: match holds(channel) {
                            Holds::Normal => normal(),
                            _ => now[channel].value.clone(),
                        },
                        covers: Some(0.0.into()),
                        changed: false,
                    });
                    inside.lay(&mut made);
                    for (channel, made) in made.iter().enumerate().filter(|(_, made)| made.changed) {
                        let covers = made.covers.as_ref().expect("it began with none");
                        now[channel].put(channel, &made.value, &(much(channel) * covers), ways[channel]);
                    }
                }
                Does::Filter(changes) => {
                    for (channel, change) in changes {
                        let given = [(BELOW.into(), now[*channel].value.clone())].into();
                        let made = Formula::filled(std::slice::from_ref(change), &given).remove(0);
                        now[*channel].filtered(*channel, made, &much(*channel));
                    }
                }
                Does::Warp(channels, by) => {
                    let near = |all: &[Formula], _| ground::moved(all, by);
                    for (channel, there) in around(now, channels, near) {
                        now[channel].toward(channel, &there, &much(channel));
                    }
                }
                Does::Blur(channels, size, sharpens) => {
                    let near = |all: &[Formula], smooth| ground::blurred(all, *size, smooth);
                    for (channel, mut there) in around(now, channels, near) {
                        if let Some(more) = sharpens {
                            there.value = held(channel, masks::sharper(&now[channel].value, &there.value, *more));
                            there.covers.clone_from(&now[channel].covers);
                        }
                        now[channel].toward(channel, &there, &much(channel));
                    }
                }
            }
        }
    }

    /// Whether something in it reads what is below at another place, for which that is there a second time.
    fn warps(&self) -> bool {
        self.0.iter().any(|layer| match &layer.does {
            Does::Warp(..) | Does::Blur(..) => true,
            Does::Through(inside) | Does::Apart(inside, _) => inside.warps(),
            Does::Fill(_) | Does::Strokes(..) | Does::Filter(_) => false,
        })
    }

    pub(super) fn formulas(&self) -> Vec<&Formula> {
        let mut all = vec![];
        for layer in &self.0 {
            all.push(&layer.much);
            match &layer.does {
                Does::Fill(coats) => all.extend(coats.iter().flat_map(|c| c.covers.iter().chain([&c.value]))),
                Does::Through(inside) | Does::Apart(inside, _) => all.extend(inside.formulas()),
                Does::Filter(changes) => all.extend(changes.iter().map(|(_, f)| f)),
                Does::Warp(_, by) => all.push(by),
                Does::Strokes(..) | Does::Blur(..) => {}
            }
        }
        all
    }
}

/// These channels as `near` reads them around each place. What lies there counts by how much of it does. It is told what has to stay smooth.
fn around(
    now: &[Seen; MANY],
    channels: &[usize],
    near: impl Fn(&[Formula], bool) -> Vec<Formula>,
) -> Vec<(usize, Seen)> {
    let one = |channel: &usize| {
        let seen = &now[*channel];
        // the height is seen by how it rises
        let smooth = matches!(holds(*channel), Holds::Height);
        let there = match &seen.covers {
            None => near(std::slice::from_ref(&seen.value), smooth),
            Some(covers) => near(&[&seen.value * covers, covers.clone()], smooth),
        };
        let value = match &there[..] {
            [value, covers] => value / covers.max(1e-6),
            all => all[0].clone(),
        };
        let seen = Seen {
            value: held(*channel, value),
            covers: there.get(1).cloned(),
            changed: true,
        };
        (*channel, seen)
    };
    channels.iter().map(one).collect()
}

impl Seen {
    /// Lays something over it.
    fn put(&mut self, channel: usize, value: &Formula, much: &Formula, way: &str) {
        self.changed = true;
        let holds = holds(channel);
        let below = &self.value;
        let mut value = value.clone();
        if holds == Holds::Tangent {
            // a way without a sign: the one of the two that is nearer
            let away = value.dot(below).is(Compare::Less, 0.0);
            value = away.choose(&-&value, &value).named(ValueKind::Vector);
        }
        let mix = |much: &Formula| match (way, holds) {
            ("detail", Holds::Normal) => below + (&value - normal()) * much,
            (_, Holds::Normal | Holds::Tangent) => mixed(below, &value, much),
            ("detail", _) => below + (&value - 0.5) * much,
            _ => {
                let made = blend(named(way), below, &value, much).expect("known when it was made");
                if below.size() == 1 { made.pick(0) } else { made }
            }
        };
        let made = match &self.covers {
            None => mix(much),
            Some(there) => {
                // over something with holes in it (W3C, Compositing and Blending): blended only where there is something to blend with
                let all = much + there * (1.0 - much);
                let (alone, both, left) = (much * (1.0 - there), much * there, there * (1.0 - much));
                let made = (&value * alone + mix(&1.0.into()) * both + below * left) / &all;
                self.covers = Some(all);
                made
            }
        };
        self.value = match holds {
            Holds::Tangent => {
                let any = made.length().is(Compare::Greater, 1e-9);
                any.choose(&ground::vector(made).unit(), &self.value)
                    .named(ValueKind::Vector)
            }
            _ => held(channel, made),
        };
    }

    /// Something made of it in its place, in part. Where there is nothing it stays nothing.
    fn filtered(&mut self, channel: usize, made: Formula, much: &Formula) {
        let covers = self.covers.take();
        self.put(channel, &held(channel, made), much, "normal");
        self.covers = covers;
    }

    /// Part of the way to what became of it.
    fn toward(&mut self, channel: usize, made: &Seen, much: &Formula) {
        match (&self.covers, &made.covers) {
            (Some(a), Some(b)) => {
                let covers = mixed(a, b, much);
                let value = (&self.value * (a * (1.0 - much)) + &made.value * (b * much)) / &covers;
                self.value = held(channel, value);
                self.covers = Some(covers);
                self.changed = true;
            }
            _ => self.put(channel, &made.value, much, "normal"),
        }
    }
}

/// As a channel can be: ways are as long as 1, light is not below 0, most numbers go from 0 to 1.
fn held(channel: usize, v: Formula) -> Formula {
    match holds(channel) {
        Holds::Color | Holds::Glow => color(v.max(0.0)),
        Holds::Share => clamped(&v),
        Holds::Height => v,
        Holds::Normal | Holds::Tangent => ground::vector(v).unit(),
    }
}

pub(super) const FILL: NodeCode = quick("paint_fill", |call| {
    let ways = ways(call, call.word("blend"))?;
    let mut coats = vec![];
    for (channel, id) in CHANNELS.into_iter().enumerate() {
        // the layer has an opacity of its own
        let setting = if id == "opacity" { "see_through" } else { id };
        let holds = holds(channel);
        let of = match wired(call, id) {
            Some(texture) => Texture::clone(&texture),
            None if !call.on(&format!("set_{id}")) => continue,
            None => Texture::plain(match holds {
                Holds::Share | Holds::Height => call.number(setting).into(),
                _ => Formula::vector(call.numbers(setting)),
            }),
        };
        let way = match ways[channel] {
            "auto" if of.bends && holds == Holds::Normal => "detail",
            "auto" => "normal",
            way => way,
        };
        let value = match holds {
            Holds::Color => of.color,
            Holds::Glow => of.glow,
            Holds::Share | Holds::Height => of.number.pick(0),
            Holds::Normal => ground::into_world(&of.normal),
            Holds::Tangent => ground::into_world(&of.tangent),
        };
        coats.push(Painted {
            channel,
            value,
            covers: of.covers,
            way,
        });
    }
    on_top(call, Does::Fill(coats))
});

/// What a coat gives each channel, wherever it is asked.
fn painted(strokes: &Strokes, coat: &Arc<Coat>, ways: &[&'static str; MANY]) -> Vec<Painted> {
    let from = [own(), ground::facing_own()];
    let all = strokes.channels().into_iter().filter_map(|c| {
        let (name, many) = orrastra_paint::CHANNELS[c];
        // what is painted on a mask is nothing here
        let channel = CHANNELS.iter().position(|id| *id == name)?;
        let how = RowMath::coat(coat.clone(), c as u32);
        let there = Formula::rows(how, &[&from[0], &from[1]], ValueKind::Several(4));
        let value = if many == 3 {
            color(Formula::join([0, 1, 2].map(|k| there.pick(k))))
        } else {
            there.pick(0)
        };
        Some(Painted {
            channel,
            value,
            covers: Some(there.pick(3)),
            way: if ways[channel] == "auto" {
                "normal"
            } else {
                ways[channel]
            },
        })
    });
    all.collect()
}

pub(super) const STROKES: NodeCode = quick("paint_strokes", |call| {
    let ways = ways(call, call.word("blend"))?;
    let strokes = Strokes::read(call.setting("strokes"), call.setting("on"), call.number("detail"))?;
    on_top(call, Does::Strokes(strokes, ways))
});

pub(super) const PATH: NodeCode = quick("paint_path", |call| {
    let map = |id: &str| match Value::read(call.word(id)) {
        Ok(Value::Map(all)) => Ok(all),
        _ => bail!("The setting {id} can't be read"),
    };
    let points = Value::read(call.word("points")).ok();
    let points = points
        .as_ref()
        .and_then(Value::list)
        .context("The points of the path can't be read")?;
    let points: Option<Vec<V3>> = points.iter().map(Value::numbers).collect();
    let path = Path {
        points: points.context("Each point of the path takes three numbers")?,
        closed: call.on("closed"),
        smooth: call.on("smooth"),
        radius: call.number("radius"),
        hardness: call.number("hardness"),
        flow: call.number("flow"),
        spacing: call.number("spacing"),
    };
    let mut channels = Map::default();
    for (id, many) in orrastra_paint::CHANNELS {
        if call.on(&format!("set_{id}")) {
            let setting = if id == "opacity" { "see_through" } else { id };
            let value = if many == 3 {
                call.numbers::<3>(setting).into()
            } else {
                call.number(setting).into()
            };
            channels.set(id, value);
        }
    }
    let mut more = map("more")?;
    more.set("channels", Value::Map(channels));
    more.set("tip", call.word("tip").into());
    let strokes = Strokes::along(&path, &more, call.number("detail"))?;
    on_top(call, Does::Strokes(strokes, [way("normal")?; MANY]))
});

pub(super) const FOLDER: NodeCode = quick("paint_folder", |call| {
    let inside = wired_layers(call, "inside");
    let way = call.word("blend");
    let ways = ways(call, if way == "pass through" { "auto" } else { way })?;
    on_top(
        call,
        match way {
            "pass through" => Does::Through(inside),
            _ => Does::Apart(inside, ways.map(|way| if way == "auto" { "normal" } else { way })),
        },
    )
});

pub(super) const FILTER: NodeCode = quick("paint_filter", |call| {
    let on = |channel: &usize| call.on(&format!("on_{}", CHANNELS[*channel]));
    let chosen = (0..MANY).filter(on);
    let below = |channel| {
        let kind = match holds(channel) {
            Holds::Share | Holds::Height => ValueKind::Number,
            Holds::Color | Holds::Glow => ValueKind::Color,
            Holds::Normal | Holds::Tangent => ValueKind::Vector,
        };
        Formula::attribute(BELOW, kind, [0.0; 3])
    };
    let is_color = |channel: &usize| matches!(holds(*channel), Holds::Color | Holds::Glow);
    let does = match call.word("filter") {
        "levels" => Does::Filter(chosen.map(|c| (c, levels(call, &below(c)))).collect()),
        "hue" => Does::Filter(chosen.filter(is_color).map(|c| (c, turned(call, &below(c)))).collect()),
        "warp" => Does::Warp(chosen.collect(), masks::push(call)),
        other => {
            let more = (other == "sharpen").then(|| call.number("amount"));
            Does::Blur(chosen.collect(), call.number("size").max(1e-6), more)
        }
    };
    on_top(call, does)
});

/// How each channel is blended, by the setting for all and the one that names some.
fn ways(call: &Call, usual: &str) -> Result<[&'static str; MANY]> {
    let mut all = [way(usual)?; MANY];
    for (channel, value) in by_channel(call, "blends")? {
        all[channel] = way(value.text().unwrap_or_default())?;
    }
    Ok(all)
}

fn way(name: &str) -> Result<&'static str> {
    let found = WAYS.into_iter().find(|way| *way == name);
    found.with_context(|| format!("there is no way to blend called {name}"))
}

fn opacities(call: &Call) -> Result<[f64; MANY]> {
    let mut all = [1.0; MANY];
    for (channel, value) in by_channel(call, "opacities")? {
        let share = value.number().filter(|x| (0.0..=1.0).contains(x));
        all[channel] = share.context("The opacity of a channel is a number from 0 to 1")?;
    }
    Ok(all)
}

/// What a setting names for some channels, as {"albedo": ...}.
fn by_channel(call: &Call, setting: &str) -> Result<Vec<(usize, Value)>> {
    let text = call.word(setting).trim();
    if text.is_empty() {
        return Ok(vec![]);
    }
    let Ok(Value::Map(all)) = Value::read(text) else {
        bail!("What is set for single channels can't be read: {text}");
    };
    let one = |(id, value): (&_, &Value)| {
        let id: &str = id;
        let channel = CHANNELS.iter().position(|c| *c == id);
        let channel = channel.with_context(|| format!("Paint has no channel called {id}"))?;
        Ok((channel, value.clone()))
    };
    all.iter().map(|(id, value)| one((&**id, value))).collect()
}

fn wired_layers(call: &Call, input: &str) -> Layers {
    let found = call.all(input).find_map(|data| match data {
        Data::Layers(layers) => Some(Layers::clone(layers)),
        _ => None,
    });
    found.unwrap_or_default()
}

fn shows(call: &Call) -> bool {
    call.on("enabled") && call.number("opacity") > 0.0
}

/// This layer over those that come in.
fn on_top(call: &Call, does: Does) -> Result<Vec<Data>> {
    let mut all = wired_layers(call, "layers");
    if shows(call) {
        let opacity = call.number("opacity");
        let mask = masks::before(call);
        let layer = Layer {
            much: mask.map_or_else(|| opacity.into(), |mask| mask * opacity),
            each: opacities(call)?,
            does,
        };
        all.0.push(layer);
    }
    all.formulas().into_iter().try_for_each(Formula::check)?;
    if all.warps() {
        let any = CHANNELS.map(|channel| Formula::attribute(channel, ValueKind::Vector, [0.0; 3]));
        // what strokes leave counts too, though nobody knows it yet
        let coat = Arc::new(Coat::new([0; Coat::HEAD], Words::default()));
        let laid = all.on_surface(&mut |_| Ok(coat.clone()), &[])?;
        let made: Vec<Formula> = laid.over(&any).into_iter().flatten().collect();
        masks::short_enough(&made)?;
    }
    Ok(vec![Data::Layers(all.into())])
}

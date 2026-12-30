// SPDX-License-Identifier: GPL-3.0-or-later
//! Point Code: small code that runs on every point, as in the old app.
//!
//! ```text
//! @v += curl(@P / 0.5, time, 1) * 3 * dt
//! if @age > 1: @Cd = vec(1, 0.2, 0)
//! ```
//!
//! `@name` is an attribute, which is made when it gets a value; a plain name is kept for the lines after it; `$a` is one of the
//! node's inputs. It becomes formulas, so it runs wherever they do.

use std::collections::{HashMap, HashSet};
use std::f64::consts::{E, PI, TAU};
use std::ops::Range;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::{Compare, Formula, Math, MathTwo, RowMath, ValueKind};

use super::reader::{Piece, Pieces, Step, Sum, Target, Test, code};

/// The most letters.
const LONGEST: usize = 20_000;

/// Code that was read and has no mistakes in its grammar.
pub struct PointCode {
    steps: Vec<Step>,
    pieces: Pieces,
}

/// What the code can read, and what it makes.
pub struct Given<'a> {
    /// How many numbers an attribute has that is there; None without it.
    pub size: &'a dyn Fn(&str) -> Option<usize>,
    /// The inputs, by name.
    pub inputs: &'a [(&'a str, Formula)],
    /// `time`, `frame` and `dt`, where the code may ask for them.
    pub time: Option<[f64; 3]>,
}

/// What the code leaves behind.
pub struct Made {
    /// The attributes it gives a value, in the order it does so first.
    pub attributes: Vec<(String, Formula)>,
    /// The plain names.
    pub names: HashMap<String, Formula>,
}

/// Attributes that can be read before anything made them.
const THERE: [(&str, [f32; 3], ValueKind); 7] = [
    ("v", [0.0; 3], ValueKind::Vector),
    ("glow", [0.0; 3], ValueKind::Vector),
    ("N", [0.0; 3], ValueKind::Vector),
    ("age", [0.0; 3], ValueKind::Number),
    ("life", [0.0; 3], ValueKind::Number),
    ("id", [0.0; 3], ValueKind::Number),
    ("Cd", [0.8; 3], ValueKind::Vector),
];

/// A function: its name, how many values it takes, the fewest and the most.
const FUNCTIONS: [(&str, usize, usize); 39] = [
    ("abs", 1, 1),
    ("acos", 1, 1),
    ("asin", 1, 1),
    ("atan", 1, 1),
    ("atan2", 2, 2),
    ("ceil", 1, 1),
    ("clamp", 3, 3),
    ("cos", 1, 1),
    ("cross", 2, 2),
    ("curl", 1, 4),
    ("distance", 2, 2),
    ("dot", 2, 2),
    ("exp", 1, 1),
    ("fbm", 1, 4),
    ("fit", 5, 5),
    ("floor", 1, 1),
    ("fract", 1, 1),
    ("length", 1, 1),
    ("log", 1, 1),
    ("max", 2, 2),
    ("min", 2, 2),
    ("mix", 3, 3),
    ("mod", 2, 2),
    ("noise", 1, 3),
    ("noise3", 1, 3),
    ("normalize", 1, 1),
    ("pow", 2, 2),
    ("rand", 1, 2),
    ("rand3", 1, 2),
    ("rotate", 3, 3),
    ("round", 1, 1),
    ("sign", 1, 1),
    ("sin", 1, 1),
    ("smoothstep", 3, 3),
    ("sqrt", 1, 1),
    ("step", 2, 2),
    ("tan", 1, 1),
    ("temperature", 1, 1),
    ("vec", 1, 4),
];
/// Written like a function, but a word of its own in most languages.
const WHERE: (&str, usize, usize) = ("where", 3, 3);
/// Names that stand for something and can't be given another value.
const FIXED: [&str; 8] = ["time", "frame", "dt", "index", "count", "pi", "tau", "e"];

fn function(name: &str) -> Option<&'static (&'static str, usize, usize)> {
    FUNCTIONS.iter().chain([&WHERE]).find(|f| f.0 == name)
}

impl PointCode {
    /// Fails with what is wrong in it, and in which line.
    pub fn read(text: &str) -> Result<PointCode> {
        ensure!(
            text.chars().count() <= LONGEST,
            "the code has more than {LONGEST} letters"
        );
        let (steps, pieces) = code(text)?;
        let read = PointCode { steps, pieces };
        read.known(&read.steps, false, &mut HashSet::new())?;
        Ok(read)
    }

    /// Looks for names that nothing stands for. `set` are the plain names that have a value by now.
    fn known<'a>(&'a self, steps: &'a [Step], inside: bool, set: &mut HashSet<&'a str>) -> Result<()> {
        for step in steps {
            match step {
                Step::Set {
                    what,
                    part,
                    with,
                    value,
                    line,
                } => {
                    self.pieces[value.clone()]
                        .iter()
                        .try_for_each(|p| piece_known(p, set))?;
                    if let Some(part) = part.as_ref().filter(|p| component(p).is_none()) {
                        bail!("line {line}: .{part} is not a part of it (x y z w or r g b a)");
                    }
                    let Target::Name(name) = what else { continue };
                    ensure!(
                        !FIXED.contains(&&**name) && function(name).is_none(),
                        "line {line}: {name:?} can't be changed"
                    );
                    ensure!(
                        set.contains(&**name) || !inside && part.is_none() && with.is_none(),
                        "line {line}: give {name:?} a value first"
                    );
                    set.insert(name);
                }
                Step::If { test, yes, no } => {
                    self.pieces[test.clone()].iter().try_for_each(|p| piece_known(p, set))?;
                    self.known(yes, true, set)?;
                    self.known(no, true, set)?;
                }
            }
        }
        Ok(())
    }

    /// What it makes of what is there. Fails when numbers don't fit each other.
    pub fn formulas(&self, given: &Given) -> Result<Made> {
        let mut runner = Runner {
            pieces: &self.pieces,
            given,
            now: HashMap::new(),
            read: HashSet::new(),
            order: vec![],
        };
        runner.steps(&self.steps, None)?;
        let mut made = Made {
            attributes: vec![],
            names: HashMap::new(),
        };
        for what in runner.order {
            let formula = runner.now[what].clone();
            formula.check()?;
            match what {
                Target::Attribute(name) => made.attributes.push((name.clone(), formula)),
                Target::Name(name) => {
                    made.names.insert(name.clone(), formula);
                }
            }
        }
        Ok(made)
    }
}

fn piece_known((piece, line): &(Piece, u32), set: &HashSet<&str>) -> Result<()> {
    match piece {
        Piece::Name(name) => ensure!(
            set.contains(&**name) || FIXED.contains(&&**name),
            "line {line}: {name:?} has no value yet{}",
            if function(name).is_some() {
                String::new()
            } else {
                format!("; for the attribute write @{name}")
            }
        ),
        Piece::Call(name, parts) => {
            let Some((_, least, most)) = function(name) else {
                let all = FUNCTIONS.map(|f| f.0).join(", ");
                bail!("line {line}: there is no function {name:?}; there are {all}, where");
            };
            ensure!(
                (*least..=*most).contains(&parts.len()),
                "line {line}: {name} takes {}",
                if least == most {
                    format!("{least} values")
                } else {
                    format!("{least} to {most} values")
                }
            );
        }
        Piece::Component(_, name) => ensure!(
            component(name).is_some(),
            "line {line}: .{name} is not a part of it (x y z w or r g b a)"
        ),
        Piece::Two(Sum::DivideDown, ..) => bail!("line {line}: use + - * / ** %"),
        Piece::Text(_) => bail!("line {line}: only numbers can be written here"),
        Piece::Real(x) => ensure!(x.is_finite(), "line {line}: the number is too big"),
        _ => {}
    }
    Ok(())
}

fn component(name: &str) -> Option<usize> {
    let [letter] = name.as_bytes() else { return None };
    let find = |all: &[u8]| all.iter().position(|x| x == letter);
    find(b"xyzw").or_else(|| find(b"rgba"))
}

struct Runner<'a> {
    pieces: &'a Pieces,
    given: &'a Given<'a>,
    /// What each name and attribute holds by now, once it got a value.
    now: HashMap<&'a Target, Formula>,
    /// The attributes that were read before they got a value.
    read: HashSet<&'a str>,
    /// What got a value, in that order.
    order: Vec<&'a Target>,
}

impl<'a> Runner<'a> {
    /// `only`: where an if holds.
    fn steps(&mut self, steps: &'a [Step], only: Option<&Formula>) -> Result<()> {
        for step in steps {
            match step {
                Step::Set {
                    what,
                    part,
                    with,
                    value,
                    line,
                } => self
                    .set(what, part.as_deref(), *with, value.clone(), only)
                    .map_err(|e| on_line(*line, e))?,
                Step::If { test, yes, no } => {
                    let line = self.pieces[test.end - 1].1;
                    let test = self.value(test.clone())?;
                    one(&test, "a condition").map_err(|e| on_line(line, e))?;
                    let and = |test: Formula| match only {
                        Some(only) => only.is(Compare::And, test),
                        None => test,
                    };
                    self.steps(yes, Some(&and(test.clone())))?;
                    self.steps(no, Some(&and(test.is(Compare::Equal, 0.0))))?;
                }
            }
        }
        Ok(())
    }

    fn set(
        &mut self,
        what: &'a Target,
        part: Option<&str>,
        with: Option<Sum>,
        value: Range<usize>,
        only: Option<&Formula>,
    ) -> Result<()> {
        let mut new = self.value(value)?;
        let part = part.and_then(component);
        let had = match what {
            _ if with.is_some() || part.is_some() => Some(self.held(what)?),
            Target::Name(_) => self.now.get(what).cloned(),
            Target::Attribute(name) => match self.now.get(what) {
                Some(now) => Some(now.clone()),
                // the kind it always has, though nothing made it
                None if self.read.contains(&**name) => Some(self.attribute(name)?),
                None => self.there(name).or_else(|| {
                    let known = THERE.iter().find(|(known, ..)| *known == *name);
                    known.map(|(_, _, kind)| Formula::fixed(&[], *kind))
                }),
            },
        };
        if let Some(sum) = with {
            let had = had.as_ref().expect("asked for above");
            let had = part.map_or(Ok(had.clone()), |i| part_of(had, i))?;
            same(&[&had, &new])?;
            new = sum_of(sum, &had, &new);
        }
        if let (Some(i), Some(had)) = (part, &had) {
            ensure!(i < had.size(), "it has only {}", numbers(had.size()));
            one(&new, "a part of it")?;
            let mut all: Vec<Formula> = (0..had.size()).map(|k| had.pick(k)).collect();
            all[i] = new;
            new = Formula::together(&all);
        }
        let size = had.as_ref().map_or(new.size(), Formula::size);
        ensure!(
            new.size() == 1 || new.size() == size,
            "it has {}, this value has {}",
            numbers(size),
            numbers(new.size())
        );
        new = new.sized(size);
        if let Some(only) = only {
            let had = had.unwrap_or_else(|| Formula::number(0.0).sized(size));
            new = only.choose(&new, &had);
        }
        if self.now.insert(what, plain(&new)).is_none() {
            self.order.push(what);
        }
        Ok(())
    }

    /// An attribute that is in the geometry.
    fn there(&self, name: &str) -> Option<Formula> {
        let kind = match (self.given.size)(name)? {
            1 => ValueKind::Number,
            3 => ValueKind::Vector,
            many => ValueKind::Several(many),
        };
        Some(Formula::attribute(name, kind, [0.0; 3]))
    }

    /// What a name or an attribute holds now.
    fn held(&mut self, what: &'a Target) -> Result<Formula> {
        if let Some(now) = self.now.get(what) {
            return Ok(now.clone());
        }
        let Target::Attribute(name) = what else {
            bail!("it has no value yet");
        };
        self.attribute(name)
    }

    fn attribute(&mut self, name: &'a str) -> Result<Formula> {
        self.read.insert(name);
        if let Some(there) = self.there(name) {
            return Ok(there);
        }
        let known = THERE.iter().find(|(known, ..)| *known == name);
        let (_, without, kind) = known.ok_or_else(|| anyhow!("the points have no attribute @{name}"))?;
        Ok(Formula::attribute(name, *kind, *without))
    }

    /// The last piece of an expression, by all that come before it.
    fn value(&mut self, range: Range<usize>) -> Result<Formula> {
        let mut made: Vec<Formula> = Vec::with_capacity(range.len());
        let pieces = self.pieces;
        for (piece, line) in &pieces[range.clone()] {
            let got = |i: &usize| &made[*i - range.start];
            let new = self.piece(piece, &got).map_err(|e| on_line(*line, e))?;
            made.push(new);
        }
        Ok(made.pop().expect("an expression has a piece"))
    }

    fn piece<'b>(&mut self, piece: &'a Piece, got: &dyn Fn(&usize) -> &'b Formula) -> Result<Formula> {
        Ok(match piece {
            Piece::Whole(x) => Formula::number(*x as f64),
            Piece::Real(x) => Formula::number(*x),
            Piece::Yes(x) => Formula::number(f64::from(u8::from(*x))),
            Piece::Name(name) => match (&**name, self.given.time) {
                ("pi", _) => Formula::number(PI),
                ("tau", _) => Formula::number(TAU),
                ("e", _) => Formula::number(E),
                ("index", _) => plain(&Formula::row()),
                ("count", _) => plain(&Formula::count()),
                ("time" | "frame" | "dt", None) => bail!("{name:?} can't be used here"),
                ("time", Some([time, _, _])) => Formula::number(time),
                ("frame", Some([_, frame, _])) => Formula::number(frame),
                ("dt", Some([_, _, step])) => Formula::number(step),
                _ => self.now[&Target::Name(name.clone())].clone(),
            },
            Piece::Attribute(name) => match self.now.get(&Target::Attribute(name.clone())) {
                Some(now) => now.clone(),
                None => self.attribute(name)?,
            },
            Piece::Input(name) => {
                let found = self.given.inputs.iter().find(|(known, _)| known == name);
                let (_, value) = found.ok_or_else(|| anyhow!("there is no ${name} here"))?;
                plain(value)
            }
            Piece::Call(name, parts) => {
                let parts: Vec<&Formula> = parts.iter().map(got).collect();
                call(name, &parts)?
            }
            Piece::Component(of, name) => part_of(got(of), component(name).expect("it was looked at when read"))?,
            Piece::Negate(a) => -got(a),
            Piece::Same(a) => got(a).clone(),
            Piece::Not(a) => {
                one(got(a), "what \"not\" turns round")?;
                got(a).is(Compare::Equal, 0.0)
            }
            Piece::Two(sum, a, b) => {
                let small = match &self.pieces[*b].0 {
                    Piece::Whole(x) => Some(*x as f64),
                    Piece::Real(x) => Some(*x),
                    _ => None,
                };
                let (a, b) = (got(a), got(b));
                match (sum, small) {
                    // as products they also take numbers below 0
                    (Sum::Power, Some(2.0)) => a * a,
                    (Sum::Power, Some(3.0)) => &(a * a) * a,
                    (Sum::Power, Some(4.0)) => {
                        let square = a * a;
                        &square * &square
                    }
                    _ => {
                        same(&[a, b])?;
                        sum_of(*sum, a, b)
                    }
                }
            }
            Piece::All(all) | Piece::Any(all) => {
                let how = if matches!(piece, Piece::All(_)) {
                    Compare::And
                } else {
                    Compare::Or
                };
                all.iter().try_for_each(|x| one(got(x), "a condition"))?;
                let first = got(&all[0]).clone();
                all[1..].iter().fold(first, |sum, x| sum.is(how, got(x)))
            }
            Piece::Compare(tests, all) => {
                all.iter().try_for_each(|x| one(got(x), "what is compared"))?;
                let pairs = tests.iter().zip(all.iter().zip(&all[1..]));
                let all = pairs.map(|(test, (a, b))| got(a).is(how_of(*test), got(b)));
                all.reduce(|a, b| a.is(Compare::And, b)).expect("there is a test")
            }
            Piece::Choose([test, yes, no]) => choose(got(test), got(yes), got(no))?,
            Piece::Text(_) => bail!("only numbers can be written here"),
        })
    }
}

fn on_line(line: u32, e: anyhow::Error) -> anyhow::Error {
    anyhow!("line {line}: {e}")
}

/// Without a meaning, so that a yes is a 1.
fn plain(f: &Formula) -> Formula {
    let kind = match f.size() {
        1 => ValueKind::Number,
        3 => ValueKind::Vector,
        many => ValueKind::Several(many),
    };
    f.named(kind)
}

fn numbers(many: usize) -> String {
    match many {
        1 => "1 number".into(),
        _ => format!("{many} numbers"),
    }
}

fn one(f: &Formula, what: &str) -> Result<()> {
    ensure!(f.size() == 1, "{what} must be 1 number, this has {}", f.size());
    Ok(())
}

fn three(f: &Formula, what: &str) -> Result<()> {
    ensure!(f.size() == 3, "{what} must have 3 numbers, this has {}", f.size());
    Ok(())
}

/// Each has as many numbers as the others, or one that counts for all.
fn same(all: &[&Formula]) -> Result<()> {
    let most = all.iter().map(|f| f.size()).max().unwrap_or(1);
    let sizes = || all.iter().map(|f| f.size().to_string()).collect::<Vec<_>>();
    ensure!(
        all.iter().all(|f| [1, most].contains(&f.size())),
        "these have different sizes: {}",
        sizes().join(" and ")
    );
    Ok(())
}

fn part_of(f: &Formula, i: usize) -> Result<Formula> {
    ensure!(i < f.size(), "it has only {}", numbers(f.size()));
    Ok(f.pick(i))
}

fn choose(test: &Formula, yes: &Formula, no: &Formula) -> Result<Formula> {
    one(test, "a condition")?;
    same(&[yes, no])?;
    Ok(test.choose(yes, no))
}

fn how_of(test: Test) -> Compare {
    match test {
        Test::Less => Compare::Less,
        Test::LessEqual => Compare::LessEqual,
        Test::Greater => Compare::Greater,
        Test::GreaterEqual => Compare::GreaterEqual,
        Test::Equal => Compare::Equal,
        Test::NotEqual => Compare::NotEqual,
    }
}

fn sum_of(sum: Sum, a: &Formula, b: &Formula) -> Formula {
    match sum {
        Sum::Add => a + b,
        Sum::Subtract => a - b,
        Sum::Multiply => a * b,
        Sum::Divide | Sum::DivideDown => a / b,
        Sum::Modulo => a.with(MathTwo::Modulo, b),
        Sum::Power => a.with(MathTwo::Power, b),
    }
}

fn call(name: &str, all: &[&Formula]) -> Result<Formula> {
    let math = match name {
        "sin" => Some(Math::Sine),
        "cos" => Some(Math::Cosine),
        "tan" => Some(Math::Tangent),
        "asin" => Some(Math::Arcsine),
        "acos" => Some(Math::Arccosine),
        "atan" => Some(Math::Arctangent),
        "exp" => Some(Math::Exponent),
        "log" => Some(Math::Logarithm),
        "sqrt" => Some(Math::Root),
        "abs" => Some(Math::Absolute),
        "floor" => Some(Math::Floor),
        "ceil" => Some(Math::Ceil),
        "round" => Some(Math::Round),
        "fract" => Some(Math::Fraction),
        "sign" => Some(Math::Sign),
        _ => None,
    };
    if let Some(math) = math {
        return Ok(all[0].math(math));
    }
    let share = |x: &Formula, a: &Formula, b: &Formula| (&(x - a) / &(b - a)).max(0.0).min(1.0);
    let or = |i: usize, else_: f64| all.get(i).map_or_else(|| Formula::number(else_), |f| (*f).clone());
    match name {
        // the first is any place, what follows are numbers
        "noise" | "noise3" | "fbm" | "curl" | "rand" | "rand3" => {
            for (i, x) in all.iter().enumerate().skip(1) {
                one(x, &format!("value {} of {name}", i + 1))?;
            }
        }
        "vec" | "rotate" | "cross" | "temperature" | "where" => {}
        _ => same(all)?,
    }
    let noise = |octaves: Formula, seed: Formula| {
        ensure!(all[0].size() <= 3, "{name} works in up to 3 directions");
        let place = |i| if i < all[0].size() { all[0].pick(i) } else { 0.0.into() };
        let [x, y, z] = [0, 1, 2].map(place);
        let (how, kind) = match name {
            "curl" => (RowMath::PointCurl, ValueKind::Vector),
            _ => (RowMath::PointNoise, ValueKind::Number),
        };
        Ok::<Formula, anyhow::Error>(Formula::rows(how, &[&or(1, 0.0), &octaves, &seed, &x, &y, &z], kind))
    };
    let random = |k| Formula::rows(RowMath::PointRandom(k), &[&or(1, 0.0), all[0]], ValueKind::Number);
    Ok(match (name, all) {
        ("atan2", [a, b]) => a.with(MathTwo::Arctangent, *b),
        ("pow", [a, b]) => a.with(MathTwo::Power, *b),
        ("min", [a, b]) => a.min(*b),
        ("max", [a, b]) => a.max(*b),
        ("mod", [a, b]) => a.with(MathTwo::Modulo, *b),
        ("step", [edge, x]) => {
            let size = edge.size().max(x.size());
            let part = |i| {
                x.sized(size)
                    .pick(i)
                    .is(Compare::GreaterEqual, edge.sized(size).pick(i))
            };
            Formula::together(&(0..size).map(part).collect::<Vec<_>>())
        }
        ("clamp", [x, a, b]) => x.max(*a).min(*b),
        ("mix", [a, b, t]) => *a + &(&(*b - *a) * *t),
        ("smoothstep", [a, b, x]) => {
            let t = share(x, a, b);
            &(&t * &t) * &(&Formula::number(3.0) - &(&t * 2.0))
        }
        ("fit", [x, a, b, c, d]) => *c + &(&(*d - *c) * &share(x, a, b)),
        ("length", [a]) => a.length(),
        ("dot", [a, b]) => a.dot(b),
        ("distance", [a, b]) => (*a - *b).length(),
        ("normalize", [a]) => a.unit(),
        ("cross", [a, b]) => {
            three(a, "the first value of cross")?;
            three(b, "the second value of cross")?;
            a.cross(b)
        }
        ("vec", [a]) if a.size() > 1 => (*a).clone(),
        ("vec", [a]) => a.sized(3),
        ("vec", _) => {
            let size: usize = all.iter().map(|f| f.size()).sum();
            ensure!(size <= 4, "a vector has at most 4 numbers; these are {size}");
            Formula::together(&all.iter().map(|f| (*f).clone()).collect::<Vec<_>>())
        }
        ("where", [test, yes, no]) => choose(test, yes, no)?,
        ("temperature", [kelvin]) => {
            one(kelvin, "a temperature")?;
            Formula::rows(RowMath::Heat, &[kelvin], ValueKind::Vector)
        }
        ("rotate", [v, axis, degrees]) => {
            three(v, "what is turned")?;
            three(axis, "the axis")?;
            one(degrees, "the angle")?;
            let (axis, angle) = (axis.unit(), *degrees * (PI / 180.0));
            let (cos, sin) = (angle.math(Math::Cosine), angle.math(Math::Sine));
            let along = &axis * &(&axis.dot(v) * &(&Formula::number(1.0) - &cos));
            &(&(*v * &cos) + &(&axis.cross(v) * &sin)) + &along
        }
        ("rand", _) => random(0),
        ("rand3", _) => Formula::join([0, 1, 2].map(random)),
        ("noise", _) => noise(1.0.into(), or(2, 0.0))?,
        ("noise3", _) => {
            let part = |k: f64| noise(1.0.into(), &or(2, 0.0) + k);
            Formula::join([part(0.0)?, part(101.0)?, part(202.0)?])
        }
        ("fbm", _) => noise(or(2, 3.0), or(3, 0.0))?,
        ("curl", _) => noise(or(2, 1.0), or(3, 0.0))?,
        _ => bail!("there is no function {name:?}"),
    })
}

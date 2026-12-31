// SPDX-License-Identifier: GPL-3.0-or-later
use std::cmp::Ordering;
use std::f64::consts::{E, PI};

use anyhow::{Result, anyhow, bail, ensure};

use super::reader::{Piece, Pieces, Sum, Test, expression};
use super::words::BIGGEST;
use crate::Time;

/// The most letters of one.
const LONGEST: usize = 2000;
/// Of pieces inside pieces.
const DEEPEST: u32 = 60;

/// A sum that gives the number of a setting at any moment, such as `sin(T * 2) + ch("ball.radius")`. Python's rules for numbers
/// hold: whole numbers stay whole, 7 // 2 is 3, and round goes to the even one.
#[derive(Debug)]
pub struct Expression {
    pieces: Pieces,
}

/// What a piece gives. Yes and no count as 1 and 0.
#[derive(Clone, Debug, PartialEq)]
enum Given {
    Whole(i128),
    Real(f64),
    Yes(bool),
    Text(String),
}

/// All that an expression can look at.
struct Around<'a> {
    time: Time,
    value: f64,
    pass: f64,
    other: &'a mut dyn FnMut(&str) -> Result<f64>,
}

impl Expression {
    /// Fails with what is wrong in it.
    pub fn read(text: &str) -> Result<Expression> {
        ensure!(!text.trim().is_empty(), "the expression is empty");
        ensure!(
            text.chars().count() <= LONGEST,
            "an expression has at most {LONGEST} letters"
        );
        let pieces = expression(text)?;
        let mut deep = vec![0; pieces.len()];
        for (i, (piece, _)) in pieces.iter().enumerate() {
            let parts: &[usize] = match piece {
                Piece::Name(name) => {
                    ensure!(
                        NAMES.contains(&&**name),
                        "there is no {name:?}; use F (frame), T (seconds), FPS, value, I (pass), pi, e, \
                         ch(\"node.setting\") or a function: {}",
                        FUNCTIONS.map(|f| f.0).join(", ")
                    );
                    &[]
                }
                Piece::Call(name, parts) if *name == "ch" => {
                    ensure!(
                        parts.len() == 1 && matches!(pieces[parts[0]].0, Piece::Text(_)),
                        "ch takes one setting in quotes, like ch(\"box.size.x\")"
                    );
                    &[]
                }
                Piece::Call(name, parts) => {
                    let known = FUNCTIONS.iter().find(|f| *f.0 == **name);
                    let Some((_, least, most)) = known else {
                        bail!(
                            "there is no function {name:?}; there are ch, {}",
                            FUNCTIONS.map(|f| f.0).join(", ")
                        );
                    };
                    ensure!(
                        (*least..=*most).contains(&parts.len()),
                        "{name} takes {}",
                        match (least, most) {
                            (1, 1) => "1 number".to_string(),
                            (_, &usize::MAX) => format!("at least {least} numbers"),
                            (a, b) if a == b => format!("{a} numbers"),
                            _ => format!("{least} or {most} numbers"),
                        }
                    );
                    parts
                }
                Piece::Attribute(name) => bail!("@{name} is for Point Code"),
                Piece::Input(name) => bail!("${name} is for Point Code"),
                Piece::Component(_, name) => bail!(".{name} can't be used here"),
                Piece::Negate(a) | Piece::Same(a) | Piece::Not(a) => &[*a],
                Piece::Two(_, a, b) => &[*a, *b],
                Piece::All(all) | Piece::Any(all) | Piece::Compare(_, all) => all,
                Piece::Choose(all) => all,
                Piece::Whole(_) | Piece::Real(_) | Piece::Yes(_) | Piece::Text(_) => &[],
            };
            deep[i] = parts.iter().map(|p| deep[*p] + 1).max().unwrap_or(0);
            ensure!(deep[i] <= DEEPEST, "too much stands inside each other");
        }
        Ok(Expression { pieces })
    }

    /// Its number at a moment. `value` is what the setting has without it, `pass` which time a zone goes round, and `other` finds
    /// what a setting named in `ch("...")` is then.
    pub fn at(&self, time: Time, value: f64, pass: f64, other: &mut dyn FnMut(&str) -> Result<f64>) -> Result<f64> {
        let mut around = Around {
            time,
            value,
            pass,
            other,
        };
        let made = self.piece(self.pieces.len() - 1, &mut around)?.real()?;
        ensure!(made.is_finite(), "it gives no number that can be used");
        Ok(made)
    }

    /// The settings it reads, as `ch("...")` names them.
    pub fn looks_at(&self) -> impl Iterator<Item = &str> {
        self.pieces.iter().filter_map(|(piece, _)| match piece {
            Piece::Call(name, parts) if name == "ch" => match &self.pieces[parts[0]].0 {
                Piece::Text(name) => Some(&**name),
                _ => None,
            },
            _ => None,
        })
    }

    /// Whether it gives something else at another time by itself. What the settings do that it looks at is not counted.
    pub fn moves(&self) -> bool {
        let timed = |piece: &Piece| matches!(piece, Piece::Name(name) if name == "F" || name == "T");
        self.pieces.iter().any(|(piece, _)| timed(piece))
    }

    fn piece(&self, i: usize, around: &mut Around) -> Result<Given> {
        Ok(match &self.pieces[i].0 {
            Piece::Whole(x) => Given::Whole(*x),
            Piece::Real(x) => Given::Real(*x),
            Piece::Yes(x) => Given::Yes(*x),
            Piece::Text(x) => Given::Text(x.clone()),
            Piece::Name(name) => Given::Real(match &**name {
                "F" => around.time.frame,
                "T" => around.time.seconds(),
                "FPS" => around.time.fps,
                "value" => around.value,
                "I" => around.pass,
                "pi" => PI,
                _ => E,
            }),
            Piece::Call(name, parts) if name == "ch" => match &self.pieces[parts[0]].0 {
                Piece::Text(name) => Given::Real((around.other)(name)?),
                _ => bail!("ch takes one setting in quotes"),
            },
            Piece::Call(name, parts) => {
                let parts = parts.iter().map(|p| self.piece(*p, around));
                call(name, &parts.collect::<Result<Vec<Given>>>()?)?
            }
            Piece::Negate(a) => match self.piece(*a, around)?.number()? {
                Given::Whole(x) => Given::Whole(-x),
                x => Given::Real(-x.real()?),
            },
            Piece::Same(a) => self.piece(*a, around)?.number()?,
            Piece::Not(a) => Given::Yes(!self.piece(*a, around)?.holds()),
            Piece::Two(sum, a, b) => {
                let (a, b) = (self.piece(*a, around)?, self.piece(*b, around)?);
                two(*sum, a, b, true)?
            }
            // all of them are worked out, so one that fails is always told
            Piece::All(all) => Given::Yes(self.holding(all, around)?.into_iter().all(|x| x)),
            Piece::Any(all) => Given::Yes(self.holding(all, around)?.into_iter().any(|x| x)),
            Piece::Compare(tests, all) => {
                let mut left = self.piece(all[0], around)?;
                for (test, right) in tests.iter().zip(&all[1..]) {
                    let right = self.piece(*right, around)?;
                    if !compare(*test, &left, &right)? {
                        return Ok(Given::Yes(false));
                    }
                    left = right;
                }
                Given::Yes(true)
            }
            Piece::Choose([test, yes, no]) => {
                let which = if self.piece(*test, around)?.holds() { yes } else { no };
                self.piece(*which, around)?
            }
            Piece::Attribute(_) | Piece::Input(_) | Piece::Component(..) => bail!("it is for Point Code"),
        })
    }

    fn holding(&self, all: &[usize], around: &mut Around) -> Result<Vec<bool>> {
        all.iter().map(|p| Ok(self.piece(*p, around)?.holds())).collect()
    }
}

const NAMES: [&str; 7] = ["F", "T", "FPS", "value", "I", "pi", "e"];

/// Each with how many numbers it takes, the fewest and the most.
const FUNCTIONS: [(&str, usize, usize); 26] = [
    ("abs", 1, 1),
    ("acos", 1, 1),
    ("asin", 1, 1),
    ("atan", 1, 1),
    ("atan2", 2, 2),
    ("ceil", 1, 1),
    ("clamp", 3, 3),
    ("cos", 1, 1),
    ("degrees", 1, 1),
    ("exp", 1, 1),
    ("fit", 5, 5),
    ("floor", 1, 1),
    ("lerp", 3, 3),
    ("log", 1, 2),
    ("max", 2, usize::MAX),
    ("min", 2, usize::MAX),
    ("noise", 1, 2),
    ("pow", 2, 2),
    ("radians", 1, 1),
    ("rand", 1, 2),
    ("round", 1, 2),
    ("sign", 1, 1),
    ("sin", 1, 1),
    ("smoothstep", 3, 3),
    ("sqrt", 1, 1),
    ("tan", 1, 1),
];

impl Given {
    /// A number, with yes and no as whole ones.
    fn number(self) -> Result<Given> {
        match self {
            Given::Yes(x) => Ok(Given::Whole(x.into())),
            Given::Text(_) => Err(no_text()),
            x => Ok(x),
        }
    }

    fn real(&self) -> Result<f64> {
        match self {
            Given::Whole(x) => Ok(*x as f64),
            Given::Real(x) => Ok(*x),
            Given::Yes(x) => Ok(f64::from(u8::from(*x))),
            Given::Text(_) => Err(no_text()),
        }
    }

    fn holds(&self) -> bool {
        match self {
            Given::Whole(x) => *x != 0,
            Given::Real(x) => *x != 0.0,
            Given::Yes(x) => *x,
            Given::Text(x) => !x.is_empty(),
        }
    }
}

fn no_text() -> anyhow::Error {
    anyhow!("a text in quotes only goes into ch")
}

/// A number without decimals, whole where it can be.
fn whole(x: f64) -> Result<Given> {
    ensure!(x.is_finite(), "a number is too big");
    Ok(if x.abs() < BIGGEST as f64 {
        Given::Whole(x as i128)
    } else {
        Given::Real(x)
    })
}

fn compare(test: Test, a: &Given, b: &Given) -> Result<bool> {
    let order = match (a, b) {
        (Given::Text(a), Given::Text(b)) => Some(a.cmp(b)),
        (Given::Text(_), _) | (_, Given::Text(_)) => match test {
            Test::Equal => return Ok(false),
            Test::NotEqual => return Ok(true),
            _ => return Err(no_text()),
        },
        (Given::Whole(a), Given::Whole(b)) => Some(a.cmp(b)),
        _ => a.real()?.partial_cmp(&b.real()?),
    };
    Ok(match test {
        Test::Less => order == Some(Ordering::Less),
        Test::LessEqual => matches!(order, Some(Ordering::Less | Ordering::Equal)),
        Test::Greater => order == Some(Ordering::Greater),
        Test::GreaterEqual => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
        Test::Equal => order == Some(Ordering::Equal),
        Test::NotEqual => order != Some(Ordering::Equal),
    })
}

/// `typed`: written with a sign, where a product and a power of whole numbers get decimals. Inside a function they stay whole.
fn two(sum: Sum, a: Given, b: Given, typed: bool) -> Result<Given> {
    let both_yes = matches!((&a, &b), (Given::Yes(_), Given::Yes(_)));
    let (a, b) = (a.number()?, b.number()?);
    let grows = typed && !both_yes && matches!(sum, Sum::Multiply | Sum::Power);
    if let (Given::Whole(a), Given::Whole(b), false) = (&a, &b, grows) {
        let (a, b) = (*a, *b);
        let made = match sum {
            Sum::Add => a.checked_add(b),
            Sum::Subtract => a.checked_sub(b),
            Sum::Multiply => a.checked_mul(b),
            Sum::DivideDown | Sum::Modulo => {
                ensure!(b != 0, "it divides by 0");
                let (down, rest) = (a.div_euclid(b), a.rem_euclid(b));
                // the rest has the sign of b
                let (down, rest) = if b < 0 && rest != 0 {
                    (down - 1, rest + b)
                } else {
                    (down, rest)
                };
                Some(if sum == Sum::DivideDown { down } else { rest })
            }
            Sum::Power => Some(i128::from(a != 0 || b == 0)),
            Sum::Divide => None,
        };
        if let Some(made) = made.filter(|x| x.abs() < BIGGEST) {
            return Ok(Given::Whole(made));
        }
    }
    let (a, b) = (a.real()?, b.real()?);
    Ok(Given::Real(match sum {
        Sum::Add => a + b,
        Sum::Subtract => a - b,
        Sum::Multiply => a * b,
        Sum::Divide => {
            ensure!(b != 0.0, "it divides by 0");
            a / b
        }
        Sum::DivideDown | Sum::Modulo => {
            ensure!(b != 0.0, "it divides by 0");
            let mut rest = libm::fmod(a, b);
            let mut down = (a - rest) / b;
            if rest == 0.0 {
                rest = 0f64.copysign(b);
            } else if (b < 0.0) != (rest < 0.0) {
                rest += b;
                down -= 1.0;
            }
            if sum == Sum::Modulo { rest } else { down.round() }
        }
        Sum::Power => {
            ensure!(b.abs() <= 1000.0, "the power {b} is too big");
            power(a, b)?
        }
    }))
}

fn power(a: f64, b: f64) -> Result<f64> {
    ensure!(a != 0.0 || b >= 0.0, "it divides by 0");
    let made = libm::pow(a, b);
    ensure!(!made.is_nan() || a.is_nan() || b.is_nan(), "a root of a number below 0");
    ensure!(
        made.is_finite() || !a.is_finite() || !b.is_finite(),
        "a power is too big"
    );
    Ok(made)
}

fn call(name: &str, all: &[Given]) -> Result<Given> {
    let real = |i: usize| all[i].real();
    // what has no answer, or a much too big one, fails
    let fine = |x: f64| {
        let known = all.iter().all(|a| a.real().is_ok_and(f64::is_finite));
        ensure!(
            !x.is_nan() && (x.is_finite() || !known),
            "{name} has no answer for {}",
            real(0)?
        );
        Ok(Given::Real(x))
    };
    let sum = |sum, a: &Given, b: &Given| two(sum, a.clone(), b.clone(), false);
    let least = |a: &Given, b: &Given| compare(Test::Less, b, a).map(|less| if less { b.clone() } else { a.clone() });
    let most = |a: &Given, b: &Given| compare(Test::Greater, b, a).map(|more| if more { b.clone() } else { a.clone() });
    // how far `x` is from `a` to `b`, held at the ends
    let share = |x: &Given, a: &Given, b: &Given| {
        let t = sum(Sum::Divide, &sum(Sum::Subtract, x, a)?, &sum(Sum::Subtract, b, a)?)?;
        Ok::<f64, anyhow::Error>(t.real()?.clamp(0.0, 1.0))
    };
    let seed = || match all.get(1) {
        Some(x) => bits(x.real()?.trunc()),
        None => Ok(0),
    };
    match name {
        "sin" => fine(libm::sin(real(0)?)),
        "cos" => fine(libm::cos(real(0)?)),
        "tan" => fine(libm::tan(real(0)?)),
        "asin" => fine(libm::asin(real(0)?)),
        "acos" => fine(libm::acos(real(0)?)),
        "atan" => fine(libm::atan(real(0)?)),
        "atan2" => fine(libm::atan2(real(0)?, real(1)?)),
        "exp" => fine(libm::exp(real(0)?)),
        "log" if all.len() == 2 => {
            let (x, base) = (libm::log(real(0)?), libm::log(real(1)?));
            ensure!(
                x.is_finite() && base.is_finite() && base != 0.0,
                "log has no answer for {} and {}",
                real(0)?,
                real(1)?
            );
            Ok(Given::Real(x / base))
        }
        "log" => fine(libm::log(real(0)?)),
        "pow" => Ok(Given::Real(power(real(0)?, real(1)?)?)),
        "radians" => fine(real(0)? * (PI / 180.0)),
        "degrees" => fine(real(0)? * (180.0 / PI)),
        "abs" => Ok(match all[0].clone().number()? {
            Given::Whole(x) => Given::Whole(x.abs()),
            x => Given::Real(x.real()?.abs()),
        }),
        "floor" | "ceil" => match all[0].clone().number()? {
            Given::Real(x) => whole(if name == "floor" { x.floor() } else { x.ceil() }),
            x => Ok(x),
        },
        "round" => round(all),
        "min" | "max" => {
            real(0)?;
            let mut best = all[0].clone();
            for x in &all[1..] {
                best = if name == "min" {
                    least(&best, x)?
                } else {
                    most(&best, x)?
                };
            }
            Ok(best)
        }
        "clamp" => most(&all[1], &least(&all[2], &all[0])?),
        "lerp" => {
            let far = sum(Sum::Subtract, &all[1], &all[0])?;
            sum(Sum::Add, &all[0], &sum(Sum::Multiply, &far, &all[2])?)
        }
        "fit" => {
            let [x, a, b, c, d] = all else {
                unreachable!("it takes 5")
            };
            if compare(Test::Equal, a, b)? {
                return Ok(c.clone());
            }
            let (t, c, d) = (share(x, a, b)?, c.real()?, d.real()?);
            Ok(Given::Real(c + t * (d - c)))
        }
        "smoothstep" => {
            let [a, b, x] = all else { unreachable!("it takes 3") };
            if compare(Test::Equal, a, b)? {
                let below = compare(Test::Less, x, a)?;
                return Ok(Given::Real(if below { 0.0 } else { 1.0 }));
            }
            let t = share(x, a, b)?;
            Ok(Given::Real(t * t * (3.0 - 2.0 * t)))
        }
        "sign" => Ok(Given::Whole(match real(0)?.partial_cmp(&0.0) {
            Some(Ordering::Less) => -1,
            Some(Ordering::Greater) => 1,
            _ => 0,
        })),
        "rand" => {
            let x = real(0)?;
            let id = if x.fract() == 0.0 { x } else { (x * 1_000_003.0).floor() };
            Ok(Given::Real(chance(bits(id)?, seed()?)))
        }
        "noise" => {
            let (x, seed) = (real(0)?, seed()?);
            let i = x.floor();
            let t = x - i;
            let i = bits(i)?;
            let [a, b] = [i, i.wrapping_add(1)].map(|i| chance(i, seed) * 2.0 - 1.0);
            Ok(Given::Real(a + (b - a) * (t * t * (3.0 - 2.0 * t))))
        }
        "sqrt" => fine(real(0)?.sqrt()),
        other => bail!("there is no function {other:?}"),
    }
}

/// The lowest 64 bits of a whole number.
fn bits(x: f64) -> Result<u64> {
    ensure!(x.is_finite(), "a number is too big");
    // from there on numbers with decimals have nothing but 0 in those bits
    Ok(if x.abs() < BIGGEST as f64 { x as i128 as u64 } else { 0 })
}

/// 0 up to 1 by a number and a seed, always the same: SplitMix64.
fn chance(i: u64, seed: u64) -> f64 {
    let mut x = i
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(seed.wrapping_mul(0xbf58_476d_1ce4_e5b9));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Halves go to the even one. With a second number, to so many decimals.
fn round(all: &[Given]) -> Result<Given> {
    let x = all[0].clone().number()?;
    let places = match all.get(1).map(|n| n.clone().number()).transpose()? {
        None => None,
        Some(Given::Whole(n)) => Some(n),
        Some(_) => bail!("round takes a whole number of decimals"),
    };
    let places = places.map(|n| n.clamp(-400, 400) as i32);
    match (x, places) {
        (Given::Real(x), None) => whole(x.round_ties_even()),
        (Given::Real(x), Some(n)) => {
            ensure!(x.is_finite(), "a number is too big");
            Ok(Given::Real(match n {
                0.. => format!("{x:.*}", n as usize).parse()?,
                _ => {
                    let size = x.abs();
                    if size >= BIGGEST as f64 {
                        x // nobody rounds these
                    } else {
                        let made = to_even(size as i128, size.fract() > 0.0, n.unsigned_abs());
                        (made as f64).copysign(x)
                    }
                }
            }))
        }
        (Given::Whole(x), Some(n)) if n < 0 => Ok(Given::Whole(to_even(x.abs(), false, n.unsigned_abs()) * x.signum())),
        (x, _) => Ok(x),
    }
}

/// `x`, and a bit `more`, to so many zeros at the end.
fn to_even(x: i128, more: bool, zeros: u32) -> i128 {
    let Some(step) = 10i128.checked_pow(zeros) else {
        return 0;
    };
    let (down, rest) = (x / step, x % step);
    let up = match rest.cmp(&(step - rest)) {
        Ordering::Greater => 1,
        Ordering::Equal if more => 1,
        Ordering::Equal => down % 2,
        Ordering::Less => 0,
    };
    (down + up) * step
}

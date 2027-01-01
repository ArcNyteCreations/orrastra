// SPDX-License-Identifier: GPL-3.0-or-later
//! What is in a scene file: JSON that comes out as it went in. Copying a value copies a pointer.

use std::fmt::Write;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};

/// A name shared by everyone who mentions it.
pub type Name = Arc<str>;

const DEEPEST: usize = 200; // lists in lists; more is a damaged or hostile file

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// A number that would not be written back the same from the two above, as it stood in the file.
    Odd(Name),
    Text(Name),
    List(Arc<[Value]>),
    Map(Map),
}

/// Names and values in the order of the file. For the few entries of one thing; many go into a [`crate::Table`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map(Arc<Vec<(Name, Value)>>);

impl Map {
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.iter().find(|(n, _)| &**n == name).map(|(_, v)| v)
    }

    /// The same, and at which place it stands. It is looked for from this place on and then from the start: who goes through two
    /// maps that are nearly the same finds each at once, however long they are.
    pub(crate) fn find(&self, name: &str, from: usize) -> Option<(usize, &Value)> {
        let from = from.min(self.0.len());
        let (before, after) = self.0.split_at(from);
        let there = |all: &[(Name, Value)]| all.iter().position(|(n, _)| &**n == name);
        let at = there(after).map(|i| from + i).or_else(|| there(before))?;
        Some((at, &self.0[at].1))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&Name, &Value)> {
        self.0.iter().map(|(n, v)| (n, v))
    }

    /// Whether both are one and the same in memory.
    pub(crate) fn shares(&self, other: &Map) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Replaces the value of this name in its place, or adds it at the end.
    pub fn set(&mut self, name: &str, value: Value) {
        let all = Arc::make_mut(&mut self.0);
        match all.iter_mut().find(|(n, _)| &**n == name) {
            Some((_, old)) => *old = value,
            None => all.push((name.into(), value)),
        }
    }

    /// The same, but null takes it away.
    pub fn put(&mut self, name: &str, value: Value) {
        if value == Value::Null {
            self.take(name);
        } else {
            self.set(name, value);
        }
    }

    /// The same with other values in place of some, at every level but under the names in `but`: `how` gives them. None when all stay.
    pub fn changed(&self, but: &[&str], how: &mut dyn FnMut(&Value) -> Option<Value>) -> Option<Map> {
        let mut new = None;
        for (i, (name, value)) in self.0.iter().enumerate() {
            if !but.contains(&&**name)
                && let Some(value) = value.changed(but, how)
            {
                new.get_or_insert_with(|| Vec::clone(&self.0))[i].1 = value;
            }
        }
        new.map(|new| Map(Arc::new(new)))
    }

    pub fn take(&mut self, name: &str) -> Option<Value> {
        let at = self.0.iter().position(|(n, _)| &**n == name)?;
        Some(Arc::make_mut(&mut self.0).remove(at).1)
    }

    pub fn text(&self, name: &str) -> Option<&Name> {
        match self.get(name) {
            Some(Value::Text(t)) => Some(t),
            _ => None,
        }
    }

    pub fn map(&self, name: &str) -> Option<&Map> {
        match self.get(name) {
            Some(Value::Map(m)) => Some(m),
            _ => None,
        }
    }
}

impl FromIterator<(Name, Value)> for Map {
    fn from_iter<I: IntoIterator<Item = (Name, Value)>>(all: I) -> Map {
        Map(Arc::new(all.into_iter().collect()))
    }
}

impl From<f64> for Value {
    /// As a setting with decimals holds it. Not a number becomes 0: a file can't hold it.
    fn from(x: f64) -> Value {
        Value::Real(if x.is_finite() { x } else { 0.0 })
    }
}

impl From<i64> for Value {
    fn from(x: i64) -> Value {
        Value::Int(x)
    }
}

impl From<bool> for Value {
    fn from(x: bool) -> Value {
        Value::Bool(x)
    }
}

impl From<&str> for Value {
    fn from(x: &str) -> Value {
        Value::Text(x.into())
    }
}

impl<const N: usize> From<[f64; N]> for Value {
    fn from(x: [f64; N]) -> Value {
        Value::List(x.map(Value::from).into())
    }
}

/// A point of an outline, written `[x, y]`, and after that its name, if it has a lasting one, and how the side from there to the next
/// point is bent, if it is not straight: the tangent of a quarter of its angle, above 0 where it goes round to the left.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlinePoint {
    pub at: [f64; 2],
    pub id: Option<Arc<str>>,
    pub bend: f64,
}

impl OutlinePoint {
    pub fn write(&self) -> Value {
        let mut all: Vec<Value> = self.at.map(Value::from).into();
        all.extend(self.id.as_deref().map(Value::from));
        all.extend((self.bend != 0.0).then(|| Value::from(self.bend)));
        Value::List(all.into())
    }
}

/// Lines of points as one value: a list of points, or of such lists when there is more than one.
pub fn write_outline(lines: &[Vec<OutlinePoint>]) -> Value {
    let line = |points: &Vec<OutlinePoint>| Value::List(points.iter().map(OutlinePoint::write).collect());
    match lines {
        [one] => line(one),
        all => Value::List(all.iter().map(line).collect()),
    }
}

impl Value {
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Real(x) => Some(*x),
            Value::Odd(t) => t.parse().ok(),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn map(&self) -> Option<&Map> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// This with other things in place of some in it, wherever they are: `how` gives them. Leaves alone what is under these names.
    /// None when nothing is changed.
    pub(crate) fn changed(&self, but: &[&str], how: &mut dyn FnMut(&Value) -> Option<Value>) -> Option<Value> {
        if let Some(new) = how(self) {
            return Some(new);
        }
        match self {
            Value::List(all) => {
                let mut new = None;
                for (i, one) in all.iter().enumerate() {
                    if let Some(one) = one.changed(but, how) {
                        new.get_or_insert_with(|| all.to_vec())[i] = one;
                    }
                }
                new.map(|new| Value::List(new.into()))
            }
            Value::Map(all) => all.changed(but, how).map(Value::Map),
            _ => None,
        }
    }

    /// About how many bytes this holds that `old` does not share: what keeping both costs more than keeping one.
    pub fn added(&self, old: Option<&Value>) -> usize {
        let own = size_of::<Value>();
        match (self, old) {
            (Value::Text(a), Some(Value::Text(b))) if Arc::ptr_eq(a, b) => own,
            (Value::List(a), Some(Value::List(b))) if Arc::ptr_eq(a, b) => own,
            (Value::Map(a), Some(Value::Map(b))) if Arc::ptr_eq(&a.0, &b.0) => own,
            (Value::Text(t) | Value::Odd(t), _) => own + t.len(),
            (Value::List(l), _) => own + l.iter().map(|v| v.added(None)).sum::<usize>(),
            (Value::Map(m), _) => {
                let mut next = 0;
                let mut before = |name: &str| {
                    let (at, value) = old?.map()?.find(name, next)?;
                    next = at + 1;
                    Some(value)
                };
                own + m.iter().map(|(n, v)| own + v.added(before(n))).sum::<usize>()
            }
            _ => own,
        }
    }

    /// Exactly `N` numbers.
    pub fn numbers<const N: usize>(&self) -> Option<[f64; N]> {
        let list: Vec<f64> = self.list()?.iter().map(Value::number).collect::<Option<_>>()?;
        list.try_into().ok()
    }

    /// The lines of an outline, each a list of points. Most have one; those inside it are its holes.
    pub fn outline(&self) -> Option<Vec<Vec<OutlinePoint>>> {
        let all = self.list()?;
        let line = |points: &[Value]| points.iter().map(Value::outline_point).collect();
        match all.first()?.list()?.first()?.list() {
            Some(_) => all.iter().map(|one| line(one.list()?)).collect(),
            None => Some(vec![line(all)?]),
        }
    }

    fn outline_point(&self) -> Option<OutlinePoint> {
        let (at, more) = self.list()?.split_at_checked(2)?;
        let (id, bend) = match more {
            [] => (None, 0.0),
            [one] => match one.text() {
                Some(id) => (Some(id.into()), 0.0),
                None => (None, one.number()?),
            },
            [id, bend] => (Some(id.text()?.into()), bend.number()?),
            _ => return None,
        };
        let at = [at[0].number()?, at[1].number()?];
        Some(OutlinePoint { at, id, bend })
    }

    pub fn read(text: &str) -> Result<Value> {
        let mut r = Reader {
            all: text.as_bytes(),
            text,
            at: 0,
        };
        let value = r.value(0)?;
        r.space();
        ensure!(
            r.at == r.all.len(),
            "something is left over after the end, {}",
            r.place()
        );
        Ok(value)
    }

    /// Two spaces a level, as the old app writes scenes.
    pub fn write(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out, Some(0));
        out
    }

    /// In one line.
    pub fn write_short(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out, None);
        out
    }

    pub(crate) fn write_to(&self, out: &mut String, level: Option<usize>) {
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(true) => out.push_str("true"),
            Value::Bool(false) => out.push_str("false"),
            Value::Int(i) => write!(out, "{i}").expect("text takes all"),
            Value::Real(x) => real(out, *x),
            Value::Odd(t) => out.push_str(t),
            Value::Text(t) => quoted(out, t),
            Value::List(l) => group(out, level, ['[', ']'], l.iter(), |out, v, level| v.write_to(out, level)),
            Value::Map(m) => group(out, level, ['{', '}'], m.iter(), |out, (name, v), level| {
                quoted(out, name);
                out.push_str(": ");
                v.write_to(out, level);
            }),
        }
    }
}

/// Writes things between brackets, one a line when there is a level.
pub(crate) fn group<T>(
    out: &mut String,
    level: Option<usize>,
    [open, close]: [char; 2],
    all: impl ExactSizeIterator<Item = T>,
    mut each: impl FnMut(&mut String, T, Option<usize>),
) {
    out.push(open);
    let line = |out: &mut String, level: Option<usize>| {
        if let Some(level) = level {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", level));
        }
    };
    let inner = level.map(|l| l + 1);
    let some = all.len() > 0;
    for (i, thing) in all.enumerate() {
        if i > 0 {
            out.push_str(if level.is_some() { "," } else { ", " });
        }
        line(out, inner);
        each(out, thing, inner);
    }
    if some {
        line(out, level);
    }
    out.push(close);
}

pub(crate) fn quoted(out: &mut String, text: &str) {
    out.push('"');
    if !text.bytes().any(|b| b < b' ' || b == b'"' || b == b'\\') {
        out.push_str(text);
        out.push('"');
        return;
    }
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).expect("text takes all"),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// As Python writes it: the shortest digits that read back the same, `1e-06` for the very small, always a sign of
/// being no whole number.
fn real(out: &mut String, x: f64) {
    if x == 0.0 || (1e-4..1e16).contains(&x.abs()) {
        write!(out, "{x:?}").expect("text takes all");
        return;
    }
    let short = format!("{x:e}"); // digits, one before the point, and the power
    let (digits, power) = short.split_once('e').expect("always there");
    let power: i32 = power.parse().expect("always a number");
    let sign = if power < 0 { '-' } else { '+' };
    write!(out, "{digits}e{sign}{:02}", power.abs()).expect("text takes all");
}

struct Reader<'a> {
    all: &'a [u8],
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn place(&self) -> String {
        let before = &self.all[..self.at.min(self.all.len())];
        let line = before.iter().filter(|b| **b == b'\n').count() + 1;
        let column = before.iter().rev().take_while(|b| **b != b'\n').count() + 1;
        format!("at line {line}, column {column}")
    }

    fn space(&mut self) {
        while matches!(self.all.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }

    fn next(&mut self) -> Result<u8> {
        self.space();
        match self.all.get(self.at) {
            Some(b) => Ok(*b),
            None => bail!("it ends too early, {}", self.place()),
        }
    }

    fn take(&mut self, b: u8) -> Result<bool> {
        let there = self.next()? == b;
        self.at += usize::from(there);
        Ok(there)
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        ensure!(depth < DEEPEST, "too many lists inside each other, {}", self.place());
        match self.next()? {
            b'{' => {
                self.at += 1;
                let mut all: Vec<(Name, Value)> = vec![];
                if !self.take(b'}')? {
                    loop {
                        ensure!(self.next()? == b'"', "a name is missing, {}", self.place());
                        let name: Name = self.quoted()?.into();
                        ensure!(self.take(b':')?, "a colon is missing, {}", self.place());
                        all.push((name, self.value(depth + 1)?));
                        if self.take(b'}')? {
                            break;
                        }
                        ensure!(self.take(b',')?, "a comma is missing, {}", self.place());
                    }
                }
                Ok(Value::Map(Map(Arc::new(all))))
            }
            b'[' => {
                self.at += 1;
                let mut all = vec![];
                if !self.take(b']')? {
                    loop {
                        all.push(self.value(depth + 1)?);
                        if self.take(b']')? {
                            break;
                        }
                        ensure!(self.take(b',')?, "a comma is missing, {}", self.place());
                    }
                }
                Ok(Value::List(all.into()))
            }
            b'"' => Ok(Value::Text(self.quoted()?.into())),
            b'-' | b'0'..=b'9' => self.number(),
            _ => {
                for (word, value) in [
                    ("null", Value::Null),
                    ("true", Value::Bool(true)),
                    ("false", Value::Bool(false)),
                ] {
                    if self.all[self.at..].starts_with(word.as_bytes()) {
                        self.at += word.len();
                        return Ok(value);
                    }
                }
                bail!("this can't be read, {}", self.place())
            }
        }
    }

    fn number(&mut self) -> Result<Value> {
        let from = self.at;
        while matches!(
            self.all.get(self.at),
            Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
        ) {
            self.at += 1;
        }
        let text = &self.text[from..self.at];
        let whole = !text.contains(['.', 'e', 'E']);
        let x: Option<f64> = text.parse().ok().filter(|x: &f64| x.is_finite());
        let plain = text.trim_start_matches('-');
        let zeros = plain.len() > 1 && plain.starts_with('0') && !plain[1..].starts_with(['.', 'e', 'E']);
        if x.is_none() || zeros {
            self.at = from;
            bail!("this is not a number, {}", self.place());
        }
        let value = match text.parse::<i64>() {
            Ok(i) if whole => Value::Int(i),
            _ => Value::Real(x.expect("just checked")),
        };
        let mut again = String::new();
        value.write_to(&mut again, None);
        Ok(if again == text { value } else { Value::Odd(text.into()) })
    }

    /// The text inside quotes; `at` stands on the first quote.
    fn quoted(&mut self) -> Result<String> {
        let start = self.at;
        self.at += 1;
        let mut out = String::new();
        loop {
            let from = self.at;
            while !matches!(self.all.get(self.at), None | Some(b'"' | b'\\' | 0..=0x1f)) {
                self.at += 1;
            }
            out.push_str(&self.text[from..self.at]);
            match self.all.get(self.at) {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    let c = self.all.get(self.at + 1).copied();
                    self.at += 2;
                    out.push(match c {
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(c @ (b'"' | b'\\' | b'/')) => c as char,
                        Some(b'u') => self.escaped()?,
                        _ => bail!("this text can't be read, {}", self.place()),
                    });
                }
                _ => {
                    self.at = start;
                    bail!("this text has no end, {}", self.place());
                }
            }
        }
    }

    /// A letter written as `\uXXXX`, or as two of them.
    fn escaped(&mut self) -> Result<char> {
        let mut four = || {
            let text = self.text.get(self.at..self.at + 4)?;
            self.at += 4;
            let hex = text.bytes().all(|b| b.is_ascii_hexdigit());
            hex.then(|| u16::from_str_radix(text, 16).ok())?
        };
        let first = four();
        let mut both: Vec<u16> = first.into_iter().collect();
        if matches!(first, Some(0xd800..=0xdbff)) && self.all[self.at..].starts_with(b"\\u") {
            self.at += 2;
            let text = self.text.get(self.at..self.at + 4);
            both.extend(text.and_then(|t| u16::from_str_radix(t, 16).ok()));
            self.at += 4;
        }
        match char::decode_utf16(both).next() {
            Some(Ok(c)) => Ok(c),
            _ => bail!("half a letter, {}", self.place()),
        }
    }
}

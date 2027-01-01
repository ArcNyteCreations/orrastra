// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person types for a number: units, sums, functions, and changes such as `+=5mm`. What can't be read is said in words.

use std::f64::consts::PI;

/// How a number is kept, and how it is shown and typed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit<'a> {
    /// What the number itself is in: "m", "°", or nothing.
    pub kept: &'a str,
    /// What is shown, and what a number without a unit is typed in.
    pub shown: &'a str,
    /// How much longer everything reads than it is kept. Only for lengths.
    pub scale: f64,
    /// Meters and centimeters, or feet and inches, beside each other.
    pub split: bool,
    /// Units that only this number has, each with how many of it make one of the kept.
    pub more: &'a [(&'a str, f64)],
}

/// What came of typing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    To(f64),
    /// `+=5`, `-=5`, and `R5` as in 3ds Max.
    Add(f64),
    /// `*2`, `*=2`, `/2`, `/=2`.
    Times(f64),
}

impl Entry {
    pub fn of(self, x: f64) -> f64 {
        match self {
            Entry::To(to) => to,
            Entry::Add(by) => x + by,
            Entry::Times(by) => x * by,
        }
    }
}

/// A unit as two whole numbers, so that 5 mm is the same number as 0.005 and not its neighbor.
type Size = (f64, f64);

struct Family {
    /// For the sentence that refuses a unit.
    what: &'static str,
    units: &'static [(&'static str, Size)],
}

const FAMILIES: [Family; 4] = [
    Family {
        what: "a length",
        units: &[
            ("um", (1.0, 1e6)),
            ("µm", (1.0, 1e6)), // the micro sign, and the Greek letter below
            ("μm", (1.0, 1e6)),
            ("mm", (1.0, 1e3)),
            ("cm", (1.0, 1e2)),
            ("m", (1.0, 1.0)),
            ("km", (1e3, 1.0)),
            ("in", (254.0, 1e4)),
            ("\"", (254.0, 1e4)),
            ("”", (254.0, 1e4)),
            ("″", (254.0, 1e4)),
            ("ft", (3048.0, 1e4)),
            ("'", (3048.0, 1e4)),
            ("’", (3048.0, 1e4)),
            ("′", (3048.0, 1e4)),
            ("yd", (9144.0, 1e4)),
            ("mi", (1609344.0, 1e3)),
        ],
    },
    Family {
        what: "an angle",
        units: &[
            ("°", (1.0, 1.0)),
            ("deg", (1.0, 1.0)),
            ("rad", (180.0, PI)),
            ("turn", (360.0, 1.0)),
            ("turns", (360.0, 1.0)),
        ],
    },
    Family {
        what: "a time",
        units: &[
            ("ms", (1.0, 1e3)),
            ("s", (1.0, 1.0)),
            ("min", (60.0, 1.0)),
            ("h", (3600.0, 1.0)),
        ],
    },
    Family {
        what: "a weight",
        units: &[
            ("g", (1.0, 1e3)),
            ("kg", (1.0, 1.0)),
            ("t", (1e3, 1.0)),
            ("lb", (45359237.0, 1e8)),
        ],
    },
];

fn find(unit: &str) -> Option<(usize, Size)> {
    let of = |f: &Family| f.units.iter().find(|u| u.0 == unit).map(|u| u.1);
    FAMILIES.iter().enumerate().find_map(|(i, f)| Some((i, of(f)?)))
}

impl<'a> Unit<'a> {
    /// Shown as it is kept.
    pub const fn plain(unit: &'a str) -> Unit<'a> {
        Unit {
            kept: unit,
            shown: unit,
            scale: 1.0,
            split: false,
            more: &[],
        }
    }

    /// Whether a letter after this text can go on in a unit of its kind: "12" and "f" can, "12mm" and "f" can't. And whether that is
    /// a whole unit then: "12f" is none yet.
    pub fn takes(&self, text: &str, letter: char) -> Option<bool> {
        let is_letter = |c: &char| c.is_alphabetic();
        let mut word: Vec<char> = text.chars().rev().take_while(is_letter).collect();
        word.reverse();
        word.push(letter);
        let word: String = word.into_iter().collect();
        let Some((kind, _)) = find(self.kept) else {
            return Some(true);
        };
        let mut all = FAMILIES[kind]
            .units
            .iter()
            .filter(|u| u.0.starts_with(&word))
            .peekable();
        all.peek()?;
        Some(all.any(|u| u.0 == word))
    }

    /// What a number in this unit is multiplied by and divided by to be as it is kept. None when it is of another kind.
    fn size(&self, unit: &str) -> Option<Size> {
        if unit == self.kept && self.scale == 1.0 {
            return Some((1.0, 1.0));
        }
        if let Some((_, many)) = self.more.iter().find(|u| u.0 == unit) {
            return Some((1.0, *many));
        }
        let ((kind, (a, b)), (own, (c, d))) = (find(unit)?, find(self.kept)?);
        let scale = if kind == 0 { self.scale } else { 1.0 };
        (kind == own).then_some((a * d, b * c * scale))
    }

    fn shown_size(&self) -> Size {
        // no unit at all: as it is kept
        let unit = if self.shown.is_empty() { self.kept } else { self.shown };
        self.size(unit).unwrap_or((1.0, 1.0))
    }

    /// From how it is kept to how it is shown.
    pub fn out(&self, x: f64) -> f64 {
        let (a, b) = self.shown_size();
        x * b / a
    }

    /// From how it is shown to how it is kept.
    pub fn back(&self, x: f64) -> f64 {
        let (a, b) = self.shown_size();
        x * a / b
    }

    /// The number as text, with its unit, at most `decimals` places as it is shown.
    pub fn write(&self, x: f64, decimals: usize) -> String {
        if self.split
            && let Some(text) = self.write_split(x, decimals)
        {
            return text;
        }
        let mut text = plain(self.out(x), decimals);
        if !self.shown.is_empty() {
            if self.shown != "°" {
                text.push(' ');
            }
            text += self.shown;
        }
        text
    }

    /// 1 m 20 cm, 3' 6"
    fn write_split(&self, x: f64, decimals: usize) -> Option<String> {
        let (big, small, in_big): (_, _, f64) = match self.shown {
            "m" => ("m", "cm", 100.0),
            "km" => ("km", "m", 1000.0),
            "cm" => ("cm", "mm", 10.0),
            "ft" => ("'", "\"", 12.0),
            "mi" => ("mi", "ft", 5280.0),
            _ => return None,
        };
        let less = (in_big.log10().round() as usize).min(decimals);
        let part = plain(self.out(x).abs() * in_big, decimals - less);
        let part: f64 = part.parse().ok()?; // rounded once, so that 11.9999" is a foot
        let (whole, rest) = ((part / in_big).floor(), part % in_big);
        let sign = if x < 0.0 && part != 0.0 { "-" } else { "" };
        let gap = if big == "'" { "" } else { " " };
        let rest = trimmed(&plain(rest, decimals - less)).to_owned();
        Some(match (whole == 0.0, rest == "0") {
            (false, true) | (true, true) => format!("{sign}{whole}{gap}{big}"),
            (true, false) => format!("{sign}{rest}{gap}{small}"),
            // the sign goes for both, so it can be typed back
            (false, false) if sign == "-" => format!("-({whole}{gap}{big} {rest}{gap}{small})"),
            (false, false) => format!("{whole}{gap}{big} {rest}{gap}{small}"),
        })
    }
}

/// A number with so many places, and more only where all of them would be zero. Never "-0".
pub(crate) fn plain(x: f64, decimals: usize) -> String {
    let x = if x.abs() < 1e-12 { 0.0 } else { x };
    let text = format!("{x:.decimals$}");
    if x != 0.0 && text.bytes().all(|b| matches!(b, b'-' | b'0' | b'.')) {
        // so small that nothing would be seen of it: its first digit
        let places = -x.abs().log10().floor() as usize;
        return format!("{x:.places$}");
    }
    text
}

/// Without zeros at the end that say nothing.
pub(crate) fn trimmed(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

/// Works out what was typed in a field of this unit, or says why it can't.
pub fn reckon(text: &str, unit: &Unit) -> Result<Entry, String> {
    if text.len() > LONGEST {
        return Err(TOO_LONG.into());
    }
    let text = half_width(text);
    let text = text.trim();
    // `R30`, but not `rad`
    let relative = text.strip_prefix(['r', 'R']);
    let relative = relative.filter(|t| {
        t.trim_start()
            .starts_with(|c: char| c.is_ascii_digit() || "+-.,(".contains(c))
    });
    let after = |sign: &str| text.strip_prefix(sign);
    if let Some(rest) = after("+=").or(relative) {
        return Ok(Entry::Add(whole(rest, unit)?));
    }
    if let Some(rest) = after("-=") {
        return Ok(Entry::Add(-whole(rest, unit)?));
    }
    if let Some(rest) = after("*=").or(after("*")) {
        return Ok(Entry::Times(factor(rest)?));
    }
    if let Some(rest) = after("/=").or(after("/")) {
        let by = factor(rest)?;
        return match 1.0 / by {
            _ if by == 0.0 => Err(ZERO.into()),
            times if times.is_finite() => Ok(Entry::Times(times)),
            _ => Err("That is too big".into()),
        };
    }
    whole(after("=").unwrap_or(text), unit).map(Entry::To)
}

/// Several numbers beside each other, as `(1, 2, 3)`, `1 2 3` or a row of a table. None when it is not that.
pub fn reckon_all(text: &str, unit: &Unit) -> Option<Vec<f64>> {
    if text.len() > LONGEST {
        return None;
    }
    let text = half_width(text);
    let text = text.trim();
    // as Blender's console writes one
    let vector = text.strip_prefix("Vector(").and_then(|t| t.strip_suffix(')'));
    let text = vector.unwrap_or(text);
    let open = text.strip_prefix(['(', '[', '{']);
    let inner = open.and_then(|t| t.strip_suffix([')', ']', '}']));
    // brackets around the whole, not `(1+2)*(3+4)`
    let inner = inner.filter(|t| !t.contains(['(', ')'])).unwrap_or(text);
    let read = |parts: Vec<&str>| -> Option<Vec<f64>> {
        let parts = parts.into_iter().map(str::trim).filter(|p| !p.is_empty());
        let all: Option<Vec<f64>> = parts.map(|p| whole(p, unit).ok()).collect();
        all.filter(|a| a.len() > 1)
    };
    let hard = |c: char| matches!(c, ';' | '\t' | '\n');
    if inner.contains(hard) {
        return read(inner.split(hard).collect());
    }
    if let Some(all) = inner
        .contains(", ")
        .then(|| read(inner.split(", ").collect()))
        .flatten()
    {
        return Some(all);
    }
    // `1,5 2,5` has two numbers, `1,2,3` three
    let commas = inner.matches(',').count();
    if commas > 1 && !inner.contains(char::is_whitespace) || commas == 1 && open.is_some() {
        return read(inner.split(',').collect());
    }
    let signs = |p: &str| p.ends_with(['+', '-', '*', '/', '%', '^']) || p.starts_with(['*', '/', '%', '^']);
    let parts: Vec<&str> = inner.split_whitespace().collect();
    if parts
        .iter()
        .any(|p| signs(p) || !p.contains(|c: char| c.is_ascii_digit()))
    {
        return None;
    }
    read(parts)
}

const ZERO: &str = "That divides by zero";
const END: &str = "Something is missing at the end";
const LONGEST: usize = 1000; // letters: it is read again for every picture while it is typed
const TOO_LONG: &str = "That is too long to read";
const DEEPEST: usize = 60; // brackets in brackets

fn whole(text: &str, unit: &Unit) -> Result<f64, String> {
    let mut r = Reader::new(text, *unit);
    let x = r.all()?;
    finite(r.kept(x))
}

fn factor(text: &str) -> Result<f64, String> {
    let mut r = Reader::new(text, Unit::plain(""));
    let x = r.all()?;
    finite(r.kept(x))
}

fn finite(x: f64) -> Result<f64, String> {
    if x.is_finite() {
        // -0 would be shown and saved as something odd
        Ok(if x == 0.0 { 0.0 } else { dusted(x) })
    } else if x.is_nan() {
        Err("That gives no number".into())
    } else {
        Err("That is too big".into())
    }
}

/// Without the dust of adding in halves of halves: 1.2 + 0.005 is 1.205, not the number just below it. A third stays a third.
pub(crate) fn dusted(x: f64) -> f64 {
    let short: f64 = format!("{x:.13e}").parse().unwrap_or(x);
    if (short - x).abs() <= 4.0 * f64::EPSILON * x.abs() {
        short
    } else {
        x
    }
}

/// Letters as a keyboard with full-width ones writes them (`１２．５ｃｍ`), as all others do.
pub fn half_width(text: &str) -> String {
    let one = |c: char| match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{3000}' => ' ',
        c => c,
    };
    text.chars().map(one).collect()
}

/// A number on its way, with the unit written behind it.
#[derive(Clone, Copy)]
struct Part {
    x: f64,
    size: Option<Size>,
    /// It is a sum of several, so its unit is no longer one that was written.
    sum: bool,
}

impl Part {
    fn bare(x: f64) -> Part {
        Part {
            x,
            size: None,
            sum: false,
        }
    }
}

struct Reader<'a> {
    t: Vec<char>,
    at: usize,
    unit: Unit<'a>,
    deep: usize,
    /// Commas part what a function takes.
    parts: bool,
}

impl<'a> Reader<'a> {
    fn new(text: &str, unit: Unit<'a>) -> Reader<'a> {
        Reader {
            t: text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect(),
            at: 0,
            unit,
            deep: 0,
            parts: false,
        }
    }

    fn all(&mut self) -> Result<Part, String> {
        if self.peek().is_none() {
            return Err("Type a number".into());
        }
        let x = self.sum()?;
        match self.peek() {
            None => Ok(x),
            Some(')') => Err("There is a ) too many".into()),
            Some(_) => {
                let rest: String = self.t[self.at..].iter().take(12).collect();
                Err(format!("\"{}\" doesn't belong there", rest.trim()))
            }
        }
    }

    /// The next sign that is no space.
    fn peek(&mut self) -> Option<char> {
        while self.t.get(self.at) == Some(&' ') {
            self.at += 1;
        }
        self.t.get(self.at).copied()
    }

    fn ahead(&self, by: usize) -> Option<char> {
        self.t.get(self.at + by).copied()
    }

    /// As the field keeps it. A number without a unit is in the one that is shown.
    fn kept(&self, p: Part) -> f64 {
        let (a, b) = p.size.unwrap_or_else(|| self.unit.shown_size());
        p.x * a / b
    }

    fn sum(&mut self) -> Result<Part, String> {
        let mut x = self.product()?;
        while let Some(c @ ('+' | '-' | '−')) = self.peek() {
            self.at += 1;
            let mut y = self.product()?;
            if c != '+' {
                y.x = -y.x;
            }
            x = if x.size.is_none() && y.size.is_none() {
                Part::bare(x.x + y.x)
            } else {
                Part {
                    x: self.kept(x) + self.kept(y),
                    size: Some((1.0, 1.0)),
                    sum: true,
                }
            };
        }
        Ok(x)
    }

    fn product(&mut self) -> Result<Part, String> {
        let mut x = self.signed()?;
        while let Some(c @ ('*' | '/' | '%' | '×' | '·' | '÷')) = self.peek() {
            if c == '*' && self.ahead(1) == Some('*') {
                break;
            }
            self.at += 1;
            let y = self.signed()?;
            let by = matches!(c, '/' | '÷' | '%');
            if by && y.x == 0.0 {
                return Err(ZERO.into());
            }
            x = match (c, x.size, y.size) {
                ('%', None, None) => Part::bare(x.x - y.x * (x.x / y.x).floor()),
                ('%', ..) => {
                    let (a, b) = (self.kept(x), self.kept(y));
                    Part {
                        x: a - b * (a / b).floor(),
                        size: Some((1.0, 1.0)),
                        sum: true,
                    }
                }
                (_, size, None) if by => Part {
                    x: x.x / y.x,
                    size,
                    ..x
                },
                // half an inch, written as 1/2in
                (_, None, Some(size)) if by && !y.sum => Part {
                    x: x.x / y.x,
                    size: Some(size),
                    sum: false,
                },
                (_, None, Some(_)) if by => return Err("A number can't be divided by that".into()),
                (_, Some(_), Some(_)) if by => Part::bare(self.kept(x) / self.kept(y)),
                (_, Some(_), Some(_)) => return Err("Only one of the two can have a unit".into()),
                (_, size, None) => Part {
                    x: x.x * y.x,
                    size,
                    ..x
                },
                (_, None, _) => Part { x: x.x * y.x, ..y },
            };
        }
        Ok(x)
    }

    fn signed(&mut self) -> Result<Part, String> {
        let mut sign = 1.0;
        while let Some(c @ ('+' | '-' | '−')) = self.peek() {
            self.at += 1;
            sign = if c == '+' { sign } else { -sign };
        }
        let mut x = self.power()?;
        x.x *= sign;
        Ok(x)
    }

    fn power(&mut self) -> Result<Part, String> {
        let x = self.with_unit()?;
        let stars = self.peek() == Some('*') && self.ahead(1) == Some('*');
        if !stars && self.peek() != Some('^') {
            return Ok(x);
        }
        self.at += if stars { 2 } else { 1 };
        self.deeper()?;
        let y = self.signed()?;
        self.deep -= 1;
        if x.size.is_some() || y.size.is_some() {
            return Err("Only a number without a unit can have a power".into());
        }
        Ok(Part::bare(x.x.powf(y.x)))
    }

    fn deeper(&mut self) -> Result<(), String> {
        self.deep += 1;
        if self.deep > DEEPEST {
            return Err(TOO_LONG.into());
        }
        Ok(())
    }

    /// A number with its unit, and what follows without a sign between: 1m 20cm, 5'6".
    fn with_unit(&mut self) -> Result<Part, String> {
        let mut x = self.one()?;
        if x.size.is_some() {
            return Ok(x);
        }
        x.x += self.fraction(x.x);
        let Some((mut size, mut name)) = self.written()? else {
            return match self.peek() {
                Some(c) if c.is_ascii_digit() => Err("Something is missing between two numbers".into()),
                _ => Ok(x),
            };
        };
        x.size = Some(size);
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            let mut y = self.one()?;
            y.x += self.fraction(y.x);
            let (next, called) = match self.written()? {
                Some(next) => next,
                // 5'6 is known to everyone
                None if matches!(&*name, "'" | "’" | "′") => (self.unit.size("in").unwrap_or(size), "in".into()),
                None => return Err(format!("What is the {} after {name}? Give it a unit", y.x)),
            };
            if next.0 / next.1 >= size.0 / size.1 {
                return Err(format!("Write a sign between {name} and {called}"));
            }
            x = Part {
                x: self.kept(x) + y.x * next.0 / next.1,
                size: Some((1.0, 1.0)),
                sum: true,
            };
            (size, name) = (next, called);
        }
        Ok(x)
    }

    /// The 1/2 of 3 1/2in, as inches are written. Only with a unit behind it: else it could be a number of its own.
    fn fraction(&mut self, before: f64) -> f64 {
        self.peek();
        let rest = &self.t[self.at..];
        let digits = |from: usize| rest[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        let over = digits(0);
        if before.fract() != 0.0 || over == 0 || rest.get(over) != Some(&'/') {
            return 0.0;
        }
        let end = over + 1 + digits(over + 1);
        let unit = rest[end..].iter().find(|c| **c != ' ');
        if !unit.is_some_and(|c| c.is_alphabetic() || matches!(c, '"' | '\'' | '”' | '’' | '″' | '′')) {
            return 0.0;
        }
        let number = |a: usize, b: usize| rest[a..b].iter().collect::<String>().parse::<f64>().ok();
        match (number(0, over), number(over + 1, end)) {
            (Some(a), Some(b)) if b > 0.0 => {
                self.at += end;
                a / b
            }
            _ => 0.0,
        }
    }

    /// The unit that stands here, if one does.
    fn written(&mut self) -> Result<Option<(Size, String)>, String> {
        self.peek();
        let rest = &self.t[self.at..];
        let sign = |c: &char| c.is_alphabetic() || *c == '°';
        let marks = |c: &char| matches!(c, '"' | '\'' | '”' | '’' | '″' | '′' | '%');
        // all of a unit such as m/s, where the field has that one
        let own: Vec<char> = self.unit.kept.chars().collect();
        let ends = |n: usize| !rest.get(n).is_some_and(sign);
        let long = own.len() > 1 && rest.starts_with(&own) && ends(own.len());
        let name: String = match rest.first() {
            _ if long => self.unit.kept.into(),
            Some(c) if marks(c) => c.to_string(),
            _ => rest.iter().take_while(|c| sign(c)).collect(),
        };
        let long = name.chars().count();
        if name.is_empty() {
            return Ok(None);
        }
        if name == "%" && self.unit.kept != "%" {
            let mut next = rest[1..].iter().filter(|c| **c != ' ');
            if next
                .next()
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '(' | '.'))
            {
                return Ok(None); // what is left after dividing
            }
            if !self.unit.kept.is_empty() {
                return Err("Write *50% for half of what it is".into());
            }
            self.at += 1;
            return Ok(Some(((1.0, 100.0), name)));
        }
        self.at += long;
        if let Some(size) = self.unit.size(&name) {
            return Ok(Some((size, name)));
        }
        let own = find(self.unit.kept).map(|f| FAMILIES[f.0].what);
        Err(match (find(&name), own) {
            (Some(_), Some(own)) => format!(
                "This is {own}, and {name} is {}",
                FAMILIES[find(&name).map_or(0, |f| f.0)].what
            ),
            (Some(_), None) if self.unit.kept.is_empty() => format!("This number has no unit, so {name} can't go here"),
            (Some(_), None) => format!("This is in {}, so {name} can't go here", self.unit.kept),
            _ if matches!(&*name.to_lowercase(), "pi" | "π" | "tau") => format!("Write a * before {name}"),
            _ => format!("Orrastra doesn't know \"{name}\""),
        })
    }

    /// A number, something in brackets, or a word that stands for a number.
    fn one(&mut self) -> Result<Part, String> {
        match self.peek() {
            None => Err(END.into()),
            Some('(') => {
                self.at += 1;
                self.deeper()?;
                let parts = std::mem::replace(&mut self.parts, false);
                let x = self.sum()?;
                self.parts = parts;
                self.deep -= 1;
                self.close()?;
                Ok(x)
            }
            Some(c) if c.is_ascii_digit() || c == '.' || c == ',' && !self.parts => self.digits().map(Part::bare),
            Some(c) if c.is_alphabetic() => self.word(),
            Some(c) => Err(format!("\"{c}\" doesn't belong there")),
        }
    }

    fn close(&mut self) -> Result<(), String> {
        if self.peek() != Some(')') {
            return Err("A ) is missing".into());
        }
        self.at += 1;
        Ok(())
    }

    fn digits(&mut self) -> Result<f64, String> {
        let digits = |t: &[char], from: usize| t[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        let start = self.at;
        let before = digits(&self.t, self.at);
        self.at += before;
        let mut text: String = self.t[start..self.at].iter().collect();
        let point = |c: Option<char>, parts: bool| c == Some('.') || c == Some(',') && !parts;
        if point(self.ahead(0), self.parts) {
            let comma = self.ahead(0) == Some(',');
            let after = digits(&self.t, self.at + 1);
            let end = self.at + 1 + after;
            let more =
                matches!(self.t.get(end), Some('.' | ',')) && self.t.get(end + 1).is_some_and(char::is_ascii_digit);
            let written: String = self.t[start..end].iter().collect();
            if more && !self.parts {
                return Err("Leave out the signs between thousands".into());
            }
            // nobody can know which of the two is meant, and one is a thousand times the other
            if comma && after == 3 && (1..=3).contains(&before) && !text.starts_with('0') {
                let joined = written.replace(',', "");
                return Err(format!(
                    "Is {written} meant as {joined} or {}?",
                    written.replace(',', ".")
                ));
            }
            if before + after == 0 {
                return Err("A number is missing".into());
            }
            text.push('.');
            text.extend(&self.t[self.at + 1..end]);
            self.at = end;
        }
        if matches!(self.ahead(0), Some('e' | 'E')) {
            let signed = usize::from(matches!(self.ahead(1), Some('+' | '-')));
            let many = digits(&self.t, (self.at + 1 + signed).min(self.t.len()));
            if many > 0 {
                let end = self.at + 1 + signed + many;
                text.extend(&self.t[self.at..end]);
                self.at = end;
            }
        }
        text.parse().map_err(|_| "That is no number".into())
    }

    fn word(&mut self) -> Result<Part, String> {
        let written = self.t[self.at..]
            .iter()
            .take_while(|c| c.is_alphanumeric() || **c == '_');
        let name: String = written.collect();
        self.at += name.chars().count();
        let small = name.to_lowercase();
        if self.peek() != Some('(') {
            return Ok(Part::bare(match &*small {
                "pi" | "π" => PI,
                "tau" => 2.0 * PI,
                "e" => std::f64::consts::E,
                _ => return Err(format!("Orrastra doesn't know \"{name}\"")),
            }));
        }
        self.at += 1;
        let given = self.given(&small)?;
        let radians = self.unit.kept == "°" && self.unit.shown == "rad";
        // angles go in and come out as the field shows them, and in degrees where it shows none
        let turn = |x: f64| Part::bare(if radians { x } else { x.to_degrees() });
        let bare = |x: f64| Ok(Part::bare(x));
        let numbers = || match given.iter().all(|p| p.size.is_none()) {
            true => Ok(()),
            false => Err(format!("{small} takes a number without a unit")),
        };
        match (&*small, &given[..]) {
            ("sin", [a]) => bare(clean(a.x.sin())),
            ("cos", [a]) => bare(clean(a.x.cos())),
            ("tan", [a]) => bare(clean(a.x.tan())),
            ("abs", [a]) => Ok(Part { x: a.x.abs(), ..*a }),
            ("round", [a]) => Ok(Part { x: a.x.round(), ..*a }),
            ("floor", [a]) => Ok(Part { x: a.x.floor(), ..*a }),
            ("ceil", [a]) => Ok(Part { x: a.x.ceil(), ..*a }),
            ("min" | "max", [first, rest @ ..]) => {
                let less = small == "min";
                let better =
                    |a: &Part, b: &Part| (self.kept(*b) < self.kept(*a)) == less && self.kept(*a) != self.kept(*b);
                Ok(*rest.iter().fold(first, |a, b| if better(a, b) { b } else { a }))
            }
            ("asin", [a]) => numbers().map(|()| turn(a.x.asin())),
            ("acos", [a]) => numbers().map(|()| turn(a.x.acos())),
            ("atan", [a]) => numbers().map(|()| turn(a.x.atan())),
            ("atan2", [a, b]) => Ok(turn(self.kept(*a).atan2(self.kept(*b)))),
            ("sqrt", [a]) => numbers().and_then(|()| bare(a.x.sqrt())),
            ("exp", [a]) => numbers().and_then(|()| bare(a.x.exp())),
            ("ln" | "log", [a]) => numbers().and_then(|()| bare(a.x.ln())),
            ("log10", [a]) => numbers().and_then(|()| bare(a.x.log10())),
            (
                "sin" | "cos" | "tan" | "abs" | "round" | "floor" | "ceil" | "min" | "max" | "asin" | "acos" | "atan"
                | "atan2" | "sqrt" | "exp" | "ln" | "log" | "log10",
                _,
            ) => Err(format!("{small} takes another number of numbers")),
            _ => Err(format!("Orrastra doesn't know \"{name}\"")),
        }
    }

    /// What stands in the brackets of a function. With a ; between them, a comma is a point.
    fn given(&mut self, function: &str) -> Result<Vec<Part>, String> {
        let mut deep = 0;
        let mut inner = self.t[self.at..].iter().take_while(|c| {
            deep += i32::from(**c == '(') - i32::from(**c == ')');
            deep >= 0
        });
        let parts = !inner.any(|c| *c == ';');
        let own = self.unit;
        let angle = matches!(function, "sin" | "cos" | "tan");
        if angle && own.kept != "°" {
            self.unit = Unit::plain("°");
        }
        let before = std::mem::replace(&mut self.parts, parts);
        self.deeper()?;
        let mut all = vec![];
        loop {
            let mut x = self.sum()?;
            if angle {
                x = Part::bare(self.kept(x).to_radians());
            }
            all.push(x);
            match self.peek() {
                Some(',' | ';') => self.at += 1,
                _ => break,
            }
        }
        self.deep -= 1;
        (self.unit, self.parts) = (own, before);
        self.close()?;
        Ok(all)
    }
}

/// sin(180) is 0, and sin(30) a half.
fn clean(x: f64) -> f64 {
    let round = (x * 1e15).round() / 1e15;
    if x.abs() < 1e6 { round } else { f64::NAN }
}

/// Moves the digit right of the cursor up or down, and carries on into the one before it. Gives the new text and where the
/// cursor is then.
pub(crate) fn roll(text: &str, cursor: usize, up: bool) -> Option<(String, usize)> {
    let part = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',');
    let digit = |i: usize| text.as_bytes().get(i).is_some_and(u8::is_ascii_digit);
    // behind the last digit it is that one that counts; on the point, the next
    let at = [cursor, cursor + 1]
        .into_iter()
        .find(|i| digit(*i) && text[cursor..*i].chars().all(part));
    let at = at.or(cursor.checked_sub(1).filter(|i| digit(*i)))?;
    let start = text[..at]
        .rfind(|c| !part(c))
        .map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
    let end = text[at..].find(|c| !part(c)).map_or(text.len(), |i| at + i);
    let number = &text[start..end];
    // "1..5" and "1.5.2" are no numbers
    if number.matches(['.', ',']).count() > 1 {
        return None;
    }
    let point = number.find(['.', ',']).unwrap_or(number.len());
    let places = number.len().saturating_sub(point + 1);
    let mut minus = text[..start].ends_with('-')
        && !text[..start - 1]
            .trim_end()
            .ends_with(|c: char| c.is_alphanumeric() || c == ')');
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    let value: i128 = digits.parse().ok()?;
    let place = number[at - start + 1..].chars().filter(char::is_ascii_digit).count() as u32;
    let step = 10i128.checked_pow(place)?;
    let value = if minus { -value } else { value } + if up { step } else { -step };
    let head = &text[..start - usize::from(minus)];
    minus = value < 0;
    let mut new = format!("{:0width$}", value.abs(), width = digits.len());
    if places > 0 || point < number.len() {
        new.insert(new.len() - places, if number.contains(',') { ',' } else { '.' });
    }
    let sign = if minus { "-" } else { "" };
    let from_end = text.len() - at;
    let new = format!("{head}{sign}{new}{}", &text[end..]);
    let cursor = new.len() - from_end;
    Some((new, cursor))
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Unit = Unit::plain("m");

    #[test]
    fn typed_texts_give_the_right_numbers() {
        let cm = Unit { shown: "cm", ..M };
        let feet = Unit { shown: "ft", ..M };
        let (turn, none, speed) = (Unit::plain("°"), Unit::plain(""), Unit::plain("m/s"));
        let radians = Unit { shown: "rad", ..turn };
        let model = Unit { scale: 0.01, ..M }; // a meter is drawn as a centimeter
        for (text, unit, x) in [
            ("5mm", M, 0.005),
            ("1m 20cm + 5mm", M, 1.205),
            ("５．５ｃｍ", M, 0.055),
            ("5 mm", M, 0.005),
            ("7um", M, 7e-6),
            ("1,5", M, 1.5),
            ("1.5", M, 1.5),
            (",5", M, 0.5),
            ("0,125", M, 0.125),
            ("1,5 cm", M, 0.015),
            ("2", cm, 0.02),
            ("2 m", cm, 2.0),
            ("2 + 1 m", cm, 1.02),
            ("5'6\"", M, 1.6764),
            ("5'6", M, 1.6764),
            ("5’ 6”", M, 1.6764),
            ("3 1/2in", M, 0.0889),
            ("5' 6 1/2\"", M, 1.6891),
            ("1m 20cm", M, 1.2),
            ("1m20cm5mm", M, 1.205),
            ("-1m 20cm", M, -1.2),
            ("2ft+3in", M, 0.6858),
            ("1/2in", M, 0.0127),
            ("1/2 in", feet, 0.0127),
            ("3", feet, 0.9144),
            ("2 * 3cm", M, 0.06),
            ("10cm/4", M, 0.025),
            ("6 m / 2 m", M, 3.0),
            ("1 yd", M, 0.9144),
            ("1mi", M, 1609.344),
            ("5 cm", model, 5.0),
            ("1", model, 100.0),
            ("1/3", none, 1.0 / 3.0),
            ("2*(1+0.5)", none, 3.0),
            ("-2**2", none, -4.0),
            ("2^3^2", none, 512.0),
            ("7 % 3", none, 1.0),
            ("50%", none, 0.5),
            ("1e3", none, 1000.0),
            ("1.5E-2", none, 0.015),
            ("=sqrt(2)*Sqrt(2)", none, 2.0),
            ("sin(30)", none, 0.5),
            ("cos(pi rad)", none, -1.0),
            ("asin(0.5)", turn, 30.0),
            ("min(3, 1cm)", M, 0.01),
            ("max(1,2)", none, 2.0),
            ("max(1,5; 2,5)", none, 2.5),
            ("round(2.6)", none, 3.0),
            ("90", turn, 90.0),
            ("pi", radians, 180.0),
            ("180°", radians, 180.0),
            ("1 turn + 90", turn, 450.0),
            ("5 m/s", speed, 5.0),
            ("0,1+0,2", none, 0.1 + 0.2),
        ] {
            let Ok(Entry::To(is)) = reckon(text, &unit) else {
                panic!("{text}: {:?}", reckon(text, &unit));
            };
            assert!((is - x).abs() <= x.abs() * 1e-15, "{text} is {is}, not {x}");
        }
        assert_eq!(reckon("+=5mm", &M), Ok(Entry::Add(0.005)));
        assert_eq!(reckon("-= 5", &cm), Ok(Entry::Add(-0.05)));
        assert_eq!(reckon("R30", &turn), Ok(Entry::Add(30.0)));
        assert_eq!(reckon("R-30", &turn), Ok(Entry::Add(-30.0)));
        assert_eq!(reckon("*2", &cm), Ok(Entry::Times(2.0)));
        assert_eq!(reckon("/=4", &cm), Ok(Entry::Times(0.25)));
        assert_eq!(reckon("*50%", &M), Ok(Entry::Times(0.5)));
        assert_eq!(reckon("-5", &M), Ok(Entry::To(-5.0)));
    }

    #[test]
    fn what_can_not_be_read_is_said_and_never_guessed() {
        let none = Unit::plain("");
        for (text, unit, why) in [
            ("1,000", M, "Is 1,000 meant as 1000 or 1.000?"),
            ("1,234.5", M, "thousands"),
            ("1.234.567", M, "thousands"),
            ("5 kg", M, "This is a length, and kg is a weight"),
            ("5 mm", none, "no unit"),
            ("5 blob", M, "doesn't know \"blob\""),
            ("1m 20", M, "Give it a unit"),
            ("20cm 1m", M, "Write a sign"),
            ("1 2", M, "between two numbers"),
            ("1 1/2", M, "between two numbers"),
            ("2 pi", none, "Write a *"),
            ("2m * 3m", M, "Only one"),
            ("1/0", M, "divides by zero"),
            ("/0", M, "divides by zero"),
            ("sqrt(-1)", none, "no number"),
            ("9e999", none, "too big"),
            ("/1e-320", none, "too big"),
            ("(1+2", none, ") is missing"),
            ("1+2)", none, "too many"),
            ("1+", none, "missing at the end"),
            ("", none, "Type a number"),
            ("hello", none, "doesn't know"),
        ] {
            let said = reckon(text, &unit).expect_err(text);
            assert!(said.contains(why), "{text}: {said}");
        }
        // a damaged clipboard or a cat on the keys must not take the window along
        for text in ["(", "-", "sin(", "^2^"] {
            for many in [200, 20_000] {
                assert!(reckon(&text.repeat(many), &none).is_err());
            }
        }
    }

    #[test]
    fn a_row_of_numbers_is_read_however_it_is_written() {
        for (text, all) in [
            ("(1, 2, 3)", vec![1.0, 2.0, 3.0]),
            ("[1,2,3]", vec![1.0, 2.0, 3.0]),
            ("1 2 3", vec![1.0, 2.0, 3.0]),
            ("Vector((1.0, 2.0, 3.0))", vec![1.0, 2.0, 3.0]),
            ("1\t2\t3", vec![1.0, 2.0, 3.0]),
            ("1,5 2,5 3,5", vec![1.5, 2.5, 3.5]),
            ("1,5; 2; 3 cm", vec![1.5, 2.0, 0.03]),
            ("1 m, 20 cm, 5 mm", vec![1.0, 0.2, 0.005]),
        ] {
            assert_eq!(reckon_all(text, &M), Some(all), "{text}");
        }
        for text in ["1,5", "1 m 20 cm", "1 + 2", "(1+2)", "5", "a b c"] {
            assert_eq!(reckon_all(text, &M), None, "{text}");
        }
    }

    #[test]
    fn numbers_are_shown_so_that_they_can_be_typed_back() {
        let split = Unit { split: true, ..M };
        let feet = Unit { shown: "ft", ..split };
        for (unit, x, shown) in [
            (M, 0.5, "0.500 m"),
            (M, -0.0001, "-0.0001 m"),
            (M, -0.0, "0.000 m"),
            (Unit { shown: "mm", ..M }, 0.005, "5.000 mm"),
            (Unit { shown: "in", ..M }, 0.0254, "1.000 in"),
            (Unit { shown: "", ..M }, 2.0, "2.000"),
            (Unit::plain("°"), 90.0, "90.000°"),
            (split, 1.2, "1 m 20 cm"),
            (split, -1.205, "-(1 m 20.5 cm)"),
            (split, 0.05, "5 cm"),
            (split, 2.0, "2 m"),
            (split, 0.9999999, "1 m"),
            (feet, 1.0668, "3' 6\""),
            (feet, -0.0254, "-1\""),
        ] {
            let text = unit.write(x, 3);
            assert_eq!(text, shown);
            let Ok(Entry::To(back)) = reckon(&text, &unit) else {
                panic!("{text} can't be typed");
            };
            assert!((back - x).abs() < 1e-6, "{text} gives {back}");
        }
    }

    #[test]
    fn a_digit_is_rolled_and_carries() {
        for (text, cursor, up, new, then) in [
            ("1.25", 2, true, "1.35", 2),
            ("1.95", 2, true, "2.05", 2),
            ("9.5", 0, true, "10.5", 1),
            ("0.05", 0, false, "-0.95", 1),
            ("12", 2, true, "13", 1),
            ("2 + 19 cm", 5, true, "2 + 20 cm", 5),
            ("-1,5", 3, true, "-1,4", 3),
        ] {
            assert_eq!(roll(text, cursor, up), Some((new.into(), then)), "{text}");
        }
        assert_eq!(roll("pi", 1, true), None);
        // with two points it is no number, and rolling it once ended the program
        for (text, cursor) in [("1...", 0), ("8,,", 1), (".,0", 1), ("1.5.2", 0)] {
            assert_eq!(roll(text, cursor, false), None, "{text}");
        }
    }
}

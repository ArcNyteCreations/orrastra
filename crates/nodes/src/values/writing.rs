// SPDX-License-Identifier: GPL-3.0-or-later
//! Numbers as text, by the short codes that Python has for it (`{:.2f}`, `{:04}`), which old scenes are full of.

use anyhow::{Result, anyhow, bail, ensure};

/// What a text can be filled in with.
#[derive(Clone, Copy, Debug)]
pub(super) enum Item<'a> {
    Number(f64),
    Text(&'a str),
}

/// The parts of a code: `[[fill]align][sign][#][0][width][,_][.digits][type]`.
struct Code {
    fill: char,
    align: Option<char>,
    sign: Option<char>,
    /// `#`: with 0x in front, or with the point and its zeros.
    long: bool,
    width: usize,
    group: Option<char>,
    digits: Option<usize>,
    kind: Option<char>,
}

impl Code {
    fn read(text: &str) -> Option<Code> {
        let all: Vec<char> = text.chars().collect();
        let is_align = |c: Option<&char>| c.is_some_and(|c| "<>=^".contains(*c));
        let mut code = Code {
            fill: ' ',
            align: None,
            sign: None,
            long: false,
            width: 0,
            group: None,
            digits: None,
            kind: None,
        };
        let mut at = 0;
        if is_align(all.get(1)) {
            (code.fill, code.align, at) = (all[0], Some(all[1]), 2);
        } else if is_align(all.first()) {
            (code.align, at) = (Some(all[0]), 1);
        }
        let filled = at == 2;
        let mut next = |of: &str| {
            let found = all.get(at).copied().filter(|c| of.contains(*c));
            at += usize::from(found.is_some());
            found
        };
        code.sign = next("-+ ");
        code.long = next("#").is_some();
        if next("0").is_some() {
            if !filled {
                code.fill = '0';
            }
            code.align = code.align.or(Some('0')); // the end for text, behind the sign for numbers
        }
        let number = |next: &mut dyn FnMut(&str) -> Option<char>| {
            let mut found = None;
            for _ in 0..3 {
                let Some(digit) = next("0123456789") else { break };
                found = Some(found.unwrap_or(0) * 10 + digit as usize - '0' as usize);
            }
            found
        };
        code.width = number(&mut next).unwrap_or(0);
        code.group = next(",_");
        if next(".").is_some() {
            code.digits = Some(number(&mut next)?);
        }
        code.kind = next("bcdeEfFgGnosxX%");
        (at == all.len() && code.width <= 200).then_some(code)
    }

    /// With its sign and to its width. What is in front of the digits stays in front of the zeros.
    fn placed(&self, minus: bool, front: &str, digits: &str, behind: &str, by: usize) -> String {
        let sign = match (minus, self.sign) {
            (true, _) => "-",
            (_, Some('+')) => "+",
            (_, Some(' ')) => " ",
            _ => "",
        };
        let align = match self.align {
            None => '>',
            Some('0') => '=',
            Some(align) => align,
        };
        let mut digits = digits.to_string();
        if let Some(mark) = self.group {
            let room = self
                .width
                .saturating_sub(sign.len() + front.len() + behind.chars().count());
            let zeros = self.fill == '0' && align == '=';
            while zeros && digits.len() + (digits.len() - 1) / by < room {
                digits.insert(0, '0');
            }
            let from = digits.len();
            digits = digits
                .chars()
                .enumerate()
                .flat_map(|(i, c)| {
                    let new = i > 0 && (from - i).is_multiple_of(by);
                    new.then_some(mark).into_iter().chain([c])
                })
                .collect();
        }
        if align == '=' {
            let long = sign.len() + front.len() + digits.len() + behind.chars().count();
            let fill = String::from(self.fill).repeat(self.width.saturating_sub(long));
            return format!("{sign}{front}{fill}{digits}{behind}");
        }
        self.wide(&format!("{sign}{front}{digits}{behind}"), align)
    }

    fn wide(&self, text: &str, align: char) -> String {
        let room = self.width.saturating_sub(text.chars().count());
        let left = match align {
            '<' => 0,
            '^' => room / 2,
            _ => room,
        };
        let fill = |many| String::from(self.fill).repeat(many);
        format!("{}{text}{}", fill(left), fill(room - left))
    }

    fn text(&self, text: &str) -> Option<String> {
        let fits = matches!(self.kind, None | Some('s'))
            && self.sign.is_none()
            && !self.long
            && self.group.is_none()
            && self.align != Some('=');
        let cut: String = text.chars().take(self.digits.unwrap_or(usize::MAX)).collect();
        let align = self.align.filter(|a| *a != '0').unwrap_or('<');
        fits.then(|| self.wide(&cut, align))
    }

    /// A whole number of any size that a value can have.
    fn whole(&self, x: f64) -> Option<String> {
        let (minus, x) = (x < 0.0, x.abs() as u128);
        let kind = self.kind.unwrap_or('d');
        let (front, digits, by) = match kind {
            'd' | 'n' => ("", x.to_string(), 3),
            'b' => ("0b", format!("{x:b}"), 4),
            'o' => ("0o", format!("{x:o}"), 4),
            'x' => ("0x", format!("{x:x}"), 4),
            'X' => ("0X", format!("{x:X}"), 4),
            'c' if !minus && self.sign.is_none() && !self.long && self.group.is_none() => {
                let letter = char::from_u32(u32::try_from(x).ok()?)?;
                return self
                    .digits
                    .is_none()
                    .then(|| self.placed(false, "", &letter.to_string(), "", 3));
            }
            _ => return None,
        };
        let fits =
            self.digits.is_none() && (self.group != Some(',') || kind == 'd') && !(self.group.is_some() && kind == 'n');
        fits.then(|| self.placed(minus, if self.long { front } else { "" }, &digits, "", by))
    }

    fn real(&self, x: f64) -> Option<String> {
        if self.group.is_some() && self.kind == Some('n') {
            return None;
        }
        if matches!(self.kind, Some('b' | 'c' | 'd' | 'o' | 's' | 'x' | 'X')) {
            return None;
        }
        let big = matches!(self.kind, Some('E' | 'F' | 'G'));
        let cased = |text: String| if big { text.to_uppercase() } else { text };
        let percent = if self.kind == Some('%') { "%" } else { "" };
        if !x.is_finite() {
            let word = cased(if x.is_nan() { "nan" } else { "inf" }.into());
            let plain = Code { group: None, ..*self };
            return Some(plain.placed(x < 0.0, "", &word, percent, 3));
        }
        let (minus, x) = (x.is_sign_negative(), x.abs());
        let digits = self.digits;
        let text = match self.kind {
            Some('f' | 'F') => fixed(x, digits.unwrap_or(6), self.long),
            Some('%') => fixed(x * 100.0, digits.unwrap_or(6), self.long),
            Some('e' | 'E') => powered(x, digits.unwrap_or(6), self.long),
            Some('g' | 'G' | 'n') => short(x, digits.unwrap_or(6).max(1), self.long, false),
            None => match digits {
                Some(digits) => short(x, digits.max(1), self.long, true),
                None => match plain(x).split_once('e') {
                    Some((number, power)) if self.long && !number.contains('.') => format!("{number}.e{power}"),
                    _ => plain(x),
                },
            },
            _ => return None,
        };
        let text = cased(text);
        let cut = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
        Some(self.placed(minus, "", &text[..cut], &format!("{}{percent}", &text[cut..]), 3))
    }
}

fn fixed(x: f64, digits: usize, long: bool) -> String {
    let point = if long && digits == 0 { "." } else { "" };
    format!("{x:.digits$}{point}")
}

/// 1.5e+02
fn powered(x: f64, digits: usize, long: bool) -> String {
    let made = format!("{x:.digits$e}");
    let (number, power) = made.split_once('e').expect("a power");
    let point = if long && digits == 0 { "." } else { "" };
    format!("{number}{point}{}", power_of(power.parse().expect("a whole number")))
}

fn power_of(power: i32) -> String {
    format!("e{}{:02}", if power < 0 { '-' } else { '+' }, power.abs())
}

/// With so many digits that count, as a power of ten where that is shorter. `real`: at least one digit behind the point.
fn short(x: f64, digits: usize, long: bool, real: bool) -> String {
    let made = format!("{x:.*e}", digits - 1);
    let (number, power) = made.split_once('e').expect("a power");
    let power: i32 = power.parse().expect("a whole number");
    let trimmed = |text: &str| match text.contains('.') && !long {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text.to_string(),
    };
    let most = digits as i32 - i32::from(real);
    if power < -4 || power >= most {
        let point = if long && digits == 1 { "." } else { "" };
        return format!("{}{point}{}", trimmed(number), power_of(power));
    }
    let behind = (digits as i32 - 1 - power).max(0) as usize;
    let made = trimmed(&fixed(x, behind, long));
    if real && !made.contains('.') { made + ".0" } else { made }
}

/// As few digits as tell it from every other number of 64 bits.
pub(super) fn plain(x: f64) -> String {
    if !x.is_finite() {
        let sign = if x < 0.0 { "-" } else { "" };
        return format!("{sign}{}", if x.is_nan() { "nan" } else { "inf" });
    }
    let made = format!("{x:e}");
    let (number, power) = made.split_once('e').expect("a power");
    let power: i32 = power.parse().expect("a whole number");
    match power {
        -4..16 => {
            let made = x.to_string();
            if made.contains('.') { made } else { made + ".0" }
        }
        _ => format!("{number}{}", power_of(power)),
    }
}

fn written(item: Item, how: &str) -> Result<String> {
    let code = Code::read(how)
        .ok_or_else(|| anyhow!("\"{how}\" is no way to write a number; .2f gives two digits behind the point"))?;
    let made = match item {
        Item::Text(text) => code.text(text),
        Item::Number(x) => {
            let is_plain = code.digits.is_none() && !matches!(code.kind, Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%'));
            let as_whole = matches!(code.kind, Some('b' | 'c' | 'd' | 'o' | 'x' | 'X'));
            match x.is_finite() && (as_whole || is_plain && x == x.trunc()) {
                true => code.whole(x.trunc()),
                false => code.real(x),
            }
        }
    };
    made.ok_or_else(|| anyhow!("{item:?} can't be written as \"{how}\""))
}

/// The text with each `{}` filled in: in turn, by number (`{0}`) or by the name of a number (`{a}`). `{a:.2f}` also says how.
pub(crate) fn filled(form: &str, numbers: &[(&str, f64)], texts: &[&str]) -> Result<String> {
    let mut items: Vec<Item> = numbers.iter().map(|(_, x)| Item::Number(*x)).collect();
    items.extend(texts.iter().map(|text| Item::Text(text)));
    let (mut made, mut turn, mut rest) = (String::new(), 0, form);
    while let Some(at) = rest.find(['{', '}']) {
        made += &rest[..at];
        rest = &rest[at..];
        let sign = &rest[..1];
        if rest[1..].starts_with(sign) {
            made += sign;
            rest = &rest[2..];
            continue;
        }
        // up to its end, with one : in it at the most
        let end = rest[1..].find(['{', '}']).map(|i| i + 1);
        let end = end.filter(|end| sign == "{" && rest[*end..].starts_with('}'));
        let Some(end) = end else {
            bail!("There is a {sign} alone in the text; write {sign}{sign} for the sign itself");
        };
        let (key, how) = rest[1..end].split_once(':').unwrap_or((&rest[1..end], ""));
        ensure!(!how.contains(':'), "\"{how}\" is no way to write a number");
        let key = key.trim();
        let i = if key.is_empty() {
            turn += 1;
            turn - 1
        } else if key.bytes().all(|b| b.is_ascii_digit()) {
            key.parse().unwrap_or(usize::MAX - 1)
        } else {
            let found = numbers.iter().position(|(name, _)| *name == key);
            found.ok_or_else(|| anyhow!("Nothing is called \"{key}\" here; use {{}}, {{0}} or {{a}}"))?
        };
        let item = items
            .get(i)
            .ok_or_else(|| anyhow!("The text wants {} things, and {} are wired in", i + 1, items.len()))?;
        made += &written(*item, how)?;
        rest = &rest[end + 1..];
    }
    Ok(made + rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Python 3.13 answers.
    #[test]
    fn numbers_are_written_as_python_does() {
        include_str!("writing.tsv").lines().for_each(|line| {
            let [x, how, want] = line.split('\t').collect::<Vec<_>>()[..] else {
                panic!("{line}")
            };
            let item = x.parse().map_or(Item::Text(x), Item::Number);
            let made = written(item, how).unwrap_or_else(|_| "refused".into());
            assert_eq!(made, want, "{x} as {how:?}");
        });
    }
}

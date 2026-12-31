// SPDX-License-Identifier: GPL-3.0-or-later
//! Cuts a text into its words.

use anyhow::{Result, bail, ensure};

#[derive(Clone, Debug, PartialEq)]
pub enum Word {
    /// Whole, unless it has a point or an exponent, or is too big.
    Whole(i128),
    Real(f64),
    Text(String),
    Name(String),
    /// `@name`
    Attribute(String),
    /// `$name`
    Input(String),
    /// Of the grammar: `if`, `and`, `not`.
    Key(&'static str),
    Sign(&'static str),
    Line,
    In,
    Out,
    End,
}

const KEYS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal",
    "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

/// Longer ones first.
const SIGNS: &[&str] = &[
    "**=", "//=", ">>=", "<<=", "...", "**", "//", "<<", ">>", "<=", ">=", "==", "!=", "->", "+=", "-=", "*=", "/=",
    "%=", "&=", "|=", "^=", ":=", "(", ")", "[", "]", "{", "}", ",", ":", ".", ";", "=", "+", "-", "*", "/", "%", "&",
    "|", "^", "~", "<", ">", "@", "!",
];

/// The words of a text, each with its line. `lines`: lines and how far they are set in mean something; else the text is one line.
pub fn words(text: &str, lines: bool) -> Result<Vec<(Word, u32)>> {
    let mut all: Vec<(Word, u32)> = vec![];
    let mut set_in = vec![[0, 0]];
    let (mut line, mut open, mut fresh) = (1, 0u32, lines);
    let mut rest = text;
    loop {
        if fresh {
            // how far it is set in: once with a tab up to the next 8, once with a tab as 1, which must say the same
            let (mut wide, mut narrow) = (0, 0);
            loop {
                match rest.as_bytes().first() {
                    Some(b' ') => (wide, narrow) = (wide + 1, narrow + 1),
                    Some(b'\t') => (wide, narrow) = (wide / 8 * 8 + 8, narrow + 1),
                    Some(b'\x0c') => (wide, narrow) = (0, 0),
                    _ => break,
                }
                rest = &rest[1..];
            }
            fresh = false;
            if !rest.starts_with(['\n', '\r', '#']) && !rest.is_empty() {
                let last = *set_in.last().expect("the first line");
                let odd = "the lines are set in with tabs and spaces mixed";
                if wide == last[0] {
                    ensure!(narrow == last[1], "line {line}: {odd}");
                } else if wide > last[0] {
                    ensure!(narrow > last[1], "line {line}: {odd}");
                    ensure!(set_in.len() < 100, "line {line}: it is set in too deep");
                    set_in.push([wide, narrow]);
                    all.push((Word::In, line));
                } else {
                    while set_in.last().is_some_and(|x| x[0] > wide) {
                        set_in.pop();
                        all.push((Word::Out, line));
                    }
                    ensure!(
                        set_in.last() == Some(&[wide, narrow]),
                        "line {line}: it is not set in like any line before it"
                    );
                }
            }
        }
        let Some(first) = rest.chars().next() else { break };
        match first {
            ' ' | '\t' | '\x0c' => rest = &rest[1..],
            '#' => rest = &rest[rest.find(['\n', '\r']).unwrap_or(rest.len())..],
            '\n' | '\r' => {
                rest = rest.strip_prefix("\r\n").unwrap_or_else(|| &rest[1..]);
                if open == 0 {
                    if all
                        .last()
                        .is_some_and(|(w, _)| !matches!(w, Word::Line | Word::In | Word::Out))
                    {
                        all.push((Word::Line, line));
                    }
                    fresh = lines;
                }
                line += 1;
            }
            '\\' => {
                let next = &rest[1..];
                let after = next.strip_prefix("\r\n").or_else(|| next.strip_prefix(['\n', '\r']));
                match after {
                    Some(after) if !after.is_empty() => rest = after,
                    _ => bail!("line {line}: a \\ only goes at the end of a line"),
                }
                line += 1;
            }
            '0'..='9' => all.push((number(&mut rest).map_err(|e| e.context(line_of(line)))?, line)),
            '.' if rest[1..].starts_with(|c: char| c.is_ascii_digit()) => {
                all.push((number(&mut rest).map_err(|e| e.context(line_of(line)))?, line));
            }
            '"' | '\'' => {
                let from = line;
                all.push((string(&mut rest, &mut line, false)?, from));
            }
            '@' | '$' if name_at(&rest[1..]) > 0 => {
                let long = name_at(&rest[1..]);
                let name = rest[1..=long].to_string();
                let word = if first == '@' {
                    Word::Attribute(name)
                } else {
                    Word::Input(name)
                };
                all.push((word, line));
                rest = &rest[1 + long..];
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                let name = &rest[..name_at(rest)];
                rest = &rest[name.len()..];
                if rest.starts_with(['"', '\'']) {
                    match &*name.to_ascii_lowercase() {
                        "r" => {
                            let from = line;
                            all.push((string(&mut rest, &mut line, true)?, from));
                            continue;
                        }
                        "u" => continue,
                        "b" | "br" | "rb" | "f" | "fr" | "rf" => {
                            bail!("line {line}: only plain text goes in quotes")
                        }
                        _ => {}
                    }
                }
                all.push(match KEYS.binary_search(&name) {
                    Ok(i) => (Word::Key(KEYS[i]), line),
                    Err(_) => (Word::Name(name.into()), line),
                });
            }
            other => {
                let Some(sign) = SIGNS.iter().find(|s| rest.starts_with(**s)) else {
                    bail!("line {line}: {other:?} can't be used here");
                };
                match *sign {
                    "(" | "[" | "{" => open += 1,
                    ")" | "]" | "}" => open = open.saturating_sub(1),
                    _ => {}
                }
                all.push((Word::Sign(sign), line));
                rest = &rest[sign.len()..];
            }
        }
    }
    if lines && all.last().is_some_and(|(w, _)| !matches!(w, Word::Line | Word::Out)) {
        all.push((Word::Line, line));
    }
    all.extend(set_in[1..].iter().map(|_| (Word::Out, line)));
    all.push((Word::End, line));
    Ok(all)
}

fn line_of(line: u32) -> String {
    format!("line {line}")
}

/// How long the name is that a text starts with.
fn name_at(text: &str) -> usize {
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        return 0;
    }
    let end = text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    end.unwrap_or(text.len())
}

/// Digits, with a `_` between two of them where somebody likes one.
fn digits(text: &str, base: u32) -> usize {
    let (mut long, mut last) = (0, true);
    for c in text.bytes() {
        let digit = char::from(c).is_digit(base);
        if !digit && (c != b'_' || last) {
            break;
        }
        (long, last) = (long + 1, !digit);
    }
    long - usize::from(long > 0 && last)
}

fn number(rest: &mut &str) -> Result<Word> {
    let text = *rest;
    let bases = [("0x", 16), ("0o", 8), ("0b", 2)];
    let based = bases
        .iter()
        .find(|(s, _)| text.get(..2).is_some_and(|t| t.eq_ignore_ascii_case(s)));
    let (word, long) = if let Some((_, base)) = based {
        let from = 2 + usize::from(text[2..].starts_with('_'));
        let long = digits(&text[from..], *base);
        ensure!(long > 0, "a number is missing after {}", &text[..2]);
        let plain = text[from..from + long].replace('_', "");
        let word = match i128::from_str_radix(&plain, *base) {
            Ok(x) if x < BIGGEST => Word::Whole(x),
            _ => {
                let digit = |c: char| f64::from(c.to_digit(*base).unwrap_or(0));
                Word::Real(plain.chars().fold(0.0, |sum, c| sum * f64::from(*base) + digit(c)))
            }
        };
        (word, from + long)
    } else {
        let mut long = digits(text, 10);
        let mut whole = true;
        if text[long..].starts_with('.') {
            whole = false;
            long += 1;
            long += digits(&text[long..], 10);
        }
        if text[long..].starts_with(['e', 'E']) {
            let sign = usize::from(text[long + 1..].starts_with(['+', '-']));
            let exponent = digits(&text[long + 1 + sign..], 10);
            if exponent > 0 {
                whole = false;
                long += 1 + sign + exponent;
            }
        }
        let plain = text[..long].replace('_', "");
        ensure!(
            !whole || !plain.starts_with('0') || plain.trim_matches('0').is_empty(),
            "a whole number can't start with 0"
        );
        let word = match plain.parse::<i128>() {
            Ok(x) if whole && x < BIGGEST => Word::Whole(x),
            _ => Word::Real(plain.parse()?),
        };
        (word, long)
    };
    *rest = &text[long..];
    let next = &rest[..name_at(rest)];
    let joined = ["and", "else", "for", "if", "in", "is", "not", "or"];
    ensure!(
        next.is_empty() && !rest.starts_with(|c: char| c.is_ascii_digit() || c == '_')
            || joined.iter().any(|key| next.starts_with(key)),
        "{:?} is not a number",
        &text[..long + next.len()]
    );
    Ok(word)
}

/// Whole numbers stay below this, so that one more step with them can't run over.
pub const BIGGEST: i128 = 1 << 126;

fn string(rest: &mut &str, line: &mut u32, raw: bool) -> Result<Word> {
    let (text, from) = (*rest, *line);
    let quote = &text[..1];
    let long = [quote; 3].concat();
    let end = if text.starts_with(&long) { &*long } else { quote };
    let mut left = &text[end.len()..];
    let mut made = String::new();
    loop {
        if let Some(after) = left.strip_prefix(end) {
            *rest = after;
            return Ok(Word::Text(made));
        }
        let mut chars = left.chars();
        let next = chars.next();
        left = chars.as_str();
        match next {
            None => bail!("line {from}: the quotes are never closed"),
            Some('\n') if end.len() == 1 => bail!("line {from}: the quotes are never closed"),
            Some('\n') => {
                *line += 1;
                made.push('\n');
            }
            Some('\\') => {
                let Some(c) = chars.next() else {
                    bail!("line {from}: the quotes are never closed")
                };
                left = chars.as_str();
                *line += u32::from(c == '\n');
                match c {
                    _ if raw => made.extend(['\\', c]),
                    '\n' => {}
                    'n' => made.push('\n'),
                    't' => made.push('\t'),
                    'r' => made.push('\r'),
                    '\\' | '\'' | '"' => made.push(c),
                    _ => made.extend(['\\', c]),
                }
            }
            Some(c) => made.push(c),
        }
    }
}

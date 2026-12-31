// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds what belongs together in the words of a text, by Python's rules.

use anyhow::{Result, bail, ensure};

use super::words::{Word, words};

/// A piece of an expression. Its parts stand before it in the list, and are named by their place there.
#[derive(Debug)]
pub enum Piece {
    Whole(i128),
    Real(f64),
    Yes(bool),
    Text(String),
    Name(String),
    Attribute(String),
    Input(String),
    Call(String, Vec<usize>),
    /// `.x`
    Component(usize, String),
    Negate(usize),
    /// `+x`
    Same(usize),
    Not(usize),
    Two(Sum, usize, usize),
    All(Vec<usize>),
    Any(Vec<usize>),
    /// Each with the next one.
    Compare(Vec<Test>, Vec<usize>),
    /// The test, then what counts if it holds and if it doesn't.
    Choose([usize; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sum {
    Add,
    Subtract,
    Multiply,
    Divide,
    DivideDown,
    Modulo,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Test {
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
}

/// Pieces, each with its line. The last of an expression is the whole of it.
pub type Pieces = Vec<(Piece, u32)>;

/// A line of Point Code. Expressions are the places of their first piece and behind their last.
#[derive(Debug)]
pub enum Step {
    Set {
        /// The attribute or name that changes, and which part of it.
        what: Target,
        part: Option<String>,
        /// The sum it does with what was there, for `+=`.
        with: Option<Sum>,
        value: std::ops::Range<usize>,
        line: u32,
    },
    If {
        test: std::ops::Range<usize>,
        yes: Vec<Step>,
        no: Vec<Step>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Attribute(String),
    Name(String),
}

/// How deep pieces may stand in each other. Each level is a few calls of the reader, which have to fit on a small stack.
const DEEPEST: u32 = 200;
/// Of ifs in ifs. The old app has the same.
const DEEPEST_IF: u32 = 8;

struct Reader {
    words: Vec<(Word, u32)>,
    at: usize,
    pieces: Pieces,
    deep: u32,
}

/// One expression and nothing else.
pub fn expression(text: &str) -> Result<Pieces> {
    let mut reader = Reader::new(words(text.trim(), false)?);
    reader.test()?;
    while matches!(reader.peek(), Word::Line) {
        reader.at += 1;
    }
    ensure!(*reader.peek() == Word::End, reader.unexpected());
    Ok(reader.pieces)
}

/// Lines of Point Code, and the pieces of all their expressions.
pub fn code(text: &str) -> Result<(Vec<Step>, Pieces)> {
    let mut reader = Reader::new(words(text, true)?);
    let mut steps = vec![];
    while *reader.peek() != Word::End {
        reader.statement(&mut steps, 0)?;
    }
    Ok((steps, reader.pieces))
}

/// How tightly things hold together.
const ANY: u8 = 1;
const ALL: u8 = 2;
const NOT: u8 = 3;
const TEST: u8 = 4;
const ADD: u8 = 5;
const TIMES: u8 = 6;
const SIGN: u8 = 7;
const POWER: u8 = 8;

impl Reader {
    fn new(words: Vec<(Word, u32)>) -> Reader {
        Reader {
            words,
            at: 0,
            pieces: vec![],
            deep: 0,
        }
    }

    fn peek(&self) -> &Word {
        &self.words[self.at].0
    }

    fn line(&self) -> u32 {
        self.words[self.at].1
    }

    fn unexpected(&self) -> String {
        let line = self.line();
        match self.peek() {
            Word::End | Word::Line => format!("line {line}: something is missing at its end"),
            Word::In | Word::Out => format!("line {line}: it is not set in as it should be"),
            Word::Whole(_) | Word::Real(_) => format!("line {line}: a number can't stand there"),
            Word::Text(_) => format!("line {line}: a text can't stand there"),
            Word::Name(x) => format!("line {line}: {x:?} can't stand there"),
            Word::Attribute(x) => format!("line {line}: @{x} can't stand there"),
            Word::Input(x) => format!("line {line}: ${x} can't stand there"),
            Word::Key(x) | Word::Sign(x) => format!("line {line}: {x:?} can't stand there"),
        }
    }

    /// Takes a sign or a word of the grammar if it is next.
    fn takes(&mut self, what: &str) -> bool {
        let is = matches!(self.peek(), Word::Sign(x) | Word::Key(x) if *x == what);
        self.at += usize::from(is);
        is
    }

    fn needs(&mut self, what: &str) -> Result<()> {
        ensure!(self.takes(what), "{} ({what:?} is missing)", self.unexpected());
        Ok(())
    }

    fn put(&mut self, piece: Piece, line: u32) -> usize {
        self.pieces.push((piece, line));
        self.pieces.len() - 1
    }

    /// Goes one level deeper for a while.
    fn deeper<T>(&mut self, read: impl FnOnce(&mut Reader) -> Result<T>) -> Result<T> {
        self.deep += 1;
        ensure!(
            self.deep <= DEEPEST,
            "line {}: too much stands inside each other",
            self.line()
        );
        let made = read(self);
        self.deep -= 1;
        made
    }

    /// Any expression, with `a if test else b`.
    fn test(&mut self) -> Result<usize> {
        let line = self.line();
        let yes = self.level(ANY)?;
        if !self.takes("if") {
            return Ok(yes);
        }
        let test = self.level(ANY)?;
        self.needs("else")?;
        let no = self.deeper(Reader::test)?;
        Ok(self.put(Piece::Choose([test, yes, no]), line))
    }

    /// An expression whose parts hold together at least as tightly as this.
    fn level(&mut self, least: u8) -> Result<usize> {
        let line = self.line();
        let mut left = self.first(least)?;
        loop {
            let (level, sum) = match self.peek() {
                Word::Key("or") => (ANY, None),
                Word::Key("and") => (ALL, None),
                Word::Sign("<" | "<=" | ">" | ">=" | "==" | "!=") => (TEST, None),
                Word::Sign("+") => (ADD, Some(Sum::Add)),
                Word::Sign("-") => (ADD, Some(Sum::Subtract)),
                Word::Sign("*") => (TIMES, Some(Sum::Multiply)),
                Word::Sign("/") => (TIMES, Some(Sum::Divide)),
                Word::Sign("//") => (TIMES, Some(Sum::DivideDown)),
                Word::Sign("%") => (TIMES, Some(Sum::Modulo)),
                Word::Sign("**") => (POWER, Some(Sum::Power)),
                _ => return Ok(left),
            };
            if level < least {
                return Ok(left);
            }
            let piece = match (level, sum) {
                (POWER, Some(sum)) => {
                    self.at += 1;
                    let right = self.deeper(|r| r.level(SIGN))?; // the right one first
                    Piece::Two(sum, left, right)
                }
                (_, Some(sum)) => {
                    self.at += 1;
                    let right = self.level(level + 1)?;
                    Piece::Two(sum, left, right)
                }
                (TEST, None) => {
                    let (mut tests, mut all) = (vec![], vec![left]);
                    while let Some(test) = self.compares() {
                        tests.push(test);
                        all.push(self.level(TEST + 1)?);
                    }
                    Piece::Compare(tests, all)
                }
                _ => {
                    let key = if level == ANY { "or" } else { "and" };
                    let mut all = vec![left];
                    while self.takes(key) {
                        all.push(self.level(level + 1)?);
                    }
                    if level == ANY { Piece::Any(all) } else { Piece::All(all) }
                }
            };
            left = self.put(piece, line);
        }
    }

    fn compares(&mut self) -> Option<Test> {
        let Word::Sign(sign) = self.peek() else { return None };
        let test = match *sign {
            "<" => Test::Less,
            "<=" => Test::LessEqual,
            ">" => Test::Greater,
            ">=" => Test::GreaterEqual,
            "==" => Test::Equal,
            "!=" => Test::NotEqual,
            _ => return None,
        };
        self.at += 1;
        Some(test)
    }

    /// What an expression starts with.
    fn first(&mut self, least: u8) -> Result<usize> {
        let line = self.line();
        let word = self.peek().clone();
        self.at += 1;
        let piece = match word {
            Word::Key("not") if least <= NOT => Piece::Not(self.deeper(|r| r.level(NOT))?),
            Word::Sign("-") => Piece::Negate(self.deeper(|r| r.level(SIGN))?),
            Word::Sign("+") => Piece::Same(self.deeper(|r| r.level(SIGN))?),
            Word::Whole(x) => Piece::Whole(x),
            Word::Real(x) => Piece::Real(x),
            Word::Key("True") => Piece::Yes(true),
            Word::Key("False") => Piece::Yes(false),
            Word::Text(mut text) => {
                while let Word::Text(more) = self.peek() {
                    text.push_str(more);
                    self.at += 1;
                }
                Piece::Text(text)
            }
            Word::Name(name) if self.takes("(") => {
                let mut all = vec![];
                while !self.takes(")") {
                    all.push(self.deeper(Reader::test)?);
                    if !self.takes(",") {
                        self.needs(")")?;
                        break;
                    }
                }
                Piece::Call(name, all)
            }
            Word::Name(name) => Piece::Name(name),
            Word::Attribute(name) => Piece::Attribute(name),
            Word::Input(name) => Piece::Input(name),
            Word::Sign("(") => {
                let inside = self.deeper(Reader::test)?;
                self.needs(")")?;
                return self.behind(inside, line);
            }
            _ => {
                self.at -= 1;
                bail!(self.unexpected());
            }
        };
        let made = self.put(piece, line);
        self.behind(made, line)
    }

    /// The `.x` behind something.
    fn behind(&mut self, mut of: usize, line: u32) -> Result<usize> {
        while self.takes(".") {
            let Word::Name(name) = self.peek().clone() else {
                bail!(self.unexpected());
            };
            self.at += 1;
            of = self.put(Piece::Component(of, name), line);
        }
        Ok(of)
    }

    fn statement(&mut self, steps: &mut Vec<Step>, deep: u32) -> Result<()> {
        if self.takes("if") {
            let step = self.condition(deep)?;
            steps.push(step);
            return Ok(());
        }
        loop {
            self.simple(steps)?;
            if self.takes(";") && !matches!(self.peek(), Word::Line) {
                continue;
            }
            ensure!(matches!(self.peek(), Word::Line), self.unexpected());
            self.at += 1;
            return Ok(());
        }
    }

    fn whole(&mut self) -> Result<std::ops::Range<usize>> {
        let from = self.pieces.len();
        self.test()?;
        Ok(from..self.pieces.len())
    }

    /// Behind an `if` or an `elif`.
    fn condition(&mut self, deep: u32) -> Result<Step> {
        let line = self.line();
        ensure!(deep < DEEPEST_IF, "line {line}: too many ifs inside each other");
        let test = self.whole()?;
        let yes = self.block(deep + 1)?;
        let no = if self.takes("elif") {
            vec![self.condition(deep + 1)?]
        } else if self.takes("else") {
            self.block(deep + 1)?
        } else {
            vec![]
        };
        Ok(Step::If { test, yes, no })
    }

    fn block(&mut self, deep: u32) -> Result<Vec<Step>> {
        self.needs(":")?;
        let mut steps = vec![];
        if !matches!(self.peek(), Word::Line) {
            ensure!(
                !matches!(self.peek(), Word::Key("if")),
                "line {}: an if goes on a line of its own",
                self.line()
            );
            self.statement(&mut steps, deep)?;
            return Ok(steps);
        }
        self.at += 1;
        ensure!(
            *self.peek() == Word::In,
            "line {}: set in what the if does",
            self.line()
        );
        self.at += 1;
        while *self.peek() != Word::Out {
            self.statement(&mut steps, deep)?;
        }
        self.at += 1;
        Ok(steps)
    }

    fn simple(&mut self, steps: &mut Vec<Step>) -> Result<()> {
        const ONLY: &str = "write assignments (@name = ...) and ifs";
        let line = self.line();
        if self.takes("pass") {
            return Ok(());
        }
        let ends = matches!(self.words.get(self.at + 1), Some((Word::Line | Word::Sign(";"), _)));
        if ends && matches!(self.peek(), Word::Text(_) | Word::Whole(_) | Word::Real(_)) {
            self.at += 1; // a remark
            return Ok(());
        }
        let what = match self.peek().clone() {
            Word::Attribute(name) => Target::Attribute(name),
            Word::Name(name) => Target::Name(name),
            Word::Input(name) => bail!("line {line}: ${name} can't be changed here"),
            _ => bail!("line {line}: {ONLY}"),
        };
        self.at += 1;
        let part = if self.takes(".") {
            let Word::Name(part) = self.peek().clone() else {
                bail!(self.unexpected());
            };
            self.at += 1;
            Some(part)
        } else {
            None
        };
        let with = match self.peek() {
            Word::Sign("=") => None,
            Word::Sign("+=") => Some(Sum::Add),
            Word::Sign("-=") => Some(Sum::Subtract),
            Word::Sign("*=") => Some(Sum::Multiply),
            Word::Sign("/=") => Some(Sum::Divide),
            _ => bail!("line {line}: {ONLY}"),
        };
        self.at += 1;
        let value = self.whole()?;
        ensure!(
            !matches!(self.peek(), Word::Sign("=")),
            "line {line}: assign one thing at a time"
        );
        steps.push(Step::Set {
            what,
            part,
            with,
            value,
            line,
        });
        Ok(())
    }
}

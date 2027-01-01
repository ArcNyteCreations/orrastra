// SPDX-License-Identifier: GPL-3.0-or-later
//! Texts in a window: laid out with its fonts and icons, written letter by letter, with numbers that count.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use anyhow::Result;
use orrastra_geometry::random::Random;

use super::icons::{ICONS as DRAWN, icon, named};
use super::looks::{Look, NAMES, Rgb};
use super::sheets::{Band, Layer, Lit, P2, Sheets};
use crate::Call;
use crate::shapes::text::area::{Area, Filled};
use crate::shapes::text::font::{Face, ICONS, is_own};
use crate::shapes::text::marks::{self, NAMED};
use crate::shapes::text::page::{Drawn, Layout, Page, Writing, laid_out};
use crate::shapes::text::{FAT, SLOPE};
use crate::values::filled;

/// How high the capitals of a text are, in its size, so that all fonts look equally big.
const CAP: f64 = 0.7;
/// From one line to the next, in text sizes.
pub(super) const LINE: f64 = 1.4;
/// In each bend of a letter, and of the light round it.
const STEPS: [usize; 2] = [8, 3];
/// Signs that stand for icons.
const SIGNS: [(&str, &str); 5] = [
    ("->", "arrow"),
    ("→", "arrow"),
    ("▲", "up"),
    ("✓", "check"),
    ("★", "star"),
];

/// A number from 0 to 1 that only hangs on these.
pub(super) fn chance(of: &[u64]) -> f64 {
    Random::new(of).number()
}

/// What the parts of one window share.
#[derive(Clone)]
pub(super) struct Style<'a> {
    pub look: Look,
    /// How high a line of text is, in meters.
    pub size: f64,
    /// How far letters shine, in text sizes.
    pub halo: f64,
    pub writing: String,
    pub pens: Rc<Pens<'a>>,
}

/// The fonts that were needed so far.
pub(super) struct Pens<'a> {
    call: &'a Call<'a>,
    known: RefCell<HashMap<String, Arc<Pen>>>,
}

/// Those that come with Orrastra, for all windows: a window that moves is made anew at each frame, and its letters stay.
static OWN: LazyLock<Mutex<HashMap<String, Arc<Pen>>>> = LazyLock::new(Mutex::default);

impl<'a> Pens<'a> {
    pub fn new(call: &'a Call<'a>) -> Pens<'a> {
        let known = RefCell::default();
        Pens { call, known }
    }

    fn pen(&self, name: &str) -> Result<Arc<Pen>> {
        if let Some(pen) = self.known.borrow().get(name) {
            return Ok(pen.clone());
        }
        let stays = name.trim().is_empty() || is_own(name.trim());
        let own = || OWN.lock().unwrap_or_else(PoisonError::into_inner);
        let known = stays.then(|| own().get(name.trim()).cloned()).flatten();
        if let Some(pen) = known {
            self.known.borrow_mut().insert(name.into(), pen.clone());
            return Ok(pen);
        }
        let mut main = Face::new(self.call, name)?;
        let lines = main.outline('H', 4)?;
        let cap = lines.iter().flatten().map(|p| p[1]).fold(0.0, f64::max);
        let cap = if cap > 0.0 { cap } else { CAP };
        main.icons = 1.25 * cap;
        let bold = format!("{} Bold", if name.trim().is_empty() { "Inter" } else { name.trim() });
        let bold = is_own(&bold).then(|| Face::new(self.call, &bold)).transpose()?;
        let bold = bold.map(|bold| bold.beside(&main));
        let pen = Arc::new(Pen {
            faces: [Some(main), bold, None, None],
            cap,
            letters: Mutex::default(),
            halos: Mutex::default(),
        });
        if stays {
            own().insert(name.trim().into(), pen.clone());
        }
        self.known.borrow_mut().insert(name.into(), pen.clone());
        Ok(pen)
    }
}

/// The letter, which face it is of, and whether it is slanted or made bold.
type Glyph = (char, usize, bool, bool);

/// A font with the faces of its letters, each made once.
struct Pen {
    faces: [Option<Face>; 4],
    /// How high its capitals are, in lines.
    cap: f64,
    letters: Mutex<HashMap<Glyph, Arc<Filled>>>,
    halos: Mutex<HashMap<(Glyph, u64), Arc<Halo>>>,
}

/// So many are kept of each. Then it begins anew.
const KEPT: usize = 4000;

/// What is known by this name, or else it is made and kept.
fn kept<K: Copy + Eq + Hash, T>(
    all: &Mutex<HashMap<K, Arc<T>>>,
    key: K,
    make: impl FnOnce() -> Result<T>,
) -> Result<Arc<T>> {
    let all = || all.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = all().get(&key) {
        return Ok(known.clone());
    }
    let made = Arc::new(make()?);
    let mut all = all();
    if all.len() >= KEPT {
        all.clear();
    }
    all.insert(key, made.clone());
    Ok(made)
}

/// Points with their levels, and faces.
type Halo = (Vec<(P2, f64)>, Vec<[usize; 3]>);

impl Pen {
    fn area(&self, (letter, face, lean, fat): Glyph, steps: usize) -> Result<Area> {
        if let Some(which) = u32::from(letter).checked_sub(ICONS).filter(|i| *i < DRAWN.len() as u32) {
            let size = 1.1 * self.cap;
            return Ok(icon(which as usize).put(|[x, y]| [x * size + 0.075 * self.cap, y * size - 0.05 * self.cap]));
        }
        let face = self.faces[face].as_ref().expect("it is drawn with one that is there");
        let mut area = Area::new(&face.outline(letter, steps)?);
        if fat {
            area = area.grown(FAT, 32);
        }
        Ok(if lean { area.slanted(SLOPE) } else { area })
    }

    fn letter(&self, glyph: Glyph) -> Result<Arc<Filled>> {
        kept(&self.letters, glyph, || Ok(self.area(glyph, STEPS[0])?.filled()))
    }

    /// The soft light round a letter, so wide at size 1.
    fn halo(&self, glyph: Glyph, wide: f64) -> Result<Arc<Halo>> {
        kept(&self.halos, (glyph, wide.to_bits()), || {
            let area = self.area(glyph, STEPS[1])?;
            let (mut points, mut faces) = (vec![], vec![]);
            for [from, to, near, far] in [[0.0, 0.4, 0.7, 0.25], [0.4, 1.0, 0.25, 0.0]] {
                let band = Band::new(&area, from * wide, to * wide, false, 12);
                let first = points.len();
                let level = |is_near: bool| if is_near { near } else { far };
                points.extend(band.place.iter().map(|(p, is_near)| (*p, level(*is_near))));
                faces.extend(band.faces.iter().map(|f| f.map(|i| i + first)));
            }
            Ok((points, faces))
        })
    }
}

/// Icons by their names between two colons, and signs that stand for one, as letters.
fn with_icons(text: &str) -> String {
    let letter = |which: usize| char::from_u32(ICONS + which as u32).expect("they are left free");
    let mut made = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let sign = SIGNS.iter().find(|(sign, _)| rest.starts_with(sign));
        if let Some((sign, name)) = sign {
            made.push(letter(named(name).expect("it is an icon")));
            rest = &rest[sign.len()..];
        } else if let Some((name, long)) = icon_name(rest) {
            made.push(letter(name));
            rest = &rest[long..];
        } else {
            made.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    made
}

/// The icon that the text begins with the name of, and how many bytes that is.
fn icon_name(text: &str) -> Option<(usize, usize)> {
    let inside = text.strip_prefix(':')?;
    let (name, _) = inside.split_once(':')?;
    Some((named(name)?, name.len() + 2))
}

/// A text in capitals, its marks and icons as they are.
pub(super) fn capitals(text: &str) -> String {
    let (mut made, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(first) = rest.chars().next() {
        let mark = rest.strip_prefix('[').and_then(|inside| {
            let (inside, _) = inside.split_once(']')?;
            let name = inside.strip_prefix('/').unwrap_or(inside);
            let name = name.split('=').next().unwrap_or(name);
            let style = name.strip_prefix('c').and_then(|n| n.parse::<u32>().ok());
            let known = ["", "b", "i", "u", "sc", "k"].contains(&name) || NAMES.contains(&name) || style.is_some();
            known.then_some(inside.len() + 2)
        });
        let long = mark.or_else(|| Some(icon_name(rest)?.1));
        match long {
            Some(long) => made += &rest[..long],
            None => made.extend(first.to_uppercase()),
        }
        rest = &rest[long.unwrap_or(first.len_utf8())..];
    }
    made
}

/// How a text is laid out. Sizes are beside the window's own.
pub(super) struct Ask<'a> {
    pub size: f64,
    /// Lines break, and line up, in this room. 0 for none.
    pub wide: f64,
    /// Empty: the look's.
    pub font: &'a str,
    pub across: &'a str,
    pub spacing: f64,
    pub lines: f64,
    pub bold: bool,
}

impl Default for Ask<'_> {
    fn default() -> Self {
        Ask {
            size: 1.0,
            wide: 0.0,
            font: "",
            across: "left",
            spacing: 1.0,
            lines: 1.0,
            bold: false,
        }
    }
}

/// A text that is laid out, with 0 at its top left.
pub(super) struct Words {
    pen: Arc<Pen>,
    writing: Writing,
    page: Page,
    size: f64,
    pub high: f64,
    pub wide: f64,
}

/// How a text is put down.
#[derive(Clone, Copy)]
pub(super) struct Put<'a> {
    /// Its corner at the top left.
    pub at: P2,
    /// The name of a color of the look, or none for `own`.
    pub role: &'a str,
    pub own: Option<Rgb>,
    /// How much of it is written.
    pub share: f64,
    /// By which way. Empty: the window's.
    pub how: &'a str,
    pub level: f64,
    pub part: &'static str,
    /// Without the light round it.
    pub plain: bool,
}

impl Style<'_> {
    /// A color by its name, or the one that stands beside it for `own`.
    pub fn color(&self, role: &str, own: Option<Rgb>) -> Rgb {
        own.unwrap_or_else(|| self.look.color(role))
    }

    pub fn words(&self, text: &str, ask: Ask) -> Result<Words> {
        let font = if ask.font.trim().is_empty() {
            &self.look.font
        } else {
            ask.font
        };
        let pen = self.pens.pen(font)?;
        let text = with_icons(&text.replace("\r\n", "\n").replace('\r', "\n"));
        let (letters, mut marks) = marks::read(&text, &NAMES);
        marks.iter_mut().for_each(|mark| mark.bold |= ask.bold);
        let writing = Writing {
            letters,
            marks,
            faces: pen.faces.clone(),
            small: 0.75,
        };
        let line = LINE * ask.lines * ask.size * self.size;
        let size = (CAP * ask.size * self.size / pen.cap).max(1e-12);
        let how = Layout {
            size,
            spacing: [ask.spacing, 1.0, line / size],
            across: ask.across,
            up: "first line",
            room: [ask.wide, 0.0],
            over: "overflow",
            kerning: true,
        };
        let page = laid_out(&writing, &how)?;
        let rows = page.line.last().map_or(1, |last| last + 1) + i64::from(text.ends_with('\n'));
        let shown = (0..page.at.len()).filter(|i| !writing.letters[*i].is_whitespace());
        let wide = shown.map(|i| page.at[i][0] + page.wide[i]).fold(0.0, f64::max);
        Ok(Words {
            pen,
            writing,
            page,
            size,
            high: rows as f64 * line,
            wide,
        })
    }

    /// The same, smaller when it is wider than the room.
    pub fn fitted(&self, text: &str, ask: Ask, room: f64) -> Result<Words> {
        let Ask {
            size,
            font,
            spacing,
            bold,
            ..
        } = ask;
        let made = self.words(text, ask)?;
        if made.wide <= room {
            return Ok(made);
        }
        let size = size * room.max(0.0) / made.wide;
        self.words(
            text,
            Ask {
                size,
                font,
                spacing,
                bold,
                ..Ask::default()
            },
        )
    }
}

impl Words {
    pub fn many(&self) -> usize {
        self.page.at.len()
    }

    /// How far each letter is written when this share of the text is.
    fn shares(&self, how: &str, share: f64) -> Vec<f64> {
        let n = self.many();
        if share >= 1.0 || share <= 0.0 {
            return vec![share.clamp(0.0, 1.0); n];
        }
        let by = |of: &[i64]| {
            let most = of.iter().max().map_or(0, |last| last + 1);
            let one = |k: &i64| (share * most as f64 - *k as f64).clamp(0.0, 1.0);
            of.iter().map(one).collect()
        };
        match how {
            "fade" => vec![share; n],
            "words" => by(&self.page.word),
            "lines" => by(&self.page.line),
            _ => (0..n).map(|i| (share * n as f64 - i as f64).clamp(0.0, 1.0)).collect(),
        }
    }

    pub fn write(&self, out: &mut Sheets, style: &Style, put: Put) -> Result<()> {
        const MIX: &[u8] = b"ABCDEFGHKLMNPRSTUVXYZ0123456789#%&";
        let how = if put.how.is_empty() { &style.writing } else { put.how };
        let shares = self.shares(how, put.share);
        let base = style.color(put.role, put.own);
        // plain words shine in the window's color
        let plain = put.own.is_none() && ["text", "title", "dim"].contains(&put.role);
        let near = |color: Rgb, named: bool| match plain && !named {
            true => std::array::from_fn(|k| 0.35 * color[k] + 0.65 * style.look.main[k]),
            false => color,
        };
        let (cap, n) = (self.pen.cap * self.size, self.many());
        // capitals stand in the middle of their line
        let top = put.at[1] - 0.5 * LINE * cap / CAP - 0.5 * cap;
        let front = put.share * n as f64;
        for (i, share) in shares.into_iter().enumerate() {
            let guess =
                how == "decode" && put.share > 0.0 && put.share < 1.0 && share < 1.0 && (i as f64) < front + 6.0;
            if share <= 0.0 && !guess {
                continue;
            }
            let (letter, mark) = (self.writing.letters[i], self.writing.marks[i]);
            let name = usize::try_from(mark.style)
                .ok()
                .and_then(|s| NAMES.get(s.checked_sub(NAMED)?));
            let color = name.map_or(base, |name| style.look.color(name));
            let [x, y] = [self.page.at[i][0] + put.at[0], self.page.at[i][1] + top];
            let point = |p: P2, size: f64, z: f64, color: Rgb, level: f64| Lit {
                at: [x + p[0] * size, y + p[1] * size, z],
                color,
                level,
            };
            if mark.under && letter != '\n' && self.page.wide[i] > 0.0 && share > 0.0 {
                let goes_on =
                    i + 1 < n && self.page.line[i + 1] == self.page.line[i] && self.writing.marks[i + 1].under;
                let wide = match goes_on {
                    true => self.page.at[i + 1][0] - self.page.at[i][0],
                    false => self.page.wide[i],
                };
                let (low, high, wide) = (-0.14, -0.1, wide / self.size);
                let corners = [[0.0, low], [wide, low], [wide, high], [0.0, high]];
                let corners = corners.map(|p| point(p, self.size, 0.0, color, share * put.level));
                out.on(Layer::Text).add(corners, [[0, 1, 2], [0, 2, 3]], put.part);
            }
            if letter.is_whitespace() {
                continue;
            }
            let Drawn {
                letter,
                face,
                size,
                lean,
                fat,
            } = self.writing.drawn(i);
            let (mut glyph, mut share, size) = ((letter, face, lean, fat), share, size * self.size);
            if guess {
                let which = chance(&[i as u64, (front * 2.0) as u64]) * MIX.len() as f64;
                glyph.0 = char::from(MIX[which as usize % MIX.len()]);
                share = 0.45;
            }
            let level = share * put.level;
            let made = self.pen.letter(glyph)?;
            let points = made.place.iter().map(|p| point(*p, size, 0.0, color, level));
            out.on(Layer::Text)
                .add(points, made.triangles.iter().copied(), put.part);
            if style.halo > 0.0 && !put.plain {
                let made = self.pen.halo(glyph, style.halo * CAP)?;
                // every other one lies a little apart, so that two that overlap both show. More, and small letters look fat
                let (z, color) = (0.5 * (i % 2) as f64, near(color, name.is_some()));
                let points = made
                    .0
                    .iter()
                    .map(|(p, much)| point(*p, size, z, color, 0.5 * much * level));
                out.on(Layer::Halo).add(points, made.1.iter().copied(), put.part);
            }
        }
        Ok(())
    }
}

/// How many bytes of a number the text begins with.
fn number_at(text: &str, signed: bool) -> Option<usize> {
    let sign = usize::from(signed && text.starts_with(['+', '-']));
    let digits = |from: usize, more: &str| {
        let of = text[from..].bytes();
        of.take_while(|b| b.is_ascii_digit() || more.as_bytes().contains(b))
            .count()
    };
    if !text[sign..].starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let end = sign + digits(sign, ",");
    Some(match text[end..].starts_with('.') {
        true if digits(end + 1, "") > 0 => end + 1 + digits(end + 1, ""),
        _ => end,
    })
}

/// A number with so many decimals, its thousands parted by commas if so wanted.
pub(super) fn said(x: f64, decimals: usize, commas: bool) -> String {
    let form = format!("{{x:{}.{decimals}f}}", if commas { "," } else { "" });
    filled(&form, &[("x", x)], &[]).unwrap_or_else(|_| x.to_string())
}

/// `x` written the way `like` is.
fn said_like(x: f64, like: &str) -> String {
    let decimals = like.split_once('.').map_or(0, |(_, after)| after.len());
    let mut body = said(x.abs(), decimals, like.contains(','));
    let own = like.trim_start_matches(['+', '-']);
    let whole = own.split('.').next().unwrap_or(own);
    if whole.len() > 1 && whole.starts_with('0') {
        body = format!("{body:0>wide$}", wide = own.len());
    }
    let sign = match x < 0.0 && body.contains(|c: char| ('1'..='9').contains(&c)) {
        true => "-",
        false if like.starts_with('+') => "+",
        false => "",
    };
    format!("{sign}{body}")
}

fn read(number: &str) -> f64 {
    number.replace(',', "").parse().unwrap_or(0.0)
}

/// From one number to another, as in `12 -> 15`: what is before them, the first, the arrow, the second, and what comes behind.
fn from_to(text: &str) -> Option<[&str; 5]> {
    ["->", "→"]
        .into_iter()
        .flat_map(|arrow| text.match_indices(arrow))
        .find_map(|(at, arrow)| {
            let before = text[..at].trim_end();
            let begins = |i: &usize| number_at(&before[*i..], true) == Some(before.len() - i);
            let start = before.char_indices().map(|(i, _)| i).find(begins)?;
            let rest = &text[at + arrow.len()..];
            let second = text.len() - rest.trim_start().len();
            let long = number_at(&text[second..], true)?;
            Some([
                &text[..start],
                &text[start..before.len()],
                &text[before.len()..second],
                &text[second..second + long],
                &text[second + long..],
            ])
        })
}

/// A text whose numbers have counted this share of the way: from 0, or from the first to the second in `12 -> 15`. Marks, dates and
/// times don't count.
pub(super) fn counted(text: &str, share: f64) -> String {
    if share >= 1.0 {
        return text.into();
    }
    let share = share.max(0.0);
    if let Some([before, first, arrow, second, behind]) = from_to(text) {
        let (a, b) = (read(first), read(second));
        let now = said_like(a + (b - a) * share, second);
        return format!("{before}{first}{arrow}{now}{behind}");
    }
    let (mut made, mut rest) = (String::new(), text);
    while let Some(first) = rest.chars().next() {
        let stays = match first {
            '[' => rest.find(']').map(|end| end + 1),
            '0'..='9' => dated(rest),
            _ => None,
        };
        let number = number_at(rest, true).filter(|_| stays.is_none());
        let long = stays.or(number).unwrap_or(first.len_utf8());
        match number {
            Some(_) => made += &said_like(read(&rest[..long]) * share, &rest[..long]),
            None => made += &rest[..long],
        }
        rest = &rest[long..];
    }
    made
}

/// How many bytes of a date or a time the text begins with: `2027-01-01`, `12:30`.
fn dated(text: &str) -> Option<usize> {
    let digits = |from: usize| text[from..].bytes().take_while(u8::is_ascii_digit).count();
    let (mut end, mut pieces) = (digits(0), 1);
    while text[end..].starts_with(['-', ':']) && digits(end + 1) > 0 {
        end += 1 + digits(end + 1);
        pieces += 1;
    }
    let first = digits(0);
    match pieces {
        1 => None,
        2 => (text[first..].starts_with(':') && end >= first + 3).then_some(first + 3),
        _ => Some(end),
    }
}

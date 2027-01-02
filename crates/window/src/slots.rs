// SPDX-License-Identifier: GPL-3.0-or-later
//! The render window: the pictures of the last renders while they come and after, each in a slot, and two of them compared.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_color::{Check, Colors, Output};
use orrastra_core::{
    Channel, Compare, Editor, FinalNow, KeptPicture, RenderAsk, SLOTS, Slot, Slots, Urgency, command, made_apart,
};
use orrastra_scene::{Name, Value};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Button, Color, Cursor, Face, Id, Rect, Ui, rect, theme as t};

use crate::compare::{Lies, Together};
use crate::form::Form;
use crate::panels::LEAD;
use crate::renders::said;
use crate::slot_pen::{Pixels, ShownSlots};
use crate::{File, Inside, Worked, version_of};

/// A picture that no panel showed for so long is let go of.
const UNSEEN: Duration = Duration::from_secs(20);
/// The longest side every card we draw with can show.
const WIDEST: u32 = 16384;
/// Whoever renders hears this often that somebody looks.
const TELLS: Duration = Duration::from_secs(1);
/// How far one step of the wheel zooms, and the limits, in pixels of the screen for each of the picture.
const STEP: f32 = 1.25;
const ZOOMS: [f32; 2] = [0.02, 64.0];
/// What differs is shown so many times as strong.
const GAINS: [f32; 3] = [1.0, 4.0, 16.0];
/// From the middle of the line between two pictures to the knob that turns it, in points.
const KNOB: f32 = 70.0;
/// The places of these pictures in a frame begin here, until the window knows how many others there are.
pub(crate) const PLACES: u32 = 1 << 16;
const JOBS: [&str; SLOTS] = [
    "Picture in slot 1",
    "Picture in slot 2",
    "Picture in slot 3",
    "Picture in slot 4",
    "Picture in slot 5",
    "Picture in slot 6",
    "Picture in slot 7",
    "Picture in slot 8",
];

/// What one render window shows, and how.
#[derive(Clone)]
pub(crate) struct Looked {
    /// None: the newest render, and each that comes.
    slot: Option<usize>,
    beside: Option<usize>,
    how: Option<Compare>,
    channel: Channel,
    gain: f32,
    /// Where the line between two goes through the picture, from 0 to 1 each way, and how far it is turned.
    line: [f32; 2],
    turn: f32,
    /// Which place of the picture is in the middle, from 0 to 1 each way, and how large it is. None: all of it is shown.
    zoomed: Option<([f32; 2], f32)>,
    /// How it was made is on screen.
    made: bool,
    /// What the mouse holds: true the knob, false the line.
    holds: Option<bool>,
}

impl Default for Looked {
    fn default() -> Looked {
        Looked {
            slot: None,
            beside: None,
            how: None,
            channel: Channel::Colors,
            gain: GAINS[0],
            line: [0.5; 2],
            turn: 0.0,
            zoomed: None,
            made: false,
            holds: None,
        }
    }
}

/// The picture of a slot, as it was read.
#[derive(Clone, Default)]
struct Loaded {
    of: Option<Name>,
    picture: Option<Arc<KeptPicture>>,
    /// Its depth as gray, once somebody wants to see that.
    depth: Option<Arc<Vec<[u8; 4]>>>,
    wrong: Option<String>,
}

/// What all render windows share.
#[derive(Default)]
pub(crate) struct SlotPictures {
    loaded: [Worked<Loaded>; SLOTS],
    /// When one was on screen last.
    seen: [Option<Instant>; SLOTS],
    colors: Worked<Option<Arc<Colors>>>,
    /// How often a render was asked for, when that was looked at last.
    asked: u64,
    told: Option<Instant>,
    /// For the picture of the window that is being made.
    pub drawn: Vec<ShownSlots>,
    /// What is being saved, and its own file.
    saves: Option<(Arc<KeptPicture>, Option<PathBuf>)>,
}

impl SlotPictures {
    /// What a slot has, or had just before.
    fn get(&self, slot: usize, slots: &Slots) -> Arc<Loaded> {
        let there = self.loaded[slot].get();
        match there.of == slots.all[slot].of {
            true => there,
            false => Arc::default(),
        }
    }
}

/// Near is white, and the furthest thing there is nearly black.
fn gray(depth: &[f32]) -> Vec<[u8; 4]> {
    let there = || depth.iter().copied().filter(|d| *d > 0.0 && d.is_finite());
    let [near, far] = there().fold([f32::MAX, 0.0], |[a, b], d| [a.min(d), b.max(d)]);
    let wide = (far - near).max(1e-6);
    let one = |d: &f32| {
        let light = match *d > 0.0 {
            true => 1.0 - 0.9 * ((d - near) / wide).clamp(0.0, 1.0),
            false => 0.0,
        };
        let light = (light * 255.0 + 0.5) as u8;
        [light, light, light, 255]
    };
    depth.iter().map(one).collect()
}

fn read(old: &Loaded, of: Option<Name>, file: Option<PathBuf>, depth: bool) -> Loaded {
    let Some(file) = file else { return Loaded::default() };
    let wrong = |wrong: String| Loaded {
        of: of.clone(),
        wrong: Some(wrong),
        ..Loaded::default()
    };
    match KeptPicture::read(&file) {
        Ok(picture) if picture.size.iter().any(|s| *s > WIDEST) => {
            let [w, h] = picture.size;
            wrong(format!(
                "{w} x {h} pixels are too many to show here. The file of the render has them all"
            ))
        }
        Ok(picture) => Loaded {
            depth: depth.then(|| Arc::new(gray(&picture.depth))).filter(|d| !d.is_empty()),
            picture: Some(Arc::new(picture)),
            of,
            wrong: None,
        },
        // what was there stays to be seen
        Err(_) if old.of == of && old.picture.is_some() => old.clone(),
        Err(e) => wrong(format!("The picture can't be read: {e:#}")),
    }
}

/// How two of them lie on the screen, in pixels.
#[derive(Clone, Copy)]
struct Place {
    /// Where the camera's whole picture begins, its size in pixels of its own, and how large each of them is.
    at: [f32; 2],
    whole: [f32; 2],
    zoom: [f32; 2],
}

impl Place {
    fn on_screen(&self, part: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|k| self.at[k] + part[k] * self.whole[k] * self.zoom[k])
    }

    fn part_of(&self, screen: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|k| (screen[k] - self.at[k]) / (self.whole[k] * self.zoom[k]))
    }
}

/// `area` in pixels of the screen.
fn place(area: [f32; 2], picture: &KeptPicture, zoomed: Option<([f32; 2], f32)>) -> Place {
    let whole = picture.whole.map(|s| s.max(1) as f32);
    let pixel = picture.pixel as f32;
    let fits = (area[0] / (whole[0] * pixel)).min(area[1] / whole[1]).max(1e-4);
    let (middle, zoom) = zoomed.unwrap_or(([0.5; 2], fits));
    let zoom = [zoom * pixel, zoom];
    // whole pixels, or at 100 % each would be a mix of four
    let at = [0, 1].map(|k| (area[k] / 2.0 - middle[k] * whole[k] * zoom[k]).round());
    Place { at, whole, zoom }
}

impl Inside {
    /// A render that a person asked for has its picture shown, where they want that.
    pub(crate) fn render_opens(&mut self) {
        let asked = self.desk.renders_asked();
        if std::mem::replace(&mut self.slots.asked, asked) >= asked {
            return;
        }
        self.kept.values_mut().for_each(|kept| kept.looked.slot = None);
        let shown = self.layout.windows().flat_map(|w| self.layout.panels(w));
        if shown.into_iter().any(|p| p.editor == Editor::Render) || *self.chosen.text("render_opens") == *"Nothing" {
            return;
        }
        self.open_render_window();
    }

    fn open_render_window(&mut self) {
        if *self.chosen.text("render_opens") == *"Panel" {
            self.layout.show(&[Editor::Render], true);
            return;
        }
        let inner = self.inners.get(&0);
        let at = inner.map(|i| [i.area.x, i.area.y].map(|x| (x + 90.0 * i.scale) as i32));
        self.layout.open(
            Editor::Render,
            crate::layout::Spot {
                at,
                size: [1100.0, 760.0],
                maximized: false,
            },
        );
    }

    /// Shows render windows, or closes all there are.
    pub(crate) fn toggle_render(&mut self) -> Result<()> {
        let windows: Vec<u32> = self.layout.windows().collect();
        let only = |w: &u32| *w != 0 && self.layout.panels(*w).iter().all(|p| p.editor == Editor::Render);
        let only: Vec<u32> = windows.into_iter().filter(only).collect();
        let in_main = self.layout.shows(Editor::Render);
        if only.is_empty() && !in_main {
            self.open_render_window();
            return Ok(());
        }
        only.iter().for_each(|w| self.layout.close_window(*w));
        anyhow::ensure!(
            !in_main || self.layout.show(&[Editor::Render], false),
            crate::layout::ONLY
        );
        Ok(())
    }

    /// Lets go of pictures that nobody looks at any more.
    pub(crate) fn slots_rest(&mut self) {
        for (seen, loaded) in self.slots.seen.iter_mut().zip(&mut self.slots.loaded) {
            if seen.take_if(|s| s.elapsed() > UNSEEN).is_some() {
                self.desk.used(std::mem::take(loaded));
            }
        }
    }

    /// Does what keys, menus and scripts asked of a render window.
    pub(crate) fn render_asks(&mut self, ui: &mut Ui) {
        if self.look.render.is_empty() {
            return;
        }
        let did = self.in_one(ui, Editor::Render, |all, ui| {
            for ask in std::mem::take(&mut all.look.render) {
                all.render_does(ui, ask);
            }
            true
        });
        if did {
            ui.again(0.0);
        } else if self.panels_of(Editor::Render).is_empty() {
            self.look.render.clear();
        }
    }

    fn render_does(&mut self, ui: &mut Ui, ask: RenderAsk) {
        let slots = self.desk.slots();
        let shown = self.slot_shown(&slots);
        let there = |i: &usize| slots.all[*i].of.is_some();
        let looked = &mut self.looked;
        match ask {
            RenderAsk::Fit => looked.zoomed = None,
            RenderAsk::Exact => {
                let middle = looked.zoomed.map_or([0.5; 2], |z| z.0);
                looked.zoomed = Some((middle, 1.0));
            }
            RenderAsk::Channel(channel) => {
                looked.channel = match looked.channel == channel {
                    true => Channel::Colors,
                    false => channel,
                }
            }
            RenderAsk::Compare(how) => {
                looked.how = (looked.how != Some(how)).then_some(how);
                if looked.how.is_some() && self.compared(&slots).is_none() {
                    self.looked.how = None;
                    self.desk.tell(
                        "There is only one render to look at. Render again, and compare the two",
                        false,
                    );
                }
            }
            RenderAsk::Flip => match self.compared(&slots) {
                Some(other) => (self.looked.slot, self.looked.beside) = (Some(other), shown),
                None => self.desk.tell("There is only one render to look at", false),
            },
            RenderAsk::Made => looked.made = !looked.made,
            RenderAsk::Show(slot) => match there(&slot) {
                true => looked.slot = Some(slot),
                false => self.desk.note(&format!("Slot {} is empty", slot + 1)),
            },
            RenderAsk::Along(on) => {
                let from = shown.unwrap_or(0);
                let step = if on { 1 } else { SLOTS - 1 };
                let next = (1..=SLOTS).map(|n| (from + n * step) % SLOTS).find(there);
                looked.slot = next;
            }
            RenderAsk::Newest => looked.slot = None,
            RenderAsk::Save => {
                let loaded = shown.map(|s| self.slots.get(s, &slots));
                let Some(picture) = loaded.and_then(|l| l.picture.clone()) else {
                    return self.desk.tell("There is no render to save yet", true);
                };
                let id = shown.and_then(|s| slots.all[s].of.as_ref());
                let all = self.desk.finals();
                let of = all.iter().find(|f| Some(&f.of.id) == id);
                let file = of.filter(|_| picture.finished).map(|f| f.of.file(picture.frame));
                self.slots.saves = Some((picture, file));
                self.file = Some(File::SaveRender);
                ui.again(0.0);
            }
        }
    }

    /// Writes the picture that was asked for to where the person said.
    pub(crate) fn save_render(&mut self, place: &Path) {
        let Some((picture, file)) = self.slots.saves.take() else {
            return;
        };
        let mut place = place.to_path_buf();
        if place.extension().is_none() {
            place.set_extension("png");
        }
        let (scene, desk) = (self.now.scene.clone(), self.desk.clone());
        let name = place.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let work = move |_: &Arc<_>| orrastra_output::save_kept(&picture, file.as_deref(), &scene, &place);
        self.desk
            .jobs()
            .start("", "Saving the render", Urgency::Panel, work, move |did| {
                match did {
                    Ok(()) => desk.tell(&format!("Saved {name}"), false),
                    Err(e) => desk.tell(&format!("{name} could not be saved: {e:#}"), true),
                }
                desk.wake();
            });
    }

    /// What the menu of slots and its keys ask for, about the slot that is shown. False for all else.
    pub(crate) fn slots_do(&mut self, ui: &mut Ui, id: &str) -> bool {
        if !["lock_slot", "rename_slot", "clear_slot"].contains(&id) {
            return false;
        }
        let slots = self.desk.slots();
        let mut shown = slots.newest();
        self.in_one(ui, Editor::Render, |all, _| {
            shown = all.slot_shown(&slots);
            true
        });
        let Some(slot) = shown else {
            self.desk.tell("No slot has a render yet", true);
            return true;
        };
        let number = ("number", Value::Int(slot as i64 + 1));
        if id == "rename_slot" {
            let name = ("name", slots.all[slot].name.as_str().into());
            let command = command(id).expect("one of ours");
            self.form = Some(Form::with(command, &self.now, [number, name]));
            ui.again(0.0);
        } else {
            self.desk.run(id, [number]);
        }
        true
    }

    fn slot_shown(&self, slots: &Slots) -> Option<usize> {
        let there = |i: &usize| slots.all[*i].of.is_some();
        self.looked.slot.filter(there).or_else(|| slots.newest())
    }

    /// The one that the shown one is compared with: the chosen one, else the render before it.
    fn compared(&self, slots: &Slots) -> Option<usize> {
        let shown = self.slot_shown(slots)?;
        let there = |i: &usize| *i != shown && slots.all[*i].of.is_some();
        self.looked.beside.filter(there).or_else(|| {
            let mut all: Vec<usize> = (0..SLOTS).filter(there).collect();
            all.sort_by_key(|i| slots.all[*i].of.clone());
            let before = all.iter().rfind(|i| slots.all[**i].of < slots.all[shown].of);
            before.or(all.first()).copied()
        })
    }

    /// Has the picture of a slot read, and gives what is there of it.
    fn slot_picture(&mut self, slot: usize, slots: &Slots) -> Arc<Loaded> {
        self.slots.seen[slot] = Some(Instant::now());
        let one = &slots.all[slot];
        let before = self.slots.get(slot, slots);
        let depth = self.looked.channel == Channel::Depth || before.depth.is_some();
        let (of, file) = (one.of.clone(), self.desk.slot_file(one).filter(|_| one.stamp > 0));
        let version = (one.stamp, version_of(&one.of), u64::from(depth));
        self.slots.loaded[slot].keep_up(&self.desk, JOBS[slot], version, move |old, _| {
            Ok(read(old, of, file, depth))
        });
        before
    }

    pub fn render_panel(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        let all = self.desk.finals();
        let at_work = self.is_rendering();
        if at_work {
            if self.slots.told.is_none_or(|at| at.elapsed() >= TELLS) {
                self.slots.told = Some(Instant::now());
                self.desk.watches_renders();
            }
            ui.again(TELLS.as_secs_f64());
        }
        let grade = self.now.scene.grade();
        self.slots.colors.keep_up(
            &self.desk,
            "Colors of renders",
            (self.now.version, 0, 1),
            move |old, _| {
                let same = old.as_ref().filter(|c| *c.grade() == grade).cloned();
                let fresh = || Arc::new(Colors::new(&grade, Output::Srgb, Check::None, old.as_deref()));
                Ok(Some(same.unwrap_or_else(fresh)))
            },
        );

        let slots = self.desk.slots();
        let shown = self.slot_shown(&slots);
        let other = self.compared(&slots).filter(|_| self.looked.how.is_some());
        let mut head = area.top(38.0).shrink(8.0, 5.0);
        head.left(LEAD - 8.0);
        self.slots_bar(ui, &mut head, &slots, [shown, other], &all);
        head.left(8.0);
        self.menus(ui, &mut head, &["Picture", "Slot"]);
        self.compare_buttons(ui, head);
        let foot = area.cut_bottom(26.0).shrink(10.0, 0.0);
        let area = area.shrink(2.0, 0.0);

        let Some(shown) = shown else {
            let text = match at_work {
                true => "The first picture is on its way",
                false => "Nothing was rendered yet. F12 renders the frame you are at",
            };
            ui.centered(area, text, Face::Plain, t::BODY, t::TEXT_OFF);
            ui.say(Id::of("render"), Role::Image, text, area, |_| {});
            return;
        };
        let loaded = self.slot_picture(shown, &slots);
        let beside = other.map(|slot| self.slot_picture(slot, &slots));
        let Some(picture) = loaded.picture.clone() else {
            let text = match slots.all[shown].stamp {
                0 => "The picture of this slot is gone. Clear Slot empties it",
                _ => loaded.wrong.as_deref().unwrap_or("Reading the picture"),
            };
            ui.centered(area, text, Face::Plain, t::BODY, t::TEXT_OFF);
            return;
        };
        // while what it is compared with comes, it is shown alone
        let second = beside.as_ref().and_then(|b| b.picture.clone());
        let how = self.looked.how.filter(|_| second.is_some());

        let screen = ui.px(area);
        let size = [screen.w, screen.h].map(|s| (s as u32).max(1));
        let wide = match how {
            Some(Compare::Side) => size[0] / 2,
            _ => size[0],
        };
        let lies = place([wide as f32, size[1] as f32], &picture, self.looked.zoomed);
        let made = self
            .looked
            .made
            .then(|| Made::of(area, &picture, second.as_deref().filter(|_| how.is_some())));
        let is_over = |m: &[f32; 2]| area.has(*m) && !made.as_ref().is_some_and(|made| made.area.has(*m));
        let mouse = ui.mouse().filter(is_over).map(|m| {
            let m = [(m[0] - area.x) * ui.at(1.0), (m[1] - area.y) * ui.at(1.0)];
            (m, how == Some(Compare::Side) && m[0] >= wide as f32)
        });
        ui.within(area, |ui| {
            ui.picture(area, PLACES + self.slots.drawn.len() as u32);
            ui.over_picture(|ui| {
                if let Some(made) = &made {
                    ui.touch(Id::of("made"), made.area); // what lies under it doesn't get the mouse
                }
                if how == Some(Compare::Wipe) {
                    self.wipe(ui, area, &lies);
                }
                if let (Some(how), Some(other)) = (how, other) {
                    self.names_of_two(ui, area, how, [shown, other], &slots);
                }
                self.move_picture(ui, area, &lies, mouse);
                if let Some(made) = made {
                    made.show(ui);
                }
            });
        });
        let together = match how {
            None => Together::Alone,
            Some(Compare::Side) => Together::Side,
            Some(Compare::Difference) => Together::Difference(self.looked.gain),
            Some(Compare::Wipe) => {
                let (way, at) = (self.looked.turn.sin_cos(), lies.on_screen(self.looked.line));
                Together::Wipe([way.1, way.0, way.1 * at[0] + way.0 * at[1]])
            }
        };
        let only = match self.looked.channel {
            Channel::Red => Some(0),
            Channel::Green => Some(1),
            Channel::Blue => Some(2),
            Channel::Colors | Channel::Depth => None,
        };
        let pixels = |picture: &Arc<KeptPicture>, loaded: &Loaded| match &loaded.depth {
            Some(depth) if self.looked.channel == Channel::Depth => Pixels::Depth(picture.clone(), depth.clone()),
            _ => Pixels::Light(picture.clone()),
        };
        let first = Some((shown, pixels(&picture, &loaded)));
        let two = second.as_ref().zip(beside.as_ref()).zip(other);
        let two = two.map(|((picture, loaded), slot)| (slot, pixels(picture, loaded)));
        self.slots.drawn.push(ShownSlots {
            all: [first, two],
            colors: self.slots.colors.get().as_ref().clone(),
            lies: Lies {
                together,
                at: lies.at,
                zoom: lies.zoom,
                only,
            },
            size,
        });

        let of = all.iter().find(|f| Some(&f.of.id) == slots.all[shown].of.as_ref());
        let works = of.filter(|f| !f.now.stage.is_over());
        if let Some(one) = works {
            let bar = rect(area.x, area.y, area.w * one.part() as f32, 2.0);
            ui.fill(bar, t::FILL, 0.0);
        }
        // the one the mouse is over is read
        let read = match mouse {
            Some((_, true)) => second.as_ref().unwrap_or(&picture),
            _ => &picture,
        };
        let under = mouse.and_then(|(m, right)| {
            let from = if right { wide as f32 } else { 0.0 };
            self.pixel_under(read, lies.part_of([m[0] - from, m[1]]))
        });
        self.foot(ui, foot, &picture, of, under, lies.zoom[1]);
        let what = picture.said("Scene").unwrap_or("Render");
        let label = format!("Render in slot {}: {what}, frame {}", shown + 1, picture.frame);
        ui.say(Id::of("render"), Role::Image, &label, area, |_| {});
    }

    /// A button for each slot.
    fn slots_bar(
        &mut self,
        ui: &mut Ui,
        bar: &mut Rect,
        slots: &Slots,
        [shown, other]: [Option<usize>; 2],
        all: &[FinalNow],
    ) {
        let works: Vec<Name> = all
            .iter()
            .filter(|f| !f.now.stage.is_over())
            .map(|f| f.of.id.clone())
            .collect();
        let next = slots.next(&works);
        for (i, slot) in slots.all.iter().enumerate() {
            let r = bar.left(26.0).center(24.0, 26.0);
            let me = Id::of(("slot", i));
            let touch = ui.press(me, r);
            let there = slot.of.is_some();
            let edge = match i {
                _ if Some(i) == shown => t::AMBER,
                _ if Some(i) == other => t::CYAN,
                _ if touch.hover => t::BUTTON_EDGE,
                _ => Color::NONE,
            };
            let ground = match there {
                _ if Some(i) == shown => t::LATCH,
                true => t::BUTTON,
                false => t::INPUT,
            };
            ui.framed(r, ground, edge, t::RADIUS);
            let color = if there { t::TEXT } else { t::TEXT_OFF };
            ui.centered(r, &(i + 1).to_string(), Face::Plain, t::BODY, color);
            if slot.locked {
                ui.fill(rect(r.right() - 7.0, r.y + 3.0, 4.0, 4.0), t::WARNING, 2.0);
            }
            if Some(i) == next {
                ui.fill(rect(r.x + 6.0, r.bottom() - 3.0, r.w - 12.0, 2.0), t::TEXT_OFF, 1.0);
            }
            let tip = self.slot_tip(i, slot, Some(i) == next, all);
            ui.tip(me, r, touch.hover, &tip);
            let name = format!("Slot {}{}", i + 1, if there { "" } else { ", empty" });
            ui.say(me, Role::Button, &name, r, |n| {
                n.add_action(Action::Click);
                n.set_selected(Some(i) == shown);
            });
            if touch.clicked && ui.input.shift && there {
                self.looked.beside = Some(i);
                self.looked.how = self.looked.how.or(Some(Compare::Wipe));
                if Some(i) == shown {
                    (self.looked.beside, self.looked.how) = (None, None);
                }
            } else if (touch.clicked || touch.right) && there {
                self.looked.slot = Some(i);
            }
            if touch.right && there {
                ui.open(Id::of("slot menu"), r);
            }
            if touch.clicked {
                ui.again(0.0);
            }
        }
        self.command_menu(ui, Id::of("slot menu"), &["Slot"]);
    }

    /// How two are compared, where there is room for it.
    fn compare_buttons(&mut self, ui: &mut Ui, mut bar: Rect) {
        let all = [
            ("compare_wipe", "Wipe", Compare::Wipe),
            ("compare_side", "Side by Side", Compare::Side),
            ("compare_difference", "Difference", Compare::Difference),
        ];
        let wide = all.map(|(_, name, _)| ui.width(name, Face::Plain, t::BODY) + 20.0);
        let whole = wide.iter().sum::<f32>() + 8.0;
        if bar.w < whole + 8.0 {
            return;
        }
        let mut bar = bar.cut_right(whole);
        for ((id, name, how), wide) in all.into_iter().zip(wide) {
            let r = bar.left(wide).center(wide, 26.0);
            bar.left(4.0);
            let me = Id::of(id);
            if ui.state_button(me, r, name, self.looked.how == Some(how)) {
                self.look.render.push(RenderAsk::Compare(how));
                ui.again(0.0);
            }
            if let Some(command) = command(id) {
                let tip = format!("{}   {}", command.help, self.chosen.key(command));
                ui.tip(me, r, ui.over(r), &tip);
            }
        }
    }

    fn slot_tip(&self, i: usize, slot: &Slot, next: bool, all: &[FinalNow]) -> String {
        let mut tip = format!("Slot {}", i + 1);
        if !slot.name.is_empty() {
            tip += &format!(": {}", slot.name);
        }
        match &slot.of {
            Some(of) => {
                if let Some(one) = all.iter().find(|f| f.of.id == *of) {
                    tip += &format!("\n{}  {}", one.of.title, said(one));
                }
                tip += "\nClick to show it, Shift and click to compare it with the one that is shown";
            }
            None => tip += "\nEmpty",
        }
        if slot.locked {
            tip += "\nLocked: no other render takes its place";
        }
        if next {
            tip += match slot.of.is_some() {
                true => "\nThe next render takes its place. Lock Slot keeps it",
                false => "\nThe next render goes here",
            };
        }
        tip
    }

    /// The line between two pictures, with a knob in its middle to take hold of and one that turns it.
    fn wipe(&mut self, ui: &mut Ui, area: Rect, lies: &Place) {
        let point = ui.at(1.0);
        let on_screen = |p: [f32; 2]| [area.x + p[0] / point, area.y + p[1] / point];
        // it stays where it can be reached, however far the picture is moved
        let mut at = on_screen(lies.on_screen(self.looked.line));
        at = [
            at[0].clamp(area.x + 12.0, (area.right() - 12.0).max(area.x + 12.0)),
            at[1].clamp(area.y + 12.0, (area.bottom() - 12.0).max(area.y + 12.0)),
        ];
        let along = {
            let (sin, cos) = self.looked.turn.sin_cos();
            [-sin, cos]
        };
        let knob = [0, 1].map(|k| at[k] + along[k] * KNOB);
        let mouse = ui.mouse().unwrap_or([-1.0; 2]);
        if !ui.held(Button::Left) {
            self.looked.holds = None;
        }
        let around = |p: [f32; 2], r: f32| rect(p[0] - r, p[1] - r, 2.0 * r, 2.0 * r);
        for (me, r, turns) in [
            ("turn wipe", around(knob, 9.0), true),
            ("move wipe", around(at, 11.0), false),
        ] {
            let id = Id::of(me);
            let touch = ui.touch(id, r);
            if touch.hover {
                ui.asks.cursor = Cursor::Hand;
            }
            if touch.pressed && ui.held(Button::Left) {
                self.looked.holds = Some(turns);
            }
            let help = match turns {
                true => "Drag to turn the line. With Ctrl in steps of 15 degrees",
                false => "Drag to move the line",
            };
            ui.tip(id, r, touch.hover, help);
            ui.say(
                id,
                Role::Button,
                if turns { "Turn the line" } else { "Move the line" },
                r,
                |_| {},
            );
        }
        match self.looked.holds {
            Some(false) => {
                let at = [(mouse[0] - area.x) * point, (mouse[1] - area.y) * point];
                self.looked.line = lies.part_of(at);
            }
            Some(true) => {
                let mut turn = (mouse[1] - at[1]).atan2(mouse[0] - at[0]) - std::f32::consts::FRAC_PI_2;
                if ui.input.ctrl {
                    let step = std::f32::consts::PI / 12.0;
                    turn = (turn / step).round() * step;
                }
                self.looked.turn = turn;
            }
            None => {}
        }
        if self.looked.holds.is_some() {
            ui.again(0.0);
        }
        let long = area.w + area.h;
        let ends = [-long, long].map(|by| [0, 1].map(|k| at[k] + along[k] * by));
        ui.line(ends[0], ends[1], 1.5, t::TEXT.thin(0.8));
        for (p, r) in [(at, 7.0), (knob, 5.0)] {
            ui.framed(around(p, r), t::PANEL, t::TEXT, r);
        }
    }

    /// Says which is which.
    fn names_of_two(&mut self, ui: &mut Ui, area: Rect, how: Compare, two: [usize; 2], slots: &Slots) {
        let names = two.map(|i| match &*slots.all[i].name {
            "" => format!("Slot {}", i + 1),
            name => format!("Slot {}  {name}", i + 1),
        });
        let word = |ui: &mut Ui, x: f32, right: bool, text: &str, color: Color| {
            let w = ui.width(text, Face::Plain, t::SMALL) + 14.0;
            let r = rect(if right { x - w } else { x }, area.y + 8.0, w, 20.0);
            ui.framed(r, t::APP.thin(0.8), color, t::RADIUS);
            ui.centered(r, text, Face::Plain, t::SMALL, t::TEXT);
        };
        match how {
            Compare::Difference => {
                let text = format!("What differs between {} and {}", names[0], names[1]);
                word(ui, area.x + 8.0, false, &text, t::AMBER);
                let mut row = rect(area.x + 8.0, area.y + 32.0, 150.0, 24.0);
                for gain in GAINS {
                    let on = self.looked.gain == gain;
                    let text = format!("x {gain}");
                    if ui.state_button(Id::of(("gain", gain as u32)), row.left(42.0), &text, on) {
                        self.looked.gain = gain;
                    }
                    row.left(4.0);
                }
            }
            Compare::Side => {
                word(ui, area.x + 8.0, false, &names[0], t::AMBER);
                let middle = area.x + (area.w / 2.0).round();
                word(ui, middle + 8.0, false, &names[1], t::CYAN);
                ui.line([middle, area.y], [middle, area.bottom()], 1.0, t::APP);
            }
            Compare::Wipe => {
                // turned by more than a quarter, the first one is at the right
                let turned = self.looked.turn.cos() < 0.0;
                let (a, b) = if turned { (1, 0) } else { (0, 1) };
                let colors = [t::AMBER, t::CYAN];
                word(ui, area.x + 8.0, false, &names[a], colors[a]);
                word(ui, area.right() - 8.0, true, &names[b], colors[b]);
            }
        }
    }

    /// The wheel zooms at the mouse, a drag moves, two clicks show all of it.
    fn move_picture(&mut self, ui: &mut Ui, area: Rect, lies: &Place, mouse: Option<([f32; 2], bool)>) {
        let touch = ui.touch(Id::of("picture"), area);
        let point = ui.at(1.0);
        let size = [lies.whole[0] * lies.zoom[0], lies.whole[1] * lies.zoom[1]];
        let middle = {
            let wide = if self.looked.how == Some(Compare::Side) {
                area.w / 2.0
            } else {
                area.w
            };
            [wide * point / 2.0, area.h * point / 2.0]
        };
        if touch.double {
            self.looked.zoomed = None;
            ui.again(0.0);
            return;
        }
        if touch.down && self.looked.holds.is_none() && ui.moved() != [0.0; 2] {
            let moved = ui.moved();
            let now = lies.part_of(middle);
            let to = [0, 1].map(|k| now[k] - moved[k] * point / size[k]);
            self.looked.zoomed = Some((to, lies.zoom[1]));
            ui.again(0.0);
        }
        let wheel = ui.wheel_over(area)[1];
        if let Some((mut at, right)) = mouse.filter(|_| wheel != 0.0) {
            if right {
                at[0] -= middle[0] * 2.0;
            }
            let old = lies.zoom[1];
            let mut new = (old * STEP.powf(wheel.signum())).clamp(ZOOMS[0], ZOOMS[1]);
            if (old < 0.999 && new > 1.0) || (old > 1.001 && new < 1.0) {
                new = 1.0; // nobody gets past 100 % without it
            }
            // what is under the mouse stays there
            let under = lies.part_of(at);
            let to = [0, 1].map(|k| under[k] - (at[k] - middle[k]) / (size[k] * new / old));
            self.looked.zoomed = Some((to, new));
            ui.again(0.0);
        }
    }

    /// The pixel at this part of the camera's whole picture, in words.
    fn pixel_under(&self, picture: &KeptPicture, part: [f32; 2]) -> Option<String> {
        let whole = picture.whole.map(|s| s as f32);
        let at = [0, 1].map(|k| (part[k] * whole[k]).floor() as i32 - picture.begin[k]);
        if (0..2).any(|k| at[k] < 0 || at[k] >= picture.size[k] as i32) {
            return None;
        }
        let at = at.map(|x| x as u32);
        let i = at[1] as usize * picture.size[0] as usize + at[0] as usize;
        let [r, g, b, _] = picture.light.get(i)?.map(f32::from);
        let mut text = format!("{}, {}   R {r:.3}  G {g:.3}  B {b:.3}", at[0], at[1]);
        if let Some(colors) = self.slots.colors.get().as_ref() {
            let [r, g, b] = colors.bytes([r, g, b], at);
            text += &format!("   #{r:02x}{g:02x}{b:02x}");
        }
        match picture.depth.get(i) {
            Some(0.0) => text += "   nothing there",
            Some(depth) => text += &format!("   {depth:.3} m away"),
            None => {}
        }
        Some(text)
    }

    /// What the picture is, or the pixel under the mouse, and at the right how large it is shown.
    fn foot(
        &mut self,
        ui: &mut Ui,
        mut r: Rect,
        picture: &KeptPicture,
        of: Option<&FinalNow>,
        under: Option<String>,
        zoom: f32,
    ) {
        let text = format!("{:.0} %", zoom * 100.0);
        let w = ui.width(&text, Face::Plain, t::SMALL);
        ui.label(r.cut_right(w), &text, Face::Plain, t::SMALL, t::TEXT_FAINT);
        r.cut_right(12.0);
        if let Some(under) = under {
            ui.label(r, &under, Face::Plain, t::SMALL, t::TEXT);
            ui.say(Id::of("pixel"), Role::Label, &under, r, |_| {});
            return;
        }
        let works = of.filter(|f| !f.now.stage.is_over());
        let text = match works {
            Some(one) => said(one),
            None => {
                let mut parts: Vec<String> = ["Scene", "Camera"]
                    .iter()
                    .filter_map(|n| picture.said(n))
                    .map(Into::into)
                    .collect();
                parts.push(format!("frame {}", picture.frame));
                parts.extend(picture.said("Size").map(Into::into));
                parts.extend(picture.said("Samples").map(|s| format!("{s} samples")));
                parts.extend(picture.said("EndedBy").map(|what| format!("ended by {what}")));
                parts.extend(picture.said("RenderTime").map(Into::into));
                if !picture.finished {
                    parts.push("not finished".into());
                }
                parts.join("   ")
            }
        };
        // what was left out or went wrong belongs to the picture
        let why = of.map(|f| &*f.now.why).filter(|w| !w.is_empty() && works.is_none());
        let w = ui.label(r, &text, Face::Plain, t::SMALL, t::TEXT_SOFT);
        if let Some(why) = why {
            let mut r = r;
            r.left(w + 14.0);
            ui.label(r, why, Face::Plain, t::SMALL, t::WARNING);
            ui.tip(Id::of("why"), r, ui.over(r), why);
        }
    }
}

/// How a picture was made, or what was set differently for two, in a box over it.
struct Made {
    area: Rect,
    /// The name of each setting, and how it was for the one and the other.
    rows: Vec<[String; 3]>,
    two: bool,
}

impl Made {
    const ROW: f32 = 20.0;

    fn of(over: Rect, picture: &KeptPicture, other: Option<&KeptPicture>) -> Made {
        let rows: Vec<[String; 3]> = match other {
            Some(other) => made_apart(picture, other),
            None => {
                let about = picture.about.iter().chain(picture.made.iter());
                let mut rows: Vec<_> = about
                    .map(|(name, text)| [name.clone(), text.clone(), String::new()])
                    .collect();
                rows.dedup();
                rows
            }
        };
        let wide = (over.w - 16.0).min(if other.is_some() { 520.0 } else { 400.0 });
        let high = (rows.len() as f32 * Self::ROW + 40.0).min(over.h - 50.0).max(40.0);
        Made {
            area: rect(over.right() - wide - 8.0, over.y + 34.0, wide, high),
            rows,
            two: other.is_some(),
        }
    }

    fn show(&self, ui: &mut Ui) {
        let title = match (self.two, self.rows.is_empty()) {
            (true, true) => "Nothing was set differently. What moved or changed its shape isn't compared",
            (true, false) => "Set differently",
            (false, _) => "How it was made",
        };
        let (me, r) = (Id::of("made"), self.area);
        ui.framed(r, t::PANEL.thin(0.94), t::EDGE, t::PANEL_RADIUS);
        let mut inner = r.inside(8.0);
        ui.label(inner.top(22.0), title, Face::Strong, t::SMALL, t::TEXT);
        ui.say(me, Role::List, title, r, |_| {});
        ui.scroll(me.and("list"), inner, self.rows.len() as f32 * Self::ROW, |ui, top| {
            for (i, [name, a, b]) in self.rows.iter().enumerate() {
                let mut row = rect(inner.x, top + i as f32 * Self::ROW, inner.w - 10.0, Self::ROW);
                if row.bottom() < inner.y || row.y > inner.bottom() {
                    continue;
                }
                let each = row.w * if self.two { 0.27 } else { 0.5 };
                if self.two {
                    ui.label(row.cut_right(each), b, Face::Plain, t::SMALL, t::CYAN);
                    row.cut_right(6.0);
                }
                let color = if self.two { t::AMBER } else { t::TEXT };
                ui.label(row.cut_right(each), a, Face::Plain, t::SMALL, color);
                row.cut_right(6.0);
                ui.label(row, name, Face::Plain, t::SMALL, t::TEXT_SOFT);
                ui.say(
                    me.and(("row", i)),
                    Role::ListItem,
                    &format!("{name}: {a} {b}"),
                    row,
                    |_| {},
                );
            }
        });
    }
}

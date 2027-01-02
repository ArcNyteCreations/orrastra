// SPDX-License-Identifier: GPL-3.0-or-later
//! The box with the kit pieces a person kept: a click takes one into the hand, to put it on faces, or puts it in the place of those that
//! are picked.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::KitPiece;
use orrastra_scene::{Name, Value};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Rect, TextField, Typed, Ui, rect, theme as t};

use crate::cutting::KIT;
use crate::form::middle;
use crate::thumbnail::Thumbnail;
use crate::{Inside, Then, Worked};

/// How wide one is in the box, and how much higher with its name.
const WIDE: f32 = 128.0;
const NAME: f32 = 28.0;
const BETWEEN: f32 = 8.0;
const ACROSS: usize = 5;

#[derive(Default)]
struct Listed {
    pieces: Vec<Shown>,
    looked: bool,
}

#[derive(Clone)]
struct Shown {
    piece: KitPiece,
    picture: Option<Arc<Thumbnail>>,
}

#[derive(Default)]
pub(crate) struct Kit {
    showing: bool,
    listed: Worked<Listed>,
    /// How often it was opened: each time the folder is looked into again.
    times: u64,
    /// Taken out just now.
    gone: HashSet<Name>,
    search: String,
    /// The next click changes the picked ones. Else it takes another one into the hand.
    swaps: bool,
    /// The one that was clicked, while its file is read.
    reads: Option<(Name, Receiver<Name>)>,
}

/// What a click in the box asks for.
enum Does {
    Take(usize),
    Open(PathBuf),
    Remove(Name),
    Folder(PathBuf),
    Keep,
}

impl Inside {
    pub(crate) fn kit_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("kit");
        let can_swap = self.now.kit_pieces().next().is_some();
        if self.look.boxed.take_if(|what| *what == "kit").is_some() {
            if ui.something_open() {
                ui.shut();
            }
            let kit = &mut self.kit;
            (kit.showing, kit.swaps) = (true, false);
            kit.times += 1;
            kit.gone.clear();
            kit.search.clear();
            ui.open(id, whole);
            ui.begin_typing(id.and("search"), "", true);
        }
        if !self.kit.showing {
            return;
        }
        if !ui.is_open(id) {
            self.shut_kit(ui);
            return;
        }
        if self.takes_read(ui) {
            return;
        }
        self.list_kit();
        let listed = self.kit.listed.get();
        let like = self.kit.search.to_lowercase();
        let kept: Vec<&Shown> = listed
            .pieces
            .iter()
            .filter(|s| !self.kit.gone.contains(&s.piece.name))
            .collect();
        let found: Vec<&Shown> = kept
            .iter()
            .copied()
            .filter(|s| s.piece.name.to_lowercase().contains(&like))
            .collect();
        let high = WIDE + NAME + BETWEEN;
        let rows = |many: usize| many.div_ceil(ACROSS) as f32 * high;
        let w = ACROSS as f32 * (WIDE + BETWEEN) + 12.0;
        let area = middle(whole, w + 28.0, 146.0 + rows(kept.len().max(1)).clamp(high, 3.0 * high));
        let (mut did, mut pictures) = (None, vec![]);
        let first = self.drawn.len().max(1);
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            ui.say(id, Role::Dialog, "Kit Pieces", area, |_| {});
            let mut inner = area.inside(14.0);
            ui.label(inner.top(28.0), "Kit Pieces", Face::Strong, t::TITLE, t::TEXT);
            let mut foot = inner.cut_bottom(40.0).cut_bottom(30.0);
            if !self.now.picked.is_empty() && ui.button(id.and("keep"), foot.left(190.0), "Keep as Kit Piece...", false)
            {
                did = Some(Does::Keep);
            }
            if let Some(one) = kept.first()
                && ui.button(id.and("folder"), foot.cut_right(130.0), "Show in Folder", false)
            {
                did = Some(Does::Folder(one.piece.path.clone()));
            }
            foot.left(12.0);
            if can_swap && !kept.is_empty() {
                let label = "Swap the picked one";
                if ui.check(id.and("swap"), foot.left(200.0), label, self.kit.swaps) {
                    self.kit.swaps = !self.kit.swaps;
                }
            }
            let how = TextField {
                label: "Search",
                face: Face::Plain,
                lines: false,
                framed: true,
            };
            match ui.text_field(id.and("search"), inner.top(32.0), &self.kit.search, how) {
                Some(Typed::Now(text)) => {
                    self.kit.search = text;
                    ui.scroll_to(id, inner, 0.0, 0.0);
                    ui.again(0.0);
                }
                // the first one that is found
                Some(Typed::Enter(_)) if !found.is_empty() => did = Some(Does::Take(0)),
                Some(Typed::Back(_)) => self.kit.showing = false,
                _ => {}
            }
            inner.top(8.0);
            if found.is_empty() {
                let text = match () {
                    () if !listed.looked => "Looking...",
                    () if kept.is_empty() => "None yet. Pick a part you made, then choose Keep as Kit Piece",
                    () => "None is called that",
                };
                ui.label(inner.top(30.0), text, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            ui.scroll(id, inner, rows(found.len()), |ui, top| {
                for (i, one) in found.iter().enumerate() {
                    let at = [i % ACROSS, i / ACROSS].map(|k| k as f32);
                    let r = rect(
                        inner.x + at[0] * (WIDE + BETWEEN),
                        top + at[1] * high,
                        WIDE,
                        WIDE + NAME,
                    );
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    let in_hand = self.look.kit.as_ref().is_some_and(|(name, _)| *name == one.piece.name);
                    let (does, drawn) = cell(ui, id.and(&*one.piece.name), r, one, in_hand, first + pictures.len());
                    pictures.extend(drawn);
                    did = did.take().or(match does {
                        Some(On::Picture) => Some(Does::Take(i)),
                        Some(On::Open) => Some(Does::Open(one.piece.path.clone())),
                        Some(On::Remove) => Some(Does::Remove(one.piece.name.clone())),
                        None => None,
                    });
                }
            });
        });
        self.recover.shows = pictures;
        match did {
            Some(Does::Take(i)) => {
                let (piece, desk) = (found[i].piece.clone(), self.desk.clone());
                let name = piece.name.clone();
                let text = self.work_out(move |_| piece.read().inspect_err(|e| desk.tell(&format!("{e:#}"), true)));
                self.kit.reads = Some((name, text));
                ui.again(0.0);
            }
            Some(Does::Open(path)) => {
                self.shut_kit(ui);
                self.leave_for(ui, Then::Open(path));
            }
            Some(Does::Remove(name)) => {
                self.desk.run("forget_kit_piece", [("name", Value::Text(name.clone()))]);
                self.kit.gone.insert(name);
                ui.again(0.0);
            }
            Some(Does::Folder(path)) => self.with_file("show_in_folder", &path),
            Some(Does::Keep) => {
                self.shut_kit(ui);
                self.go(ui, "keep_kit_piece");
            }
            None if !self.kit.showing => self.shut_kit(ui),
            None => {}
        }
    }

    /// The file of the one that was clicked is read: it goes into the hand or into the place of others. True when the box is shut.
    fn takes_read(&mut self, ui: &mut Ui) -> bool {
        let Some((name, text)) = self.kit.reads.take() else {
            return false;
        };
        let text = match text.try_recv() {
            Ok(text) => text,
            Err(TryRecvError::Empty) => {
                self.kit.reads = Some((name, text));
                return false;
            }
            Err(TryRecvError::Disconnected) => return false, // it was told why
        };
        if self.kit.swaps {
            let args = [("piece", Value::Text(text)), ("called", Value::Text(name))];
            self.desk.run("swap_kit_piece", args);
        } else {
            self.look.kit = Some((name, text));
            (self.look.tool, self.look.cuts) = (Some(KIT), KIT);
        }
        self.shut_kit(ui);
        true
    }

    fn shut_kit(&mut self, ui: &mut Ui) {
        if ui.is_open(Id::of("kit")) {
            ui.shut();
        }
        self.kit.showing = false;
        self.kit.reads = None;
        self.recover.shows = vec![];
        ui.again(0.0);
    }

    fn list_kit(&mut self) {
        let desk = self.desk.clone();
        let work = move |old: &Listed, job: &Arc<orrastra_core::Job>| {
            let all = desk.home().map(|home| home.kit()).unwrap_or_default();
            let mut pieces = vec![];
            for piece in all {
                job.check()?;
                let picture = match old.pieces.iter().find(|s| s.piece == piece) {
                    Some(known) => known.picture.clone(),
                    None => Thumbnail::read(&piece.picture_path()).ok().map(Arc::new), // one may have none
                };
                pieces.push(Shown { piece, picture });
            }
            Ok(Listed { pieces, looked: true })
        };
        let version = (self.kit.times, 0, 0);
        self.kit.listed.keep_up(&self.desk, "Kit Pieces", version, work);
    }
}

enum On {
    Picture,
    Open,
    Remove,
}

/// One of them: its picture, its name, and while the mouse is over it what else can be done with it.
fn cell(ui: &mut Ui, id: Id, r: Rect, one: &Shown, on: bool, place: usize) -> (Option<On>, Option<Arc<Thumbnail>>) {
    let mut below = r;
    let picture = below.top(WIDE);
    let (touch, over) = (ui.press(id, picture), ui.over(r));
    let edge = if on { t::AMBER } else { t::EDGE };
    ui.framed(
        picture,
        if touch.hover { t::ROW_HOVER } else { t::APP },
        edge,
        t::RADIUS,
    );
    if one.picture.is_some() {
        ui.picture(picture.inside(3.0), place as u32);
    } else {
        ui.icon(picture, "outliner_ob_mesh", 40.0, t::TEXT_FAINT);
    }
    let name = &one.piece.name;
    ui.say(id, Role::ListItem, name, picture, |n| n.set_selected(on));
    let mut did = touch.clicked.then_some(On::Picture);
    if over {
        let mut button = |icon, help, does| {
            let r = below.cut_right(26.0).center(24.0, 24.0);
            if ui.tool(id.and(help), r, icon, help, false, None) {
                did = Some(does);
            }
        };
        button(
            "cancel",
            "Remove it from the box. What was made with it stays",
            On::Remove,
        );
        button("file_folder", "Open its scene, to change it", On::Open);
    }
    ui.label(below.shrink(2.0, 0.0), name, Face::Plain, t::BODY, t::TEXT);
    (did, one.picture.clone())
}

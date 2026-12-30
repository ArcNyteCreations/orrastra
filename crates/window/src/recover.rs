// SPDX-License-Identifier: GPL-3.0-or-later
//! Work that was not saved, on screen: what is offered when Orrastra starts after a crash, the list under File > Recover, the
//! question when someone else changed the file, and the word that the disk takes nothing.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use orrastra_core::{Camera, Session};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Rect, Ui, rect, theme as t};

use crate::form::middle;
use crate::thumbnail::{self, Thumbnail, Wanted};
use crate::{Inside, Then};

/// How often a small picture of the view is kept, when something changed.
const PICTURES: Duration = Duration::from_secs(20);
/// How long a scene is left alone before its first one, so that it is on screen.
const FIRST: Duration = Duration::from_secs(2);

type Found = Vec<(Session, Option<Arc<Thumbnail>>)>;

#[derive(Default)]
pub(crate) struct Recover {
    /// What a job found last. None while it looks.
    found: Arc<Mutex<Option<Found>>>,
    /// Orrastra has just started: only what crashed is shown, and nothing when nothing did.
    offers: bool,
    shown: bool,
    /// Asked once whether to delete this one.
    sure: Option<PathBuf>,
    /// The question about the file is on screen.
    asks: bool,
    looked: Option<Camera>,
    /// The small pictures on screen, for the places 1 and up of the window's picture.
    shows: Vec<Arc<Thumbnail>>,
    /// What the last small picture shows, and when it was asked for.
    wanted: Option<(Arc<Wanted>, u64, Instant)>,
}

impl Recover {
    /// Those the window shows, and the one it would like of the 3D view.
    pub fn thumbnails(&mut self) -> (Vec<Arc<Thumbnail>>, Option<Arc<Wanted>>) {
        let wanted = self.wanted.as_ref().map(|w| &w.0).filter(|w| w.is_open());
        (std::mem::take(&mut self.shows), wanted.cloned())
    }
}

pub(crate) enum Conflicted {
    Over,
    Elsewhere,
    Cancel,
}

impl Inside {
    /// Orrastra has started: offers what a crash left behind.
    pub fn offer(&mut self) {
        self.recover.offers = true;
        self.find_sessions();
    }

    fn find_sessions(&mut self) {
        let (found, desk) = (Arc::default(), self.desk.clone());
        self.recover.found = Arc::clone(&found);
        self.desk.sessions(move |all| {
            let small = |s: &Session| Some(Arc::new(Thumbnail::read(s.picture.as_ref()?).ok()?));
            let all = all.into_iter().map(|s| (small(&s), s)).map(|(p, s)| (s, p)).collect();
            *found.lock().unwrap_or_else(PoisonError::into_inner) = Some(all);
            desk.wake();
        });
    }

    /// Notes where the window looks, and looks there again when a scene comes back.
    pub fn keep_look(&mut self, ui: &mut Ui) {
        if let Some(camera) = self.desk.came_back() {
            self.look.camera = camera;
        }
        if self.recover.looked != Some(self.look.camera) {
            self.recover.looked = Some(self.look.camera);
            self.desk.looks_from(&self.look.camera);
        }
        let Some(folder) = self.desk.session() else { return };
        let version = self.now.version;
        let same = self.recover.wanted.as_ref().filter(|w| w.0.folder == folder);
        let due = match same {
            Some((_, of, _)) if *of == version => return,
            Some((_, _, when)) => *when + PICTURES,
            // the first one of this scene
            None => Instant::now() + FIRST,
        };
        let left = due.saturating_duration_since(Instant::now());
        if same.is_some() && left.is_zero() {
            self.recover.wanted = Some((self.want(folder), version, Instant::now()));
        } else if same.is_none() {
            let first = self.want(folder);
            first.taken.store(true, Ordering::Relaxed); // not yet
            let then = (Instant::now() + FIRST).checked_sub(PICTURES);
            self.recover.wanted = then.map(|then| (first, 0, then));
            ui.again(FIRST.as_secs_f64());
        } else {
            ui.again(left.as_secs_f64());
        }
    }

    fn want(&self, folder: PathBuf) -> Arc<Wanted> {
        Arc::new(Wanted {
            folder,
            desk: self.desk.clone(),
            taken: AtomicBool::new(false),
        })
    }

    /// The list of sessions.
    pub(crate) fn recover_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("recover");
        if std::mem::take(&mut self.look.recover) {
            (self.recover.offers, self.recover.shown) = (false, true);
            self.find_sessions();
            ui.open(id, whole);
        }
        let found = self.recover.found.lock().unwrap_or_else(PoisonError::into_inner);
        let offers = self.recover.offers;
        let all: Found = found
            .iter()
            .flatten()
            .filter(|s| s.0.crashed || !offers)
            .cloned()
            .collect();
        let looks = found.is_none();
        drop(found);
        if offers && !self.recover.shown {
            if looks || ui.something_open() || self.leaving.is_some() {
                return; // whatever is open now goes first
            }
            if all.is_empty() {
                self.recover.offers = false;
                return;
            }
            self.recover.shown = true;
            ui.open(id, whole);
        }
        if !self.recover.shown {
            return;
        }
        if !ui.is_open(id) || offers && all.is_empty() {
            self.recover = Recover {
                looked: self.recover.looked,
                wanted: self.recover.wanted.take(),
                ..Recover::default()
            };
            if ui.is_open(id) {
                ui.shut();
            }
            return;
        }

        const ROW: f32 = 88.0;
        let rows = all.len().max(1) as f32 * ROW;
        let area = middle(whole, 720.0, 126.0 + rows.min(5.0 * ROW));
        let mut done = false;
        let mut chosen = None;
        let mut pictures = vec![];
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            let (title, more) = match (offers, all.len()) {
                (true, 1) => (
                    "Orrastra ended before this was saved",
                    "Open it to go on where you were.",
                ),
                (true, _) => (
                    "Orrastra ended before these were saved",
                    "Open one to go on where you were. The others stay under File > Recover.",
                ),
                (false, _) => (
                    "Recover",
                    "Work that was not saved, and scenes you closed in the last 7 days.",
                ),
            };
            ui.label(inner.top(24.0), title, Face::Strong, t::TITLE, t::TEXT);
            ui.label(inner.top(26.0), more, Face::Plain, t::BODY, t::TEXT_FAINT);
            ui.say(id, Role::Dialog, title, area, |_| {});
            let mut foot = inner.cut_bottom(38.0);
            foot.top(8.0);
            let last = if offers { "Later" } else { "Close" };
            done = ui.button(id.and("close"), foot.cut_right(100.0), last, false);
            if all.is_empty() {
                let text = if looks {
                    "Looking..."
                } else {
                    "There is nothing to recover"
                };
                ui.label(inner.top(ROW), text, Face::Plain, t::BODY, t::TEXT_SOFT);
            }
            ui.scroll(id, inner, all.len() as f32 * ROW, |ui, top| {
                for (i, (session, small)) in all.iter().enumerate() {
                    let r = rect(inner.x, top + i as f32 * ROW, inner.w - 8.0, ROW - 8.0);
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    if let Some(what) = self.session_row(ui, id.and(&session.folder), r, session, small, &mut pictures)
                    {
                        chosen = Some((session.folder.clone(), what));
                    }
                }
            });
        });
        match chosen {
            Some((folder, Row::Open)) => {
                ui.shut();
                self.leave_for(ui, Then::Recover(folder));
            }
            Some((folder, Row::Sure)) => self.recover.sure = Some(folder),
            Some((folder, what)) => {
                if let Some(found) = &mut *self.recover.found.lock().unwrap_or_else(PoisonError::into_inner) {
                    found.retain(|(s, _)| s.folder != folder);
                }
                let desk = self.desk.clone();
                let then = move || desk.wake();
                match what {
                    Row::Delete => self.desk.delete_session(&folder, then),
                    _ => self.desk.put_away(&folder, then),
                }
                ui.again(0.0);
            }
            None if done => ui.shut(),
            None => {}
        }
        self.recover.shows = pictures;
    }

    fn session_row(
        &self,
        ui: &mut Ui,
        id: Id,
        r: Rect,
        session: &Session,
        small: &Option<Arc<Thumbnail>>,
        pictures: &mut Vec<Arc<Thumbnail>>,
    ) -> Option<Row> {
        ui.fill(r, t::CARD, t::RADIUS);
        let mut row = r.inside(4.0);
        let [w, h] = thumbnail::SIZE.map(|s| s as f32 / 2.0);
        let picture = row.left(w).center(w, h.min(row.h));
        ui.fill(picture, t::APP, 0.0);
        if let Some(small) = small {
            pictures.push(small.clone());
            ui.picture(picture, pictures.len() as u32); // 0 is the 3D view
        }
        row.left(12.0);

        let mut chosen = None;
        let name = &session.name;
        let mut buttons = row.cut_right(196.0).center(196.0, 30.0);
        if ui.button(id.and("open"), buttons.cut_right(90.0), "Open", session.crashed) {
            chosen = Some(Row::Open);
        }
        buttons.cut_right(8.0);
        let sure = self.recover.sure.as_ref() == Some(&session.folder);
        let (word, what) = match () {
            () if self.recover.offers => ("Put Away", Row::Away),
            () if sure => ("Really?", Row::Delete),
            () => ("Delete", Row::Sure),
        };
        let away = buttons.cut_right(98.0);
        if ui.button(id.and(word), away, word, false) {
            chosen = Some(what);
        }
        let help = match word {
            "Put Away" => "Don't offer this again. It stays under File > Recover for 7 days",
            _ => "Delete what was kept of this session for good. Files you saved stay",
        };
        ui.tip(id.and(word), away, ui.over(away), help);

        row.cut_right(10.0);
        row.top(8.0);
        ui.label(row.top(22.0), name, Face::Strong, t::BODY, t::TEXT);
        let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let when = ago(SystemTime::now().duration_since(session.when).unwrap_or_default());
        let objects = count(session.objects, "object");
        let about = format!("{when},  {objects},  {} to undo", count(session.steps, "step"));
        ui.label(row.top(19.0), &about, Face::Plain, t::SMALL, t::TEXT_SOFT);
        let (last, color) = match &session.file {
            _ if session.tried && session.crashed => (
                "Orrastra ended while this was being opened. It may again".to_owned(),
                t::WARNING,
            ),
            Some(file) => (file.display().to_string(), t::TEXT_FAINT),
            None => ("Never saved to a file".to_owned(), t::TEXT_FAINT),
        };
        ui.label(row.top(19.0), &last, Face::Plain, t::SMALL, color);
        ui.say(id, Role::ListItem, &format!("{name}, {about}"), r, |_| {});
        chosen
    }

    /// Someone else changed the file since it was opened. Asks what to do, and says so when it is over.
    pub(crate) fn ask_about_conflict(&mut self, ui: &mut Ui, whole: Rect) -> Option<Conflicted> {
        let id = Id::of("conflict");
        let conflict = self.desk.conflict()?;
        if !ui.is_open(id) {
            if std::mem::take(&mut self.recover.asks) {
                self.desk.forget_conflict(); // Escape, or a click beside it
                return Some(Conflicted::Cancel);
            }
            self.recover.asks = true;
            ui.open(id, whole);
        }
        let area = middle(whole, 560.0, 146.0);
        let mut answer = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            let file = conflict.file.file_name().unwrap_or_default().to_string_lossy();
            let ask = format!("{file} was changed by someone else");
            ui.label(inner.top(24.0), &ask, Face::Strong, t::TITLE, t::TEXT);
            ui.say(id, Role::Dialog, &ask, area, |_| {});
            let since = SystemTime::UNIX_EPOCH + Duration::from_millis(conflict.written);
            let when = ago(SystemTime::now().duration_since(since).unwrap_or_default());
            let more = format!("That was {when}, after you opened or saved it here.");
            ui.label(inner.top(22.0), &more, Face::Plain, t::BODY, t::TEXT_SOFT);
            let more = "Save Over keeps theirs beside it, with \"(theirs)\" in its name.";
            ui.label(inner.top(22.0), more, Face::Plain, t::BODY, t::TEXT_FAINT);
            let mut row = inner.cut_bottom(30.0);
            if ui.button(id.and("elsewhere"), row.cut_right(110.0), "Save As...", true) || ui.key("Return") {
                answer = Some(Conflicted::Elsewhere);
            }
            row.cut_right(8.0);
            if ui.button(id.and("over"), row.cut_right(110.0), "Save Over", false) {
                answer = Some(Conflicted::Over);
            }
            row.cut_right(8.0);
            if ui.button(id.and("cancel"), row.cut_right(90.0), "Cancel", false) {
                answer = Some(Conflicted::Cancel);
            }
        });
        if answer.is_some() {
            self.recover.asks = false;
            self.desk.forget_conflict();
            ui.shut();
        }
        answer
    }

    /// Says for as long as it is so that a crash would lose work now.
    pub fn say_trouble(&mut self, ui: &mut Ui, view: Rect) {
        let Some(why) = self.desk.trouble() else { return };
        let text = format!("A crash would lose your last changes: they can't be written down. {why}");
        let w = (ui.width(&text, Face::Plain, t::BODY) + 44.0).min(view.w - 24.0);
        let r = rect(view.x + (view.w - w) / 2.0, view.bottom() - 92.0, w, 36.0);
        ui.framed(r, t::PANEL, t::WARNING, t::PANEL_RADIUS);
        let mut inner = r.shrink(10.0, 0.0);
        ui.icon(inner.left(24.0), "error", 16.0, t::WARNING);
        ui.label(inner, &text, Face::Plain, t::BODY, t::TEXT);
        ui.say(Id::of("trouble"), Role::Alert, &text, r, |_| {});
    }
}

#[derive(Clone, Copy)]
enum Row {
    Open,
    Away,
    Sure,
    Delete,
}

fn ago(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    let (n, what) = match minutes {
        0 => return "just now".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{n} {what}{} ago", if n == 1 { "" } else { "s" })
}

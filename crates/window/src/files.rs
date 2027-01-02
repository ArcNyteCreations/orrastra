// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything about files that opens over the window: files used before, older versions, outside files, what nothing uses, another
//! scene to bring something in from, a file that is damaged, and the questions before something is lost.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use orrastra_core::{Broken, Camera, Desk, Job, Recent, RowKind, State, Urgency, unused};
use orrastra_exchange::usd::is_usd;
use orrastra_exchange::{ENDINGS as MODELS, is_model};
use orrastra_nodes::light::light_of;
use orrastra_scene::one_file::{self, Along};
use orrastra_scene::{Name, Scene, User, Value, data, outside};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Rect, TextField, Typed, Ui, rect, theme as t};

use crate::form::middle;
use crate::{File, Inside, Then, Worked, names};

/// How files end that are taken for a sky when they fall on the window. They hold light, which other pictures don't.
const SKIES: [&str; 2] = ["hdr", "exr"];

/// What is open.
#[derive(Clone)]
enum Boxed {
    Recent,
    Older,
    Files,
    Unused,
    Note,
    /// Something of another scene is chosen.
    Bring(PathBuf),
    Broken(Broken),
    /// A scene file fell on the window.
    Dropped(PathBuf),
    Asks(Question),
    /// Which outside files may come along, before this command.
    Along(&'static str),
    /// What of a material goes into a file.
    Send,
}

/// A question before something that can't be undone, or that can be done in two ways.
#[derive(Clone)]
struct Question {
    text: String,
    more: String,
    yes: (String, Does),
    other: Option<(String, Does)>,
}

#[derive(Clone)]
enum Does {
    Run(&'static str),
    /// Uses other files in place of these.
    Paths(HashMap<Name, Name>),
}

/// What a box shows. A job gets it: a file on a server that is gone takes seconds to say so.
#[derive(Default)]
struct Listed {
    recent: Vec<Recent>,
    /// Kept files: when each was written, and how big it is.
    older: Vec<(PathBuf, i64, u64)>,
    outside: Vec<Outside>,
    /// Outside files that can come along.
    along: Vec<Along>,
    /// Pieces of the scene's own data that are not in the folder beside it.
    data: usize,
    unused: Vec<(Name, String)>,
    /// Data on the disk that nothing names, in bytes.
    disk: u64,
    /// Of the scene in this file, which is another one than was chosen when that was packed.
    things: Vec<Thing>,
    from: Option<PathBuf>,
    /// Why there is nothing to show.
    why: Option<String>,
}

impl Outside {
    fn is_missing(&self) -> bool {
        self.size.is_none() && self.server.is_none()
    }
}

struct Outside {
    path: Name,
    /// None when it is missing, or when the server it is on [waits](outside::waits).
    size: Option<u64>,
    server: Option<String>,
    users: Vec<User>,
}

/// An object or a collection of another scene.
struct Thing {
    id: Name,
    label: String,
    collection: bool,
}

impl Thing {
    /// An object and a collection can have the same id.
    fn key(&self) -> Name {
        format!("{}{}", if self.collection { "collection " } else { "object " }, self.id).into()
    }
}

/// Missing files that lie beside one that was found by hand, and that one: each old path with its new one.
type Offer = (HashMap<Name, Name>, (Name, Name));

#[derive(Default)]
pub struct Files {
    open: Option<Boxed>,
    /// It is on screen, not only asked for.
    showing: bool,
    listed: Worked<Listed>,
    /// How often something was opened: each time is worked out anew.
    times: u64,
    /// Taken out of the list of recent files just now.
    gone: HashSet<PathBuf>,
    /// The line that was clicked last, or those chosen to be brought in or to come along.
    chosen: BTreeSet<Name>,
    /// The likely ones among those that may come along are chosen; the rest is the person's.
    began: bool,
    /// What may come along into the file that is asked for now.
    may: Vec<Name>,
    search: String,
    note: String,
    /// Whose note is written, if not the scene's own: an object or a collection.
    note_of: Option<(RowKind, Name)>,
    /// The file a dialog looks for another one for.
    relink: Option<Name>,
    offer: Arc<Mutex<Option<Offer>>>,
    /// How many outside files, and pieces of own data, were missing when the scene was opened, and how many files are on a server
    /// that nobody said may be looked at. By the scene, and by how often that was looked at.
    missing: Worked<[usize; 3]>,
    looked: u64,
    lacks: [usize; 3],
    /// The bar about it was sent away, for this scene.
    quiet: Option<u64>,
    /// All of the scene is to be shown once it is there, unless the person looks around before that. From here.
    frames: Option<Camera>,
}

const WIDE: f32 = 760.0;
const MOST: usize = 14; // lines, the rest is scrolled to

impl Inside {
    fn open_box(&mut self, ui: &mut Ui, what: Boxed) {
        let files = &mut self.files;
        (files.open, files.showing) = (Some(what), false);
        files.times += 1;
        files.listed = Worked::default();
        files.gone.clear();
        files.chosen.clear();
        files.began = false;
        files.search.clear();
        ui.focus = None; // what is being typed is part of the scene
        ui.again(0.0);
    }

    /// A file fell on the window.
    pub fn dropped(&mut self, ui: &mut Ui, path: &Path) {
        let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        if ending.eq_ignore_ascii_case("orrastra") || ending.eq_ignore_ascii_case("orrun") {
            self.open_box(ui, Boxed::Dropped(path.into()));
        } else if is_model(path) {
            self.import_model(path);
        } else if ending.eq_ignore_ascii_case("mtlx") || is_usd(path) {
            self.import_material(path);
        } else if SKIES.iter().any(|sky| ending.eq_ignore_ascii_case(sky)) {
            self.sky_picture(path);
        } else if ending.eq_ignore_ascii_case("ies") {
            self.light_file(path);
        } else {
            let name = outside::file_name(&path.to_string_lossy()).to_owned();
            let kinds = MODELS.map(|ending| format!(".{ending}")).join(" and ");
            let text = format!(
                "{name} can't be opened this way. Scenes, models ({kinds}), materials (.mtlx and USD), sky pictures (.hdr and .exr) and light files (.ies) can"
            );
            self.desk.tell(&text, true);
        }
    }

    pub fn sky_picture(&self, path: &Path) {
        outside::trust(&path.to_string_lossy()); // the person chose it there
        self.with_file("add_sky_picture", path);
    }

    /// How the maker of a lamp measured it, for the active light.
    fn light_file(&self, path: &Path) {
        let scene = &self.now.scene;
        let active = self.now.active.as_ref().and_then(|id| scene.objects().get(id));
        let Some(node) = active.and_then(|object| light_of(scene, object)) else {
            let text = "An IES file is for a light. Click a light first, then drop the file again";
            self.desk.tell(text, true);
            return;
        };
        let kind = scene.nodes().get(node).and_then(|n| n.setting("kind"));
        if kind.and_then(Value::text) == Some("sun") {
            self.desk
                .tell("A sun takes no IES file. Click a point, spot or area light first", true);
            return;
        }
        let path = path.to_string_lossy();
        outside::trust(&path); // the person chose it there
        let all = [
            ("node", Value::Text(node.clone())),
            ("param", "ies_file".into()),
            ("value", path.as_ref().into()),
        ];
        self.desk.run("set_node_param", all);
    }

    pub fn import_model(&self, path: &Path) {
        outside::trust(&path.to_string_lossy()); // the person chose it there
        self.with_file("import_scene", path);
    }

    pub fn import_material(&self, path: &Path) {
        outside::trust(&path.to_string_lossy()); // the person chose it there
        self.with_file("import_materials_of", path);
    }

    /// A scene was chosen to bring something in from.
    pub fn bring_from(&mut self, ui: &mut Ui, path: &Path) {
        self.open_box(ui, Boxed::Bring(path.into()));
    }

    /// For a setting of a node that names a file.
    pub fn file_chosen(&mut self, path: &Path) {
        let Some((node, setting)) = self.file_for.take() else {
            return;
        };
        let path = path.to_string_lossy();
        outside::trust(&path); // the person chose it there
        let all = [
            ("node", Value::Text(node)),
            ("param", Value::Text(setting)),
            ("value", path.as_ref().into()),
        ];
        self.desk.run("set_node_param", all);
    }

    /// Another file was chosen in place of a missing one. When others of its folder are there too, both ways are offered.
    pub fn relinked(&mut self, path: &Path) {
        let Some(old) = self.files.relink.take() else { return };
        outside::trust(&path.to_string_lossy()); // the person chose it there
        let new = Name::from(outside::in_place_of(&old, &path.to_string_lossy()));
        let (desk, scene, offer) = (self.desk.clone(), self.now.scene.clone(), self.files.offer.clone());
        self.desk.jobs().start(
            "relink",
            "Looking for the others",
            Urgency::Window,
            move |_| {
                let mut looker = outside::Looker::default();
                let all = scene.outside().into_keys();
                let others: Vec<Name> = all.filter(|p| *p != old && looker.find(p).is_none()).collect();
                Ok((outside::along_with(&old, &new, &others), (old, new)))
            },
            move |did| match did {
                Ok((others, one)) if others.is_empty() => change_paths(&desk, [one].into()),
                Ok(found) => {
                    *offer.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
                    desk.wake();
                }
                Err(e) => desk.tell(&format!("{e:#}"), true),
            },
        );
    }

    /// Commands about files that open something here. False for the others.
    pub fn files_do(&mut self, ui: &mut Ui, id: &str) -> bool {
        let old = |s: &State| s.file.as_ref().is_none_or(|f| f.extension() == Some("orrun".as_ref()));
        let ask = |text: &str, more: &str, yes: &str, id| {
            Boxed::Asks(Question {
                text: text.into(),
                more: more.into(),
                yes: (yes.into(), Does::Run(id)),
                other: None,
            })
        };
        match id {
            "load_scene" => self.file = Some(File::Open),
            "save_scene" => self.file = Some(File::Save),
            // neither a file of the old app nor one of a newer Orrastra is written over
            "save" | "save_incremental" if old(&self.now) || id == "save" && self.now.scene.newer().is_some() => {
                self.file = Some(File::Save);
            }
            "save_copy" => self.file = Some(File::Copy),
            "pack_scene" => self.open_box(ui, Boxed::Along("pack_scene")),
            "collect_files" if self.now.file.is_some() => self.open_box(ui, Boxed::Along("collect_files")),
            "bring_in" => self.file = Some(File::Bring),
            "link_scene" => self.file = Some(File::Link),
            "cut_like_file" => self.file = Some(File::Drawing),
            "import_scene" => self.file = Some(File::Model),
            "import_materials_of" => self.file = Some(File::Material),
            "export_material" => {
                self.begin_sending();
                self.open_box(ui, Boxed::Send);
            }
            "add_sky_picture" => self.file = Some(File::Sky),
            "make_town" => self.file = Some(File::Town),
            "find_files" => self.file = Some(File::Folder),
            "open_older" => self.file = Some(File::Older),
            "change_paths" => self.open_box(ui, Boxed::Files),
            "set_note" => {
                let note = self.now.scene.top("note").and_then(Value::text);
                self.files.note = note.unwrap_or_default().to_owned();
                self.files.note_of = None;
                self.open_box(ui, Boxed::Note);
            }
            "revert" if self.now.changed() => self.open_box(
                ui,
                ask(
                    "Go back to the saved file?",
                    "What changed since the last save is lost.",
                    "Revert",
                    "revert",
                ),
            ),
            "save_startup" => self.open_box(
                ui,
                ask(
                    "Start every new scene like this one?",
                    "New will open a copy of the scene as it is now, with its view.",
                    "Save",
                    "save_startup",
                ),
            ),
            "forget_startup" => self.open_box(
                ui,
                ask(
                    "Start new scenes empty again?",
                    "Your startup scene is deleted.",
                    "Reset",
                    "forget_startup",
                ),
            ),
            "forget_recent" => self.open_box(
                ui,
                ask(
                    "Clear the list of recent files?",
                    "The files themselves stay.",
                    "Clear",
                    "forget_recent",
                ),
            ),
            _ => return false,
        }
        ui.again(0.0);
        true
    }

    /// The box about files that is open, if one is.
    pub fn files_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("files");
        let asked = match self.look.boxed.take() {
            Some("recent") => Some(Boxed::Recent),
            Some("older") => Some(Boxed::Older),
            Some("files") => Some(Boxed::Files),
            Some("unused") => Some(Boxed::Unused),
            _ => None,
        };
        let offer = self.files.offer.lock().unwrap_or_else(PoisonError::into_inner).take();
        let offer = offer.map(|(others, one)| {
            let many = others.len();
            let these = if many == 1 { "file is" } else { "files are" };
            let all = others.into_iter().chain([one.clone()]).collect();
            Boxed::Asks(Question {
                text: format!("{many} more missing {these} there too"),
                more: "They lie as they did beside the one you chose.".into(),
                yes: ("Use All".into(), Does::Paths(all)),
                other: Some(("Only This One".into(), Does::Paths([one].into()))),
            })
        });
        let broken = self.desk.take_broken().map(Boxed::Broken);
        if let Some(what) = asked.or(offer).or(broken) {
            if matches!(what, Boxed::Broken(_)) {
                self.message_is_old(); // the box says the same
            }
            self.open_box(ui, what);
        }
        let Some(what) = self.files.open.clone() else { return };
        if !self.files.showing {
            if ui.something_open() {
                ui.shut();
            }
            ui.open(id, whole);
            self.files.showing = true;
            if matches!(what, Boxed::Bring(_)) {
                ui.begin_typing(id.and("search"), "", true);
            }
            if matches!(what, Boxed::Note) {
                ui.begin_typing(id.and("note"), &self.files.note.clone(), false);
            }
        } else if !ui.is_open(id) {
            self.shut_files(ui);
            return;
        }
        self.list_files(&what);
        match what {
            Boxed::Recent => self.recent_box(ui, whole, id),
            Boxed::Older => self.older_box(ui, whole, id),
            Boxed::Files => self.outside_box(ui, whole, id),
            Boxed::Unused => self.unused_box(ui, whole, id),
            Boxed::Note => self.note_box(ui, whole, id),
            Boxed::Bring(from) => self.bring_box(ui, whole, id, &from),
            Boxed::Broken(broken) => self.broken_box(ui, whole, id, &broken),
            Boxed::Dropped(path) => self.dropped_box(ui, whole, id, &path),
            Boxed::Asks(question) => self.question_box(ui, whole, id, &question),
            Boxed::Along(go) => self.along_box(ui, whole, id, go),
            Boxed::Send => {
                if self.sending_box(ui, whole, id) {
                    self.shut_files(ui);
                }
            }
        }
    }

    fn shut_files(&mut self, ui: &mut Ui) {
        if ui.is_open(Id::of("files")) {
            ui.shut();
        }
        self.files.open = None;
        self.files.looked += 1; // files may have been found
        ui.again(0.0);
    }

    fn list_files(&mut self, what: &Boxed) {
        // Those that show the scene follow it; the others are looked at once.
        let version = match what {
            Boxed::Files | Boxed::Unused => self.now.version,
            _ => 0,
        };
        let (desk, now, what) = (self.desk.clone(), self.now.clone(), what.clone());
        let work = move |_: &Listed, job: &Arc<Job>| {
            let mut listed = Listed::default();
            match &what {
                Boxed::Recent => listed.recent = desk.home().map(|h| h.recent()).unwrap_or_default(),
                Boxed::Older => {
                    let file = now.place();
                    listed.older = file.map(|f| with_dates(&orrastra_scene::older(f))).unwrap_or_default();
                }
                Boxed::Broken(broken) => listed.older = with_dates(&broken.older),
                Boxed::Files => {
                    listed.outside = outside_of(&now.scene);
                    listed.data = now.scene.unfilled();
                }
                Boxed::Unused => {
                    let (nodes, kinds) = unused(&now.scene);
                    let name = |id: &Name| now.scene.nodes().get(id).map(|_| now.scene.title(id));
                    let nodes = nodes.into_iter().map(|id| (name(&id).unwrap_or_default(), id));
                    listed.unused = nodes.map(|(name, id)| (id, name)).collect();
                    let materials = now.scene.unused_materials().into_iter();
                    listed.unused.extend(materials.map(|id| {
                        let label = now.scene.materials().get(&id).and_then(|m| m.label().cloned());
                        let name = format!("{}, a material", label.as_ref().unwrap_or(&id));
                        (id, name)
                    }));
                    listed.unused.extend(
                        kinds
                            .into_iter()
                            .map(|k| (k.clone(), format!("{k}, a node made of nodes"))),
                    );
                    let file = now.file.as_deref().filter(|f| data::folder(f).is_dir());
                    let did = file.and_then(|f| data::clean_up(f, true).ok());
                    listed.disk = did.map_or(0, |d| d.before - d.after);
                }
                Boxed::Along(go) => {
                    listed.along = one_file::along(&now.scene, now.source());
                    let packs = *go == "pack_scene";
                    listed.along.retain(|a| packs || !a.beside);
                    listed.along.sort_by_key(|a| a.is_sure()); // the others first
                }
                Boxed::Bring(from) => match one_file::open_any(from, |part| job.is_at(part)) {
                    Ok((scene, there)) => {
                        if there != *from {
                            let folder = there.parent().unwrap_or(&there).display();
                            desk.tell(&format!("Unpacked into {folder}"), false);
                        }
                        listed.things = things(&scene);
                        listed.from = Some(there);
                    }
                    Err(e) => listed.why = Some(format!("{e:#}")),
                },
                _ => {}
            }
            Ok(listed)
        };
        self.files
            .listed
            .keep_up(&self.desk, "Files", (self.files.times, version, 0), work);
    }

    fn recent_box(&mut self, ui: &mut Ui, whole: Rect, id: Id) {
        let listed = self.files.listed.get();
        let all: Vec<&Recent> = listed
            .recent
            .iter()
            .filter(|r| !self.files.gone.contains(&r.path))
            .collect();
        let mut did = None;
        let area = middle(whole, WIDE, 104.0 + lines(all.len()) * LINE);
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Open Recent");
            let mut foot = inner.cut_bottom(36.0).cut_bottom(30.0);
            if ui.button(id.and("clear"), foot.left(110.0), "Clear List...", false) && !all.is_empty() {
                did = Some(Row::Clear);
            }
            if ui.button(id.and("open"), foot.cut_right(140.0), "Open Another...", false) {
                did = Some(Row::Other);
            }
            if all.is_empty() {
                let text = if self.files.listed.is_done((self.files.times, 0, 0)) {
                    "The scenes you open and save are listed here"
                } else {
                    "Looking..."
                };
                ui.label(inner.top(LINE), text, Face::Plain, t::BODY, t::TEXT_FAINT);
                return;
            }
            rows(ui, id, inner, all.len(), |ui, i, mut r| {
                let one = all[i];
                let path = one.path.to_string_lossy();
                let me = id.and(&*path);
                let tools = r.cut_right(64.0);
                let touch = line(ui, me, r, false);
                if small(
                    ui,
                    me.and("forget"),
                    tools,
                    1,
                    "cancel",
                    "Take out of this list\nThe file itself stays",
                ) {
                    did = Some(Row::Forget(one.path.clone()));
                }
                if small(ui, me.and("show"), tools, 0, "file_folder", "Show in Folder") {
                    did = Some(Row::Show(one.path.clone()));
                }
                let mut text = r.shrink(8.0, 0.0);
                let (color, right) = if one.there {
                    (t::TEXT, ago(one.when))
                } else {
                    (t::TEXT_OFF, "not found".into())
                };
                let w = ui.width(&right, Face::Plain, t::SMALL);
                ui.label(text.cut_right(w), &right, Face::Plain, t::SMALL, t::TEXT_FAINT);
                text.cut_right(12.0);
                let name = outside::file_name(&path).to_owned();
                ui.label(text.left((text.w * 0.5).min(300.0)), &name, Face::Plain, t::BODY, color);
                text.left(10.0);
                ui.label(text, &folder_text(&path), Face::Plain, t::SMALL, t::TEXT_OFF);
                let count = if one.objects == 1 { "object" } else { "objects" };
                ui.tip(me, r, touch.hover, &format!("{path}\n{} {count}", one.objects));
                ui.say(me, Role::MenuItem, &name, r, |_| {});
                if touch.clicked && one.there {
                    did = Some(Row::Open(one.path.clone()));
                }
            });
        });
        self.did(ui, did);
    }

    fn older_box(&mut self, ui: &mut Ui, whole: Rect, id: Id) {
        let listed = self.files.listed.get();
        let done = self.files.listed.is_done((self.files.times, 0, 0));
        let area = middle(whole, WIDE, 92.0 + lines(listed.older.len()) * LINE);
        let mut did = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &format!("Older Versions of {}", self.now.name()));
            let text = "An older version opens without a name. This scene's file stays as it is.";
            ui.label(inner.top(24.0), text, Face::Plain, t::SMALL, t::TEXT_FAINT);
            if listed.older.is_empty() {
                let text = if done {
                    "None yet: the first comes with the second save"
                } else {
                    "Looking..."
                };
                ui.label(inner.top(LINE), text, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            did = older_rows(ui, id, inner, &listed.older);
        });
        self.did(ui, did);
    }

    fn broken_box(&mut self, ui: &mut Ui, whole: Rect, id: Id, broken: &Broken) {
        let older = &self.files.listed.get().older;
        let title = format!("{} can't be opened", outside::file_name(&broken.path.to_string_lossy()));
        // the reason begins with the same words
        let why = broken.why.strip_prefix(&title).and_then(|rest| rest.strip_prefix(": "));
        let text = wrapped(ui, why.unwrap_or(&broken.why), WIDE - 28.0);
        let tall = 124.0 + text.len() as f32 * 20.0 + lines(older.len()) * LINE;
        let area = middle(whole, WIDE, tall);
        let mut did = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &title);
            for line in &text {
                ui.label(inner.top(20.0), line, Face::Plain, t::BODY, t::TEXT_SOFT);
            }
            let mut foot = inner.cut_bottom(30.0);
            if ui.button(
                id.and("open"),
                foot.cut_right(140.0),
                "Open Another...",
                older.is_empty(),
            ) {
                did = Some(Row::Other);
            }
            foot.cut_right(8.0);
            if ui.button(id.and("show"), foot.cut_right(130.0), "Show in Folder", false) {
                did = Some(Row::Show(broken.path.clone()));
            }
            inner.top(6.0);
            let say = if older.is_empty() {
                "No older version of it was found beside it. The scene you had open is still here."
            } else {
                "These older versions are beside it. Click one to open it:"
            };
            ui.label(inner.top(24.0), say, Face::Plain, t::BODY, t::TEXT_FAINT);
            did = did.take().or(older_rows(ui, id, inner, older));
        });
        self.did(ui, did);
    }

    fn outside_box(&mut self, ui: &mut Ui, whole: Rect, id: Id) {
        let listed = self.files.listed.get();
        let several = self.desk.several();
        let several: Vec<(&Name, &Name)> = several
            .iter()
            .filter(|(old, _)| listed.outside.iter().any(|o| o.path == **old && o.size.is_none()))
            .flat_map(|(old, all)| all.iter().map(move |new| (old, new)))
            .collect();
        let missing = listed.outside.iter().filter(|o| o.is_missing()).count();
        // one after the other: each is a question of its own
        let server = listed.outside.iter().find_map(|o| o.server.clone());
        let own = data_words(listed.data, &self.now);
        let many = listed.outside.len();
        let tall = 110.0
            + lines(many) * LINE
            + if several.is_empty() {
                0.0
            } else {
                34.0 + several.len().min(6) as f32 * LINE
            }
            + if own.is_some() { 26.0 } else { 0.0 }
            + if server.is_some() { 34.0 } else { 0.0 };
        let area = middle(whole, 900.0, tall);
        let mut did = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Outside Files");
            let mut foot = inner.cut_bottom(36.0).cut_bottom(30.0);
            if ui.button(id.and("find"), foot.left(150.0), "Find in a Folder...", missing > 0) {
                did = Some(Row::Go("find_files"));
            }
            for (go, name, wide) in [
                ("pack_scene", "Pack into One File...", 160.0),
                ("collect_files", "Collect Files...", 120.0),
            ] {
                if ui.button(id.and(go), foot.cut_right(wide), name, false) {
                    did = Some(Row::Go(go));
                }
                foot.cut_right(8.0);
            }
            if let Some(own) = &own {
                ui.label(inner.top(26.0), own, Face::Plain, t::BODY, t::WARNING);
            }
            if let Some(server) = &server {
                let mut r = inner.top(34.0);
                let button = r.cut_right(110.0).center(110.0, 28.0);
                let text =
                    format!("Looking for files on the server {server} signs you in there. Do you know that server?");
                ui.label(r, &text, Face::Plain, t::BODY, t::WARNING);
                if ui.button(id.and("server"), button, "Look There", false) {
                    did = Some(Row::Trust(server.clone()));
                }
            }
            if !several.is_empty() {
                let mut part = inner.cut_bottom(34.0 + several.len().min(6) as f32 * LINE);
                let text = "These may be the right ones. Click the one to use:";
                ui.label(part.top(30.0), text, Face::Plain, t::BODY, t::WARNING);
                rows(ui, id.and("several"), part, several.len(), |ui, i, r| {
                    let (old, new) = several[i];
                    let me = id.and(("place", &**old, &**new));
                    let touch = line(ui, me, r, false);
                    ui.label(r.shrink(8.0, 0.0), new, Face::Plain, t::BODY, t::TEXT);
                    ui.say(me, Role::MenuItem, new, r, |_| {});
                    if touch.clicked {
                        did = Some(Row::Use(old.clone(), new.clone()));
                    }
                });
            }
            if many == 0 {
                let done = self.files.listed.is_done((self.files.times, self.now.version, 0));
                let text = if done {
                    "This scene uses no other files"
                } else {
                    "Looking..."
                };
                ui.label(inner.top(LINE), text, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            rows(ui, id, inner, many, |ui, i, mut r| {
                let one = &listed.outside[i];
                let me = id.and(&*one.path);
                let change = r.cut_right(84.0).center(76.0, 24.0);
                let tools = r.cut_right(34.0);
                let touch = line(ui, me, r, self.files.chosen.contains(&one.path));
                if ui.button(me.and("change"), change, "Choose...", false) {
                    did = Some(Row::Change(one.path.clone()));
                }
                ui.tip(me.and("change"), change, ui.over(change), "Use another file instead");
                if small(ui, me.and("show"), tools, 0, "file_folder", "Show in Folder") {
                    did = Some(Row::Show(PathBuf::from(&*one.path)));
                }
                let mut text = r.shrink(8.0, 0.0);
                let used = match one.users.len() {
                    1 => "1 user".into(),
                    many => format!("{many} users"),
                };
                ui.label(text.cut_right(60.0), &used, Face::Plain, t::SMALL, t::TEXT_FAINT);
                let (color, size) = match one.size {
                    Some(size) => (t::TEXT, bytes(size)),
                    None if one.is_missing() => (t::ERROR, "missing".into()),
                    None => (t::WARNING, "not looked at".into()),
                };
                ui.label(
                    text.cut_right(90.0),
                    &size,
                    Face::Plain,
                    t::SMALL,
                    if one.size.is_some() { t::TEXT_FAINT } else { color },
                );
                let name = outside::file_name(&one.path).to_owned();
                ui.label(
                    text.left((text.w * 0.45).min(340.0)),
                    &name,
                    Face::Plain,
                    t::BODY,
                    color,
                );
                text.left(10.0);
                ui.label(text, &folder_text(&one.path), Face::Plain, t::SMALL, t::TEXT_OFF);
                ui.tip(me, r, touch.hover, &format!("{}\nClick to pick what uses it", one.path));
                let state = match one.size {
                    Some(_) => "",
                    None if one.is_missing() => ", missing",
                    None => ", not looked at",
                };
                ui.say(me, Role::MenuItem, &format!("{name}{state}"), r, |_| {});
                if touch.clicked {
                    did = Some(Row::Users(i));
                }
            });
        });
        if let Some(Row::Users(i)) = did {
            let one = &listed.outside[i];
            self.files.chosen = [one.path.clone()].into();
            let (objects, nodes) = users(&self.now.scene, &one.users);
            self.select(&objects, "new");
            self.select_nodes(&nodes, "new");
            return;
        }
        self.did(ui, did);
    }

    /// Someone else may have made the scene, and it can name any file of this computer. So the person sees what would come along.
    fn along_box(&mut self, ui: &mut Ui, whole: Rect, id: Id, go: &'static str) {
        let listed = self.files.listed.get();
        let done = self.files.listed.is_done((self.files.times, 0, 0));
        if done && !self.files.began {
            self.files.began = true;
            let likely = listed.along.iter().filter(|a| a.read);
            self.files.chosen = likely.map(|a| a.path.clone()).collect();
        }
        let packs = go == "pack_scene";
        let mut goes = (done && listed.along.is_empty()).then(Vec::new);
        let mut away = false;
        let text = if packs {
            "Whoever gets the packed file gets what is ticked here. "
        } else {
            "What is ticked is copied into the scene's folder, and goes where that goes. "
        };
        let more =
            "What is not ticked is only named somewhere in the scene: no picture, shape or sound is read from it.";
        let text = wrapped(ui, &format!("{text}{more}"), WIDE - 28.0);
        let many = listed.along.len();
        let area = middle(whole, WIDE, 100.0 + text.len() as f32 * 20.0 + lines(many) * LINE);
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Which files may come along?");
            for line in &text {
                ui.label(inner.top(20.0), line, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            let mut foot = inner.cut_bottom(40.0).cut_bottom(30.0);
            if !done {
                ui.label(inner.top(LINE), "Looking...", Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            let ticked = self.files.chosen.len();
            let label = if packs {
                "Pack...".into()
            } else {
                format!("Collect {ticked}")
            };
            // nothing to collect is nothing to do; packed without them the scene is still a scene
            if done
                && (packs || ticked > 0)
                && (ui.button(id.and("goes"), foot.cut_right(120.0), &label, true) || ui.key("Return"))
            {
                goes = Some(self.files.chosen.iter().cloned().collect());
            }
            foot.cut_right(8.0);
            away = ui.button(id.and("cancel"), foot.cut_right(90.0), "Cancel", false);
            let every = ticked == many;
            let label = if every { "Tick None" } else { "Tick All" };
            if many > 0 && ui.button(id.and("every"), foot.left(100.0), label, false) {
                let all = listed.along.iter().filter(|_| !every).map(|a| a.path.clone());
                self.files.chosen = all.collect();
                ui.again(0.0);
            }
            rows(ui, id, inner, many, |ui, i, r| {
                let one = &listed.along[i];
                let name = outside::file_name(&one.path);
                let me = id.and(&*one.path);
                if ui.over(r) {
                    ui.fill(r, t::ROW_HOVER, t::RADIUS);
                }
                if ui.check(me, r.shrink(8.0, 0.0), name, self.files.chosen.contains(&one.path)) {
                    if !self.files.chosen.remove(&one.path) {
                        self.files.chosen.insert(one.path.clone());
                    }
                    ui.again(0.0);
                }
                let mut text = r.shrink(8.0, 0.0);
                text.left(28.0);
                ui.label(
                    text.cut_right(80.0),
                    &bytes(one.size),
                    Face::Plain,
                    t::SMALL,
                    t::TEXT_FAINT,
                );
                ui.label(
                    text.left((text.w * 0.45).min(320.0)),
                    name,
                    Face::Plain,
                    t::BODY,
                    t::TEXT,
                );
                text.left(10.0);
                ui.label(text, &folder_text(&one.path), Face::Plain, t::SMALL, t::TEXT_FAINT);
                ui.tip(me, r, ui.over(r), &one.path);
            });
        });
        if goes.is_some() || away {
            self.shut_files(ui);
        }
        let Some(goes) = goes else { return };
        if packs {
            self.files.may = goes;
            self.file = Some(File::Pack);
        } else {
            self.desk.run("collect_files", [("files", names(&goes))]);
        }
    }

    /// Where the packed file goes is known too.
    pub fn pack_into(&mut self, path: &Path) {
        let may = std::mem::take(&mut self.files.may);
        let path = path.to_string_lossy().as_ref().into();
        self.desk.run("pack_scene", [("path", path), ("files", names(&may))]);
    }

    fn unused_box(&mut self, ui: &mut Ui, whole: Rect, id: Id) {
        let listed = self.files.listed.get();
        let many = listed.unused.len();
        let area = middle(whole, 560.0, 134.0 + lines(many) * LINE);
        let mut did = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Clean Up");
            let done = self.files.listed.is_done((self.files.times, self.now.version, 0));
            let text = match many {
                0 if !done => "Looking...",
                0 => "Everything in this scene is used",
                _ => "Nothing uses these. What you mark to keep stays.",
            };
            ui.label(inner.top(26.0), text, Face::Plain, t::BODY, t::TEXT_FAINT);
            let mut disk = inner.cut_bottom(66.0);
            let mut foot = disk.cut_bottom(30.0);
            let label = if many == 1 {
                "Remove 1".into()
            } else {
                format!("Remove {many}")
            };
            if many > 0 && ui.button(id.and("remove"), foot.cut_right(120.0), &label, true) {
                did = Some(Row::Go("remove_unused"));
            }
            if listed.disk > 0 {
                let text = format!(
                    "{} on the disk are used neither by it nor by its older versions",
                    bytes(listed.disk)
                );
                let button = disk.cut_right(80.0).center(80.0, 28.0);
                ui.label(disk, &text, Face::Plain, t::SMALL, t::TEXT_FAINT);
                if ui.button(id.and("disk"), button, "Free", false) {
                    did = Some(Row::Go("clean_up_data"));
                }
            }
            rows(ui, id, inner, many, |ui, i, mut r| {
                let (node, name) = &listed.unused[i];
                let me = id.and(&**node);
                let keep = r.cut_right(70.0);
                line(ui, me, r, false);
                ui.label(r.shrink(8.0, 0.0), name, Face::Plain, t::BODY, t::TEXT);
                ui.say(me, Role::ListItem, name, r, |_| {});
                let scene = &self.now.scene;
                if (scene.nodes().get(node).is_some() || scene.materials().get(node).is_some())
                    && ui.button(me.and("keep"), keep.center(62.0, 22.0), "Keep", false)
                {
                    did = Some(Row::Keep(node.clone()));
                }
            });
        });
        match did {
            // both show here what they did
            Some(Row::Go(go)) => {
                self.desk.run(go, []);
                self.files.times += u64::from(go == "clean_up_data");
            }
            Some(Row::Keep(id)) if self.now.scene.materials().get(&id).is_some() => {
                let args = [
                    ("material", Value::Text(id)),
                    ("param", "keep".into()),
                    ("value", true.into()),
                ];
                self.desk.run("set_material_param", args);
            }
            Some(Row::Keep(node)) => self
                .desk
                .run("keep_nodes", [("nodes", names(&[node])), ("keep", true.into())]),
            _ => {}
        }
    }

    /// The box to write a note about an object or a collection.
    pub fn write_note(&mut self, ui: &mut Ui, kind: RowKind, id: &Name) {
        let scene = &self.now.scene;
        let all = match kind {
            RowKind::Collection => scene.collections().get(id).map(|c| c.all()),
            _ => scene.objects().get(id).map(|o| o.all()),
        };
        let note = all.and_then(|all| all.get("note")).and_then(Value::text);
        self.files.note = note.unwrap_or_default().to_owned();
        self.files.note_of = Some((kind, id.clone()));
        self.open_box(ui, Boxed::Note);
    }

    fn note_box(&mut self, ui: &mut Ui, whole: Rect, id: Id) {
        let of = self.files.note_of.clone();
        let title = match &of {
            None => "Scene Note".to_owned(),
            Some((RowKind::Collection, id)) => {
                let one = self.now.scene.collections().get(id);
                format!("Note for {}", one.and_then(|c| c.label()).map_or(&**id, |l| &**l))
            }
            Some((_, id)) => format!("Note for {}", self.now.scene.label(id)),
        };
        let area = middle(whole, 560.0, 300.0);
        let mut over = false;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &title);
            let mut foot = inner.cut_bottom(38.0).cut_bottom(30.0);
            let how = TextField {
                label: "For whoever opens the scene",
                face: Face::Plain,
                lines: true,
                framed: true,
            };
            match ui.text_field(id.and("note"), inner, &self.files.note, how) {
                Some(Typed::Now(text) | Typed::Done(text) | Typed::Enter(text)) => self.files.note = text,
                Some(Typed::Back(_)) => over = true,
                None => {}
            }
            if ui.button(id.and("done"), foot.cut_right(100.0), "Done", true) {
                let note: Value = self.files.note.trim().into();
                match of {
                    None => self.desk.run("set_note", [("note", note)]),
                    Some((RowKind::Collection, id)) => self
                        .desk
                        .run("set_note", [("note", note), ("collections", Value::Text(id))]),
                    Some((_, id)) => {
                        let args = [("object", Value::Text(id)), ("param", "note".into()), ("value", note)];
                        self.desk.run("set_object_param", args);
                    }
                }
                over = true;
            }
            foot.cut_right(8.0);
            over |= ui.button(id.and("cancel"), foot.cut_right(90.0), "Cancel", false);
        });
        if over {
            self.shut_files(ui);
        }
    }

    fn bring_box(&mut self, ui: &mut Ui, whole: Rect, id: Id, from: &Path) {
        let listed = self.files.listed.get();
        let like = self.files.search.to_lowercase();
        let found: Vec<&Thing> = listed
            .things
            .iter()
            .filter(|t| t.label.to_lowercase().contains(&like))
            .collect();
        let area = middle(whole, 560.0, 146.0 + lines(listed.things.len()) * LINE);
        let mut brings = None;
        ui.above(area, |ui| {
            let name = outside::file_name(&from.to_string_lossy()).to_owned();
            let mut inner = head(ui, area, &format!("Bring In from {name}"));
            let mut foot = inner.cut_bottom(38.0).cut_bottom(30.0);
            let how = TextField {
                label: "Search",
                face: Face::Plain,
                lines: false,
                framed: true,
            };
            match ui.text_field(id.and("search"), inner.top(32.0), &self.files.search, how) {
                Some(Typed::Now(text)) => {
                    self.files.search = text;
                    ui.scroll_to(id, inner, 0.0, 0.0);
                    ui.again(0.0);
                }
                // one that is found, or all that is chosen
                Some(Typed::Enter(_)) if !self.files.chosen.is_empty() => brings = Some(self.files.chosen.clone()),
                Some(Typed::Enter(_)) if found.len() == 1 => brings = Some([found[0].key()].into()),
                Some(Typed::Back(_)) => brings = Some(BTreeSet::new()),
                _ => {}
            }
            inner.top(6.0);
            let chosen = self.files.chosen.len();
            if !listed.things.is_empty() {
                let label = if chosen == 0 {
                    "Bring In All".into()
                } else {
                    format!("Bring In {chosen}")
                };
                if ui.button(id.and("bring"), foot.cut_right(130.0), &label, true) {
                    brings = Some(match chosen {
                        0 => listed.things.iter().map(Thing::key).collect(),
                        _ => self.files.chosen.clone(),
                    });
                }
            } else {
                let done = self.files.listed.is_done((self.files.times, 0, 0));
                let text = match &listed.why {
                    Some(why) => why.as_str(),
                    None if done => "That scene is empty",
                    None => "Looking...",
                };
                ui.label(inner.top(LINE), text, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            rows(ui, id, inner, found.len(), |ui, i, r| {
                let one = found[i];
                let key = one.key();
                let me = id.and(&*key);
                let on = self.files.chosen.contains(&key);
                let touch = line(ui, me, r, on);
                let mut text = r.shrink(8.0, 0.0);
                let icon = if one.collection {
                    "outliner_collection"
                } else {
                    "outliner_ob_mesh"
                };
                ui.icon(text.left(22.0), icon, 16.0, t::TEXT_SOFT);
                ui.label(text, &one.label, Face::Plain, t::BODY, t::TEXT);
                ui.say(me, Role::ListItem, &one.label, r, |n| n.set_selected(on));
                if touch.clicked {
                    if on {
                        self.files.chosen.remove(&key);
                    } else {
                        self.files.chosen.insert(key);
                    }
                    ui.again(0.0);
                }
            });
        });
        let Some(all) = brings else { return };
        if !all.is_empty() {
            let of = |collection| {
                let these = listed.things.iter();
                let these = these.filter(|t| t.collection == collection && all.contains(&t.key()));
                these.map(|t| t.id.clone()).collect::<Vec<Name>>()
            };
            let path = listed.from.as_deref().unwrap_or(from).to_string_lossy();
            let args = [
                ("path", path.as_ref().into()),
                ("things", names(&of(false))),
                ("groups", names(&of(true))),
            ];
            self.desk.run("bring_in", args);
        }
        self.shut_files(ui);
    }

    fn dropped_box(&mut self, ui: &mut Ui, whole: Rect, id: Id, path: &Path) {
        let area = middle(whole, 460.0, 116.0);
        let mut did = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, outside::file_name(&path.to_string_lossy()));
            let text = "Open it in place of this scene, copy something of it, or show it here?";
            ui.label(inner.top(24.0), text, Face::Plain, t::BODY, t::TEXT_FAINT);
            let mut foot = inner.cut_bottom(30.0);
            if ui.button(id.and("open"), foot.cut_right(100.0), "Open", true) || ui.key("Return") {
                did = Some(Row::Open(path.into()));
            }
            foot.cut_right(8.0);
            if ui.button(id.and("bring"), foot.cut_right(110.0), "Bring In...", false) {
                did = Some(Row::Bring(path.into()));
            }
            foot.cut_right(8.0);
            if ui.button(id.and("link"), foot.cut_right(70.0), "Link", false) {
                did = Some(Row::Link(path.into()));
            }
            foot.cut_right(8.0);
            if ui.button(id.and("cancel"), foot.cut_right(90.0), "Cancel", false) {
                did = Some(Row::Nothing);
            }
        });
        self.did(ui, did);
    }

    fn question_box(&mut self, ui: &mut Ui, whole: Rect, id: Id, question: &Question) {
        let area = middle(whole, 460.0, 116.0);
        let mut answer = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &question.text);
            ui.label(inner.top(24.0), &question.more, Face::Plain, t::BODY, t::TEXT_FAINT);
            let mut foot = inner.cut_bottom(30.0);
            let (yes, does) = &question.yes;
            if ui.button(id.and("yes"), foot.cut_right(110.0), yes, true) || ui.key("Return") {
                answer = Some(Some(does.clone()));
            }
            foot.cut_right(8.0);
            if let Some((other, does)) = &question.other {
                if ui.button(id.and("other"), foot.cut_right(120.0), other, false) {
                    answer = Some(Some(does.clone()));
                }
                foot.cut_right(8.0);
            }
            if ui.button(id.and("cancel"), foot.cut_right(90.0), "Cancel", false) {
                answer = Some(None);
            }
        });
        let Some(answer) = answer else { return };
        self.shut_files(ui);
        match answer {
            Some(Does::Run(id)) => self.desk.run(id, []),
            Some(Does::Paths(all)) => change_paths(&self.desk, all),
            None => {}
        }
    }

    /// Does what a click on a line, or on a button beside it, asks for.
    fn did(&mut self, ui: &mut Ui, did: Option<Row>) {
        let Some(did) = did else { return };
        // these leave the box open, to go on in it
        match &did {
            Row::Forget(path) => {
                self.with_file("forget_recent", path);
                self.files.gone.insert(path.clone());
                return ui.again(0.0);
            }
            Row::Show(path) => return self.with_file("show_in_folder", path),
            Row::Change(path) => {
                self.files.relink = Some(path.clone());
                self.file = Some(File::Other);
                return ui.again(0.0);
            }
            Row::Use(old, new) => return change_paths(&self.desk, [(old.clone(), new.clone())].into()),
            Row::Trust(server) => {
                self.desk.trust(server);
                self.files.times += 1;
                self.files.looked += 1;
                return ui.again(0.0);
            }
            Row::Go(go @ "collect_files") if self.now.file.is_none() => {
                if let Some(why) = orrastra_core::command(go).and_then(|c| (c.refuses)(&self.now)) {
                    self.desk.tell(why, true);
                }
                return;
            }
            _ => {}
        }
        self.shut_files(ui);
        match did {
            Row::Open(path) => self.leave_for(ui, Then::Open(path)),
            Row::Older(path) => self.leave_for(ui, Then::Older(path)),
            Row::Bring(path) => self.bring_from(ui, &path),
            Row::Link(path) => self.with_file("link_scene", &path),
            Row::Other => self.leave_for(ui, Then::Do("load_scene")),
            Row::Clear => drop(self.files_do(ui, "forget_recent")),
            Row::Go(id) => drop(self.files_do(ui, id)),
            _ => {}
        }
    }

    /// Bars above everything about the scene that is open: missing files, and a file of a newer Orrastra.
    pub fn file_bars(&mut self, ui: &mut Ui, at: &mut Rect) {
        // looked at when a scene is opened, when a box about files is closed, and while some are missing after each change
        let again = match self.files.lacks {
            [0, 0, 0] => 0,
            _ => self.now.version,
        };
        let of = (self.now.opened, self.files.looked, again);
        if self.now.opened > 0 {
            let scene = self.now.scene.clone();
            self.files
                .missing
                .keep_up(&self.desk, "Missing files", of, move |_, _| {
                    let outside = outside_of(&scene);
                    let many = |is: fn(&Outside) -> bool| outside.iter().filter(|o| is(o)).count();
                    let waits = many(|o| o.server.is_some());
                    Ok([many(Outside::is_missing), scene.unfilled(), waits])
                });
        }
        if self.now.scene.newer().is_some() {
            let text = "Saved by a newer Orrastra: some things are kept but not shown";
            if bar(ui, Id::of("newer"), at, text, "Save As...", false) == Some(true) {
                self.file = Some(File::Save);
            }
        }
        if self.files.missing.is_done(of) {
            self.files.lacks = *self.files.missing.get();
        } else if self.files.missing.version.0 != self.now.opened {
            self.files.lacks = [0; 3];
        }
        let [files, data, waits] = self.files.lacks;
        if files + data + waits == 0 || self.files.quiet == Some(self.now.opened) {
            return;
        }
        let text = match files {
            0 if data == 0 && waits == 1 => "1 file is on a server that is not looked at yet".into(),
            0 if data == 0 => format!("{waits} files are on a server that is not looked at yet"),
            0 => "Data of this scene is missing".into(),
            1 => "1 file is missing".into(),
            many => format!("{many} files are missing"),
        };
        match bar(ui, Id::of("missing"), at, &text, "Show", true) {
            Some(true) => self.open_box(ui, Boxed::Files),
            Some(false) => self.files.quiet = Some(self.now.opened),
            None => {}
        }
    }

    /// Another scene was opened, and its file doesn't say from where to look at it.
    pub fn frame_opened(&mut self, frames: bool) {
        self.files.frames = frames.then(|| self.look.view().camera);
    }

    /// Whether the scene that was opened is to be shown now, all of it.
    pub fn frames_opened(&mut self) -> bool {
        let Some(from) = self.files.frames else { return false };
        if self.look.view().camera != from {
            self.files.frames = None;
            return false;
        }
        let engine = self.desk.engine();
        let made = engine.results("view");
        let there = made.done && made.version == self.now.version;
        let surfaces = self.surfaces.get();
        let shown = [false, true].map(|held| self.parts_version(self.results_number(), surfaces.number, held));
        let shown = shown.iter().any(|of| self.parts.is_done(*of)) && !surfaces.lack(&self.parts.get(), false);
        let now = there && shown;
        if now {
            self.files.frames = None;
        }
        now
    }
}

/// What a click in a box asks for.
enum Row {
    Open(PathBuf),
    Older(PathBuf),
    Bring(PathBuf),
    Link(PathBuf),
    Show(PathBuf),
    Forget(PathBuf),
    /// Another file in place of this one, to be chosen.
    Change(Name),
    Use(Name, Name),
    Users(usize),
    Keep(Name),
    Go(&'static str),
    Trust(String),
    Other,
    Clear,
    Nothing,
}

const LINE: f32 = t::ROW + 2.0;

/// How many lines a box makes room for.
fn lines(many: usize) -> f32 {
    many.clamp(1, MOST) as f32
}

pub(crate) fn head(ui: &mut Ui, area: Rect, title: &str) -> Rect {
    ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
    let mut inner = area.inside(14.0);
    ui.label(inner.top(28.0), title, Face::Strong, t::TITLE, t::TEXT);
    inner
}

/// Draws those lines that are on screen.
fn rows(ui: &mut Ui, id: Id, area: Rect, many: usize, mut one: impl FnMut(&mut Ui, usize, Rect)) {
    ui.scroll(id, area, many as f32 * LINE, |ui, top| {
        let seen = ui.clipped();
        let from = ((seen.y - top) / LINE).max(0.0) as usize;
        let to = (((seen.bottom() - top) / LINE).ceil().max(0.0) as usize).min(many);
        for i in from..to {
            one(ui, i, rect(area.x, top + i as f32 * LINE, area.w - 12.0, LINE));
        }
    });
}

fn line(ui: &mut Ui, id: Id, r: Rect, on: bool) -> orrastra_ui::Touch {
    let touch = ui.press(id, r);
    if on || touch.hover {
        ui.fill(r, if on { t::ROW_PICKED } else { t::ROW_HOVER }, t::RADIUS);
    }
    touch
}

/// A small button at the end of a line.
fn small(ui: &mut Ui, id: Id, tools: Rect, place: usize, icon: &str, help: &str) -> bool {
    let r = rect(tools.x + 4.0 + place as f32 * 30.0, tools.y, 28.0, tools.h);
    ui.tool(id, r.center(26.0, 26.0), icon, help, false, None)
}

fn older_rows(ui: &mut Ui, id: Id, area: Rect, all: &[(PathBuf, i64, u64)]) -> Option<Row> {
    let mut did = None;
    rows(ui, id, area, all.len(), |ui, i, mut r| {
        let (path, when, size) = &all[i];
        let shown = path.to_string_lossy();
        let name = outside::file_name(&shown).to_owned();
        let me = id.and(&*shown);
        let tools = r.cut_right(34.0);
        let touch = line(ui, me, r, false);
        if small(ui, me.and("show"), tools, 0, "file_folder", "Show in Folder") {
            did = Some(Row::Show(path.clone()));
        }
        let mut text = r.shrink(8.0, 0.0);
        ui.label(
            text.cut_right(80.0),
            &bytes(*size),
            Face::Plain,
            t::SMALL,
            t::TEXT_FAINT,
        );
        ui.label(text.cut_right(120.0), &ago(*when), Face::Plain, t::SMALL, t::TEXT_FAINT);
        ui.label(text, &name, Face::Plain, t::BODY, t::TEXT);
        ui.say(me, Role::MenuItem, &name, r, |_| {});
        if touch.clicked {
            did = Some(Row::Older(path.clone()));
        }
    });
    did
}

/// A line with a button. True when that is clicked, false when it is sent away.
fn bar(ui: &mut Ui, id: Id, at: &mut Rect, text: &str, does: &str, goes: bool) -> Option<bool> {
    let r = at.top(36.0);
    at.top(3.0);
    ui.fill(r, t::HEADER, t::PANEL_RADIUS);
    let mut inner = r.shrink(10.0, 0.0);
    let mut did = None;
    if goes
        && ui.tool(
            id.and("away"),
            inner.cut_right(28.0).center(26.0, 26.0),
            "cancel",
            "Hide this",
            false,
            None,
        )
    {
        did = Some(false);
    }
    ui.icon(inner.left(24.0), "error", 16.0, t::WARNING);
    let w = ui.label(inner, text, Face::Plain, t::BODY, t::TEXT);
    inner.left(w + 14.0);
    let button = ui.width(does, Face::Plain, t::BODY) + 24.0;
    if ui.button(id.and("does"), inner.left(button).center(button, 26.0), does, true) {
        did = Some(true);
    }
    ui.say(id, Role::Status, text, r, |_| {});
    did
}

fn change_paths(desk: &Desk, all: HashMap<Name, Name>) {
    let all = all.into_iter().map(|(old, new)| (old, Value::Text(new)));
    desk.run("change_paths", [("paths", Value::Map(all.collect()))]);
}

fn outside_of(scene: &Scene) -> Vec<Outside> {
    let mut looker = outside::Looker::default();
    let mut all: Vec<Outside> = scene
        .outside()
        .into_iter()
        .map(|(path, users)| Outside {
            size: looker.find(&path).map(|p| p.metadata().map_or(0, |m| m.len())),
            server: outside::waits(&path),
            path,
            users,
        })
        .collect();
    all.sort_by_key(|o| o.size.is_some()); // the missing ones first
    all
}

/// The objects and nodes to pick for the users of a file.
fn users(scene: &Scene, all: &[User]) -> (Vec<Name>, Vec<Name>) {
    let (mut objects, mut nodes) = (vec![], vec![]);
    for user in all {
        match user {
            User::Object(id) => objects.push(id.clone()),
            User::Node(id) => nodes.push(id.clone()),
            User::Part(_) => {}
        }
    }
    let made: HashSet<&Name> = nodes.iter().collect();
    let of = scene
        .objects()
        .iter()
        .filter(|(_, o)| o.node().is_some_and(|n| made.contains(n)));
    objects.extend(of.map(|(id, _)| id.clone()));
    (objects, nodes)
}

fn with_dates(files: &[PathBuf]) -> Vec<(PathBuf, i64, u64)> {
    let about = |path: &PathBuf| {
        let about = path.metadata().ok()?;
        let when = about.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        Some((path.clone(), when.as_secs() as i64, about.len()))
    };
    files.iter().filter_map(about).collect()
}

/// The collections, then the objects, by name.
fn things(scene: &Scene) -> Vec<Thing> {
    let collections = scene.collections().iter().map(|(id, c)| Thing {
        id: id.clone(),
        label: c.label().unwrap_or(id).to_string(),
        collection: true,
    });
    let objects = scene.objects().iter().map(|(id, _)| Thing {
        id: id.clone(),
        label: scene.label(id).to_string(),
        collection: false,
    });
    let mut all: Vec<Thing> = collections.chain(objects).collect();
    all.sort_by_cached_key(|t| (!t.collection, t.label.to_lowercase()));
    all
}

/// What to do when the scene's own data is not beside it.
fn data_words(missing: usize, now: &State) -> Option<String> {
    let file = now.source().filter(|_| missing > 0)?;
    let folder = data::folder(file);
    let folder = folder.file_name()?.to_string_lossy();
    Some(format!(
        "Data of this scene is missing: put the folder {folder} back beside the file, then use File, Revert"
    ))
}

fn folder_text(path: &str) -> String {
    let name = outside::file_name(path);
    path[..path.len() - name.len()].trim_end_matches(['/', '\\']).to_owned()
}

fn bytes(size: u64) -> String {
    match size {
        0..1_000 => format!("{size} bytes"),
        1_000..1_000_000 => format!("{:.0} KB", size as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", size as f64 / 1e6),
        _ => format!("{:.1} GB", size as f64 / 1e9),
    }
}

/// How long ago that was, from seconds since 1970.
fn ago(when: i64) -> String {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let since = now.map_or(0, |n| n.as_secs() as i64) - when;
    let (many, of) = match since {
        ..60 => return "just now".into(),
        60..3_600 => (since / 60, "minute"),
        3_600..86_400 => (since / 3_600, "hour"),
        86_400..2_592_000 => (since / 86_400, "day"),
        2_592_000..31_536_000 => (since / 2_592_000, "month"),
        _ => (since / 31_536_000, "year"),
    };
    format!("{many} {of}{} ago", if many == 1 { "" } else { "s" })
}

/// Text on as many lines as it takes.
fn wrapped(ui: &mut Ui, text: &str, wide: f32) -> Vec<String> {
    let mut all = vec![String::new()];
    for word in text.split_whitespace() {
        let last = all.last().cloned().unwrap_or_default();
        let longer = if last.is_empty() {
            word.to_owned()
        } else {
            format!("{last} {word}")
        };
        if last.is_empty() || ui.width(&longer, Face::Plain, t::BODY) <= wide {
            all.pop();
            all.push(longer);
        } else {
            all.push(word.to_owned());
        }
    }
    all
}

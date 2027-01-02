// SPDX-License-Identifier: GPL-3.0-or-later
//! The box that says what of a material goes into a file and what stays behind, before anything is written.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use orrastra_core::{Leaving, MaterialFile, PICTURE_SIZES, leaving, material_meant};
use orrastra_scene::{Name, Value, outside};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Item, Rect, Ui, theme as t};

use crate::form::middle;
use crate::{File, Inside};

const WIDE: f32 = 520.0;
const ROW: f32 = 30.0;
const TEXT: f32 = 20.0;
/// So many things that stay behind are named, and the others counted.
const NAMED: usize = 10;

type Asked = (Name, u64, MaterialFile);
type Found = Result<Arc<Leaving>, String>;

#[derive(Default)]
pub(crate) struct Sending {
    material: Option<Name>,
    file: MaterialFile,
    /// Which of [`PICTURE_SIZES`].
    size: usize,
    /// What was asked last: the material, in this version of the scene, for this kind of file.
    asked: Option<Asked>,
    found: Arc<Mutex<Option<(Asked, Found)>>>,
}

impl Inside {
    /// Begins with what is picked.
    pub(crate) fn begin_sending(&mut self) {
        let meant = material_meant(&self.now, "").ok();
        let first = || self.now.scene.materials().iter().next().map(|(id, _)| id.clone());
        self.sending = Sending {
            material: meant.or_else(first),
            ..Sending::default()
        };
    }

    /// True when it is done with.
    pub(crate) fn sending_box(&mut self, ui: &mut Ui, whole: Rect, id: Id) -> bool {
        let scene = &self.now.scene;
        let all: Vec<(Name, Name)> = (scene.materials().iter())
            .map(|(id, m)| (id.clone(), m.label().unwrap_or(id).clone()))
            .collect();
        let now = all
            .iter()
            .position(|(id, _)| Some(id) == self.sending.material.as_ref());
        let Some(now) = now else { return true };
        let this = (all[now].0.clone(), self.now.version, self.sending.file);
        if self.sending.asked.as_ref() != Some(&this) {
            self.sending.asked = Some(this.clone());
            let (to, asked) = (self.sending.found.clone(), this.clone());
            leaving(&self.desk, &self.now, &this.0, this.2, move |desk, found, _| {
                let found = found.map(Arc::new).map_err(|why| format!("{why:#}"));
                *to.lock().unwrap_or_else(PoisonError::into_inner) = Some((asked, found));
                desk.wake();
                Ok(())
            });
        }
        // what was found for the version before stays until there is news
        let found = self.sending.found.lock().unwrap_or_else(PoisonError::into_inner);
        let found = found
            .as_ref()
            .filter(|(of, _)| (&of.0, of.2) == (&this.0, this.2))
            .map(|f| f.1.clone());

        let mut lines: Vec<(String, bool)> = vec![];
        let mut say = |ui: &mut Ui, text: &str, strong: bool| {
            let wrapped = crate::side::fitted(ui, text, WIDE - 30.0);
            lines.extend(wrapped.into_iter().map(|line| (line, strong)));
        };
        let baked = matches!(&found, Some(Ok(leaving)) if !leaving.baked.is_empty());
        match &found {
            None => say(ui, "Looking...", false),
            Some(Err(why)) => say(ui, why, true),
            Some(Ok(leaving)) => {
                if baked {
                    let pictures = format!("Goes out as pictures: {}.", leaving.baked.join(", "));
                    say(ui, &pictures, false);
                    if leaving.by_place {
                        let more = "Its pattern goes by the place on the object and not by a UV map: the pictures show one flat square meter.";
                        say(ui, more, false);
                    }
                }
                if leaving.lost.is_empty() {
                    say(ui, "Nothing of it is lost.", false);
                } else {
                    say(
                        ui,
                        &format!("Stays behind, since {} can't say it:", this.2.named().0),
                        true,
                    );
                    for one in leaving.lost.iter().take(NAMED) {
                        say(ui, &format!("•  {one}"), true);
                    }
                    if leaving.lost.len() > NAMED {
                        say(ui, &format!("and {} more", leaving.lost.len() - NAMED), true);
                    }
                }
            }
        }

        let rows = if baked { 3.0 } else { 2.0 };
        let high = 28.0 + 28.0 + rows * ROW + 8.0 + lines.len() as f32 * TEXT + 44.0;
        let area = middle(whole, WIDE, high);
        let (mut goes, mut away) = (false, false);
        ui.above(area, |ui| {
            let mut inner = crate::files::head(ui, area, "Export Material");
            let mut foot = inner.cut_bottom(30.0);
            let mut row = |ui: &mut Ui, name: &str, items: &[Item], now: usize| {
                let mut r = inner.top(ROW).shrink(0.0, 2.0);
                ui.label(r.left(120.0), name, Face::Plain, t::BODY, t::TEXT);
                ui.choice(id.and(name), r, name, items, now)
            };
            let names: Vec<Item> = all.iter().map(|(_, label)| item(label)).collect();
            if let Some(i) = row(ui, "Material", &names, now) {
                self.sending.material = Some(all[i].0.clone());
                ui.again(0.0);
            }
            let kinds = MaterialFile::ALL.map(|file| match file {
                MaterialFile::Gltf => "glTF (.glb), all in one file",
                MaterialFile::MaterialX => "MaterialX (.mtlx), pictures in a folder beside it",
                MaterialFile::Usd => "USD (.usdz), all in one file",
            });
            let at = MaterialFile::ALL.iter().position(|f| *f == self.sending.file);
            if let Some(i) = row(ui, "File", &kinds.map(item), at.unwrap_or(0)) {
                self.sending.file = MaterialFile::ALL[i];
                ui.again(0.0);
            }
            if let Some(Ok(leaving)) = found.as_ref().filter(|_| baked) {
                let [wide, high] = leaving.size;
                let own = format!("As it needs ({wide} x {high})");
                let sizes: Vec<String> = PICTURE_SIZES.iter().map(|s| format!("{s} x {s}")).collect();
                let mut items: Vec<Item> = sizes.iter().map(|s| item(s)).collect();
                items[0] = item(&own);
                if let Some(i) = row(ui, "Picture Size", &items, self.sending.size) {
                    self.sending.size = i;
                    ui.again(0.0);
                }
            }
            inner.top(8.0);
            for (i, (line, strong)) in lines.iter().enumerate() {
                let color = if *strong { t::TEXT } else { t::TEXT_FAINT };
                let r = inner.top(TEXT);
                ui.label(r, line, Face::Plain, t::BODY, color);
                ui.say(id.and(("line", i)), Role::Label, line, r, |_| {});
            }
            if matches!(found, Some(Ok(_))) {
                goes = ui.button(id.and("goes"), foot.cut_right(110.0), "Export...", true) || ui.key("Return");
            }
            foot.cut_right(8.0);
            away = ui.button(id.and("cancel"), foot.cut_right(90.0), "Cancel", false);
        });
        if goes {
            self.file = Some(File::SendMaterial);
        }
        goes || away
    }

    /// What its file is called unless the person says otherwise.
    pub(crate) fn sent_name(&self) -> String {
        let of = self
            .sending
            .material
            .as_ref()
            .and_then(|id| self.now.scene.materials().get(id));
        let label = of.and_then(|m| m.label().cloned()).unwrap_or_else(|| "material".into());
        let fine = |c: char| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        };
        let label: String = label.chars().map(fine).collect();
        format!("{label}.{}", self.sending.file.named().1)
    }

    pub(crate) fn send_material(&mut self, path: &Path) {
        let Some(material) = self.sending.material.clone() else {
            return;
        };
        let mut path = path.to_owned();
        if path.extension().is_none() {
            path.set_extension(self.sending.file.named().1);
        }
        outside::trust(&path.to_string_lossy()); // the person chose it there
        let all = [
            ("path", path.to_string_lossy().as_ref().into()),
            ("material", Value::Text(material)),
            ("size", PICTURE_SIZES[self.sending.size].into()),
        ];
        self.desk.run("export_material", all);
    }
}

fn item(text: &str) -> Item<'_> {
    Item {
        text,
        ..Item::default()
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The slots of the render window: the pictures of the last renders, to look at again and to compare. They stay when Orrastra closes, and all
//! windows of a person share them. A render gets one as soon as it has a picture, whoever asked for it and whether or not a window is open.

use std::fs::{self, File};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::{Name, Value};

use super::kept::FRESH;
use super::record::{read, swap};
use super::{FinalNow, Finals, Stage};

/// As many as Blender has, with a key for each.
pub const SLOTS: usize = 8;
const FILE: &str = "slots.json";
/// Held while somebody changes them.
const TURN: &str = "slots-turn";
/// The folder of the pictures, each named after its final, and how their names end.
const PICTURES: &str = "pictures";
const ENDS: &str = "picture";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slot {
    /// Whose picture it has. None: it is empty.
    pub of: Option<Name>,
    /// What the person calls it.
    pub name: String,
    /// It is never given to another render.
    pub locked: bool,
    /// Another number each time the picture changed. 0: it is gone.
    pub stamp: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots {
    pub all: [Slot; SLOTS],
    /// Finals that lost their slot and whose pictures could not be deleted yet.
    left: Vec<Name>,
    /// The newest picture found all slots locked.
    pub full: bool,
}

/// What a person does with a slot.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SlotAct {
    Clear,
    Lock(bool),
    Name(String),
}

impl Slots {
    /// Where the next render goes: into the first that is empty, or in place of the oldest that may go.
    pub fn next(&self, at_work: &[Name]) -> Option<usize> {
        let empty = self.all.iter().position(|s| s.of.is_none() && !s.locked);
        empty.or_else(|| {
            let all = self.all.iter().enumerate().filter(|(_, s)| !s.locked);
            let all = all.filter_map(|(i, s)| Some((s.of.as_ref()?, i)));
            let old = all.filter(|(of, _)| !at_work.contains(of)).min(); // a name begins with the time
            old.map(|(_, i)| i)
        })
    }

    pub fn place_of(&self, id: &str) -> Option<usize> {
        self.all.iter().position(|s| s.of.as_deref() == Some(id))
    }

    /// The one with the newest render.
    pub fn newest(&self) -> Option<usize> {
        let all = self
            .all
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Some((s.of.as_ref()?, i)));
        all.max().map(|(_, i)| i)
    }
}

/// Those whose processes may still write their pictures.
pub(crate) fn at_work(all: &[FinalNow]) -> Vec<Name> {
    let goes = |f: &&FinalNow| !f.now.stage.is_over() && f.now.stage != Stage::Waits;
    all.iter().filter(goes).map(|f| f.of.id.clone()).collect()
}

impl Finals {
    /// Where the picture of a final is kept for the render window.
    pub fn picture_file(&self, id: &str) -> PathBuf {
        self.folder().join(PICTURES).join(format!("{id}.{ENDS}"))
    }

    fn stamp(&self, id: &str) -> u64 {
        let about = fs::metadata(self.picture_file(id));
        let since = about.and_then(|m| m.modified()).ok();
        let since = since.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        since.map_or(0, |t| (t.as_nanos() as u64).max(1))
    }

    pub(crate) fn slots(&self) -> Slots {
        let mut slots = Slots::default();
        let Some(all) = read(&self.folder().join(FILE)) else {
            return slots;
        };
        let said = all.get("slots").and_then(Value::list).unwrap_or_default();
        for (slot, said) in slots.all.iter_mut().zip(said) {
            let Some(said) = said.map() else { continue };
            slot.of = said.text("of").cloned();
            slot.name = said.text("name").map(|t| t.to_string()).unwrap_or_default();
            slot.locked = said.get("locked") == Some(&true.into());
            slot.stamp = slot.of.as_ref().map_or(0, |of| self.stamp(of));
        }
        let left = all.get("left").and_then(Value::list).unwrap_or_default();
        slots.left = left.iter().filter_map(|id| Some(id.text()?.into())).collect();
        slots
    }

    fn write_slots(&self, slots: &Slots) -> Result<()> {
        let one = |s: &Slot| {
            let all = [
                ("of", s.of.as_deref().map_or(Value::Null, Value::from)),
                ("name", s.name.as_str().into()),
                ("locked", s.locked.into()),
            ];
            Value::Map(all.into_iter().map(|(name, value)| (name.into(), value)).collect())
        };
        let all = vec![
            ("slots", Value::List(slots.all.iter().map(one).collect())),
            (
                "left",
                Value::List(slots.left.iter().map(|id| id.as_ref().into()).collect()),
            ),
        ];
        swap(&self.folder().join(FILE), all)
    }

    /// Changes them while no other window does.
    fn change_slots(&self, what: impl FnOnce(&mut Slots) -> Result<()>) -> Result<()> {
        let turn = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.folder().join(TURN))?;
        turn.lock().context("The slots can't be changed")?;
        let was = self.slots();
        let mut slots = was.clone();
        what(&mut slots)?;
        if slots != was {
            self.write_slots(&slots)?;
        }
        Ok(())
    }

    fn pictures(&self) -> Vec<Name> {
        let all = fs::read_dir(self.folder().join(PICTURES));
        let all = all.into_iter().flatten().flatten();
        let mut all: Vec<Name> = all
            .filter_map(|f| {
                let name = f.file_name().to_string_lossy().into_owned();
                Some(name.strip_suffix(&format!(".{ENDS}"))?.into())
            })
            .collect();
        all.sort();
        all
    }

    /// Gives every new picture a slot, and deletes those that have none any more. `all`: the finals there are.
    pub(crate) fn keep_slots(&self, all: &[FinalNow]) -> Slots {
        let (slots, there) = (self.slots(), self.pictures());
        let waits = |slots: &Slots, id: &Name| slots.place_of(id).is_none() && !slots.left.contains(id);
        let old = |slots: &Slots| slots.left.iter().any(|id| !there.contains(id));
        if !there.iter().any(|id| slots.place_of(id).is_none()) && !old(&slots) {
            return slots;
        }
        let at_work = at_work(all);
        let mut full = false;
        // on a drive without room they are as before, and the next look tries again
        let _ = self.change_slots(|slots| {
            let mut gone: Vec<Name> = there.iter().filter(|id| slots.left.contains(id)).cloned().collect();
            let new: Vec<&Name> = there.iter().filter(|id| waits(slots, id)).collect();
            for id in &new {
                let Some(at) = slots.next(&at_work) else {
                    full = true;
                    // it may still get one while it is the last
                    if new.last() != Some(id) && !at_work.contains(id) {
                        gone.push((*id).clone());
                    }
                    continue;
                };
                let was = std::mem::replace(
                    &mut slots.all[at],
                    Slot {
                        of: Some((*id).clone()),
                        ..Slot::default()
                    },
                );
                gone.extend(was.of);
            }
            gone.retain(|id| {
                let _ = fs::remove_file(self.picture_file(id).with_extension(FRESH)); // half of one, from a crash
                let _ = fs::remove_file(self.picture_file(id)); // on Windows somebody may be reading it
                self.picture_file(id).exists()
            });
            slots.left = gone;
            Ok(())
        });
        Slots { full, ..self.slots() }
    }

    pub(crate) fn do_with_slot(&self, at: usize, act: SlotAct, at_work: &[Name]) -> Result<()> {
        self.change_slots(|slots| {
            let slot = slots
                .all
                .get_mut(at)
                .with_context(|| format!("There are {SLOTS} slots"))?;
            match act {
                SlotAct::Clear => {
                    ensure!(!slot.locked, "Slot {} is locked. Unlock it first", at + 1);
                    let Some(of) = slot.of.take() else {
                        bail!("Slot {} is empty", at + 1)
                    };
                    ensure!(!at_work.contains(&of), "It is rendering. Stop it first");
                    *slot = Slot::default();
                    slots.left.push(of);
                }
                SlotAct::Lock(on) => slot.locked = on,
                SlotAct::Name(name) => slot.name = name.trim().into(),
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_render_takes_the_oldest_slot_that_is_not_locked() {
        let folder = tempfile::tempdir().unwrap();
        let finals = Finals::new(folder.path());
        let id = |i: usize| Name::from(format!("{i:03}-x").as_str());
        let comes = |i: usize| {
            let file = finals.picture_file(&id(i));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "x").unwrap();
            finals.keep_slots(&[])
        };
        for i in 0..SLOTS {
            assert_eq!(comes(i).place_of(&id(i)), Some(i));
        }
        finals.do_with_slot(0, SlotAct::Lock(true), &[]).unwrap();
        finals.do_with_slot(1, SlotAct::Name("before".into()), &[]).unwrap();
        let slots = comes(SLOTS);
        assert_eq!((slots.place_of(&id(SLOTS)), slots.newest()), (Some(1), Some(1)));
        assert_eq!(slots.all[1].name, ""); // that was the other picture's
        assert!(slots.all[0].locked && !finals.picture_file(&id(1)).exists());
        assert!(finals.do_with_slot(0, SlotAct::Clear, &[]).is_err());
        assert!(finals.do_with_slot(2, SlotAct::Clear, &[id(2)]).is_err());
        finals.do_with_slot(2, SlotAct::Clear, &[]).unwrap();
        // an empty one comes before the oldest, and what was cleared doesn't come back
        let slots = comes(SLOTS + 1);
        assert_eq!(
            (slots.place_of(&id(SLOTS + 1)), slots.place_of(&id(2))),
            (Some(2), None)
        );
        (0..SLOTS).for_each(|i| finals.do_with_slot(i, SlotAct::Lock(true), &[]).unwrap());
        assert!(comes(SLOTS + 2).full);
        // one that is unlocked takes it after all
        finals.do_with_slot(5, SlotAct::Lock(false), &[]).unwrap();
        assert_eq!(finals.keep_slots(&[]).place_of(&id(SLOTS + 2)), Some(5));
    }
}

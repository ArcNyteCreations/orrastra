// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window needs so that no work is lost: the sessions that can be opened again, and a file someone else changed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use orrastra_scene::Value;

use crate::desk::Message;
use crate::sessions::{self, Session};
use crate::{Camera, Desk, Urgency, lock};

/// Someone else wrote to the file since it was opened or saved here. Nothing was saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub file: PathBuf,
    /// Their file: its size, and when it was written, in milliseconds since 1970.
    pub bytes: u64,
    pub written: u64,
}

impl Desk {
    fn root(&self) -> Option<PathBuf> {
        Some(self.folders()?.local.join("sessions"))
    }

    /// Looks for sessions that can be opened again, the newest first, and hands them to `then`. Also deletes those that were
    /// closed long ago.
    pub fn sessions(&self, then: impl FnOnce(Vec<Session>) + Send + 'static) {
        let Some(root) = self.root() else { return };
        let work = move |_: &Arc<crate::Job>| {
            sessions::clean(&root);
            Ok(sessions::list(&root))
        };
        self.jobs().start(
            "sessions",
            "Looking for unsaved work",
            Urgency::Panel,
            work,
            move |all| {
                then(all.unwrap_or_default());
            },
        );
    }

    /// Opens a session where it ended, with its undo history. `over` is the version that was open when this was asked for.
    pub fn recover(&self, folder: &Path, over: u64) {
        let (desk, folder) = (self.clone(), folder.to_owned());
        self.jobs().start(
            "open",
            "Bringing back your work",
            Urgency::Hand,
            move |_| {
                let mut back = sessions::bring_back(&folder)?;
                let found = &mut back.found;
                let still = match (&found.file, &found.stamp) {
                    (Some(file), Some(stamp)) => stamp.still(file).unwrap_or(false),
                    _ => false,
                };
                if !still {
                    found.saved = 0; // what is on disk now is something else
                }
                Ok(back)
            },
            move |back| match back {
                Ok(back) => desk.tell_scene(Message::Back(Box::new(back), over)),
                Err(e) => desk.tell(&format!("It could not be brought back: {e:#}"), true),
            },
        );
    }

    /// Doesn't offer this session at the next start. It stays under File > Recover for some days.
    pub fn put_away(&self, folder: &Path, then: impl FnOnce() + Send + 'static) {
        self.with_session(folder, sessions::put_away, then);
    }

    /// Deletes a session for good.
    pub fn delete_session(&self, folder: &Path, then: impl FnOnce() + Send + 'static) {
        self.with_session(folder, sessions::delete, then);
    }

    fn with_session(&self, folder: &Path, what: fn(&Path) -> Result<()>, then: impl FnOnce() + Send + 'static) {
        let (desk, folder) = (self.clone(), folder.to_owned());
        self.jobs().start(
            "",
            "Unsaved work",
            Urgency::Panel,
            move |_| what(&folder),
            move |did| {
                if let Err(e) = did {
                    desk.tell(&format!("{e:#}"), true);
                }
                then();
            },
        );
    }

    /// Why a crash would cost work now, while the disk takes nothing.
    pub fn trouble(&self) -> Option<String> {
        self.journal()?.trouble()
    }

    /// The folder of the session that is open.
    pub fn session(&self) -> Option<PathBuf> {
        self.journal()?.folder()
    }

    /// Sees to it that everything done so far is on the disk itself. Waits, but not longer than this.
    pub fn flush(&self, longest: Duration) -> bool {
        self.journal().is_none_or(|j| j.flush(longest))
    }

    /// Ends without the person having asked for it: the next start offers them their work. Fails when it is not on disk.
    pub fn break_off(&self) -> Result<()> {
        self.finish(false);
        match (self.journal(), self.trouble()) {
            (Some(_), None) => Ok(()),
            (_, why) => Err(anyhow!(why.unwrap_or("there is no folder for it".into()))),
        }
    }

    /// Where the window looks, to look there again after a crash.
    pub fn looks_from(&self, camera: &Camera) {
        let [x, y, z] = camera.target;
        let flat = if camera.flat { 1.0 } else { 0.0 };
        *lock(&self.shared.looks) = [x, y, z, camera.distance, camera.turn, camera.tilt, flat].into();
        self.tell_view();
    }

    /// What windows show, and what they keep in the file outside undo.
    pub(crate) fn tell_view(&self) {
        let Some(journal) = self.journal() else { return };
        let (camera, kept) = (lock(&self.shared.looks).clone(), lock(&self.shared.kept).clone());
        let window = if kept.0 == self.now().opened {
            kept.1
        } else {
            Default::default()
        };
        let all = [("camera", camera), ("window", Value::Map(window))];
        journal.view(Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect()));
    }

    /// Where a scene that was just brought back was looked at from. Says it once.
    pub fn came_back(&self) -> Option<Camera> {
        let view = lock(&self.shared.came).take()?;
        let [x, y, z, distance, turn, tilt, flat] = Value::numbers(&view)?;
        Some(Camera {
            target: [x, y, z],
            distance,
            turn,
            tilt,
            flat: flat != 0.0,
        })
    }

    /// The file that Save found changed by someone else. The person decides.
    pub fn conflict(&self) -> Option<Conflict> {
        lock(&self.shared.conflict).clone()
    }

    pub fn forget_conflict(&self) {
        *lock(&self.shared.conflict) = None;
    }
}

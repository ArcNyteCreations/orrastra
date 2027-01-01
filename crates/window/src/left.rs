// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut by hand left of its object. When nothing is left, or it fell into more pieces, the person is told, a moment later:
//! from where they look it may not show.

use std::sync::Arc;

use orrastra_core::{Desk, Job, Urgency};
use orrastra_field::Shape;

use orrastra_geometry::Bench;
use orrastra_nodes::{Data, Results, Want, how_many_pieces};
use orrastra_scene::{Name, Scene};

use crate::Inside;

/// Who wants the shapes before and after, and the job that looks at them.
const WHO: &str = "what is left";

#[derive(Default)]
pub(crate) enum Left {
    #[default]
    Known,
    /// A cut was kept, and the scene may not have it yet.
    Asked,
    /// Its shapes in this version of the scene are being worked out.
    Waits(u64, Arc<[Cut]>),
}

/// An object with its last step, and the one before.
pub(crate) struct Cut {
    label: Name,
    after: Name,
    before: Name,
}

impl Inside {
    pub(crate) fn tells_what_is_left(&mut self) {
        let engine = self.desk.engine().clone();
        match &self.left {
            Left::Known => {}
            Left::Asked if self.desk.behind() || self.desk.now().version != self.now.version => {}
            Left::Asked => {
                let cuts: Arc<[Cut]> = self.now.nodes.iter().filter_map(|n| cut(&self.now.scene, n)).collect();
                if cuts.is_empty() {
                    self.left = Left::Known;
                    return;
                }
                let both = cuts.iter().flat_map(|c| [&c.before, &c.after]);
                let wants: Vec<Want> = both.map(want).collect();
                let (version, time) = (self.now.version, self.time());
                engine.want(WHO, version, &self.now.scene, time, Urgency::Ahead, |_| wants);
                self.left = Left::Waits(version, cuts);
            }
            Left::Waits(version, cuts) => {
                let results = engine.results(WHO);
                // what the person did since is theirs to look at
                if self.now.version == *version && !(results.version == *version && results.done) {
                    return;
                }
                engine.want(
                    WHO,
                    self.now.version,
                    &self.now.scene,
                    self.time(),
                    Urgency::Ahead,
                    |_| vec![],
                );
                if self.now.version == *version {
                    looks(&self.desk, cuts.clone(), results);
                }
                self.left = Left::Known;
            }
        }
    }
}

fn want(node: &Name) -> Want {
    Want {
        node: node.clone(),
        facts: false,
    }
}

fn cut(scene: &Scene, node: &Name) -> Option<Cut> {
    let before = scene.wires_in(node).find(|w| *w.into == *"field")?.from.clone();
    let object = scene.objects_of(node).next()?;
    Some(Cut {
        label: scene.label(object).clone(),
        after: node.clone(),
        before,
    })
}

fn looks(desk: &Desk, cuts: Arc<[Cut]>, results: Arc<Results>) {
    let engine = desk.engine().clone();
    let (to, version) = (desk.clone(), results.version);
    let work = move |job: &Arc<Job>| {
        let bench = engine.bench(job);
        let shape = |node: &Name| match results.all.get(&want(node))?.data.as_ref()?.first()? {
            Data::Field(shape) => Some(shape.clone()),
            _ => None,
        };
        let mut all = vec![];
        for cut in cuts.iter() {
            if let (Some(before), Some(after)) = (shape(&cut.before), shape(&cut.after)) {
                all.extend(said(&cut.label, &before, &after, &bench)?);
            }
        }
        Ok(all)
    };
    let after = move |said: anyhow::Result<Vec<String>>| {
        // what can't be told is no fault of the cut
        for said in said.into_iter().flatten().filter(|_| to.now().version == version) {
            to.note(&said);
        }
    };
    desk.jobs()
        .start(WHO, "Looking at what a cut left", Urgency::Ahead, work, after);
}

fn said(label: &str, before: &Arc<Shape>, after: &Arc<Shape>, bench: &Bench) -> anyhow::Result<Option<String>> {
    Ok(match how_many_pieces(after, bench)? {
        0 => Some(format!("Next to nothing is left of {label}. Undo brings it back")),
        1 => None,
        // it may have been in pieces already
        now if now <= how_many_pieces(before, bench)? => None,
        now => Some(format!(
            "{label} is in {now} pieces now. Separate Loose Pieces in the Object menu makes each an object"
        )),
    })
}

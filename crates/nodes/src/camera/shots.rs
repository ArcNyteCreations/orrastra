// SPDX-License-Identifier: GPL-3.0-or-later
//! Ready shots: each is a short chain of ordinary camera nodes placed round something, to use as it is or to pull apart. Distances go by
//! the size of what is filmed, so a shot fits a cup or a tower.

use orrastra_geometry::vector::{Vector, less, plus};
use orrastra_scene::{Map, Value};

use super::optics::Lens;

/// A shot of one thing, by the names of what it does.
pub struct ReadyShot {
    pub id: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    /// Degrees round the subject from its front, which looks along -Y.
    round: f64,
    /// Degrees above it.
    up: f64,
    /// How much larger than the subject the picture is.
    room: f64,
    focal: f64,
    /// What of the subject it looks at: 0 is its foot, 1 its top.
    aim: f64,
    /// The picture's own size, when it has one.
    size: Option<[u32; 2]>,
    /// More settings of the body.
    body: &'static str,
    /// The nodes behind the body and the lens, each with its settings. In them "$subject", "$size", "$away" and "$eyes" stand for
    /// what they are about, `*` for so many times as much.
    nodes: &'static [(&'static str, &'static str)],
}

const SUBJECT: (&str, &str) = (
    "camera_focus",
    r#"{"on":"object","object":"$subject","fstop":2.8,"blades":9,"blade_curvature":0.4}"#,
);
const HELD: (&str, &str) = ("camera_operator", r#"{"follow":"$subject"}"#);
const GLIDES: (&str, &str) = ("camera_rig", r#"{"rig":"steadicam","follow":"$subject"}"#);

const PLAIN: ReadyShot = ReadyShot {
    id: "plain",
    name: "Default Camera",
    help: "A 35 mm camera that holds the subject, everything sharp",
    round: 30.0,
    up: 8.0,
    room: 1.35,
    focal: 35.0,
    aim: 0.5,
    size: None,
    body: "{}",
    nodes: &[],
};

pub const READY_SHOTS: &[ReadyShot] = &[
    PLAIN,
    ReadyShot {
        id: "portrait",
        name: "Portrait",
        help: "85 mm, close and soft behind, held by hand",
        up: 2.0,
        room: 0.75,
        focal: 85.0,
        aim: 0.8,
        nodes: &[
            (
                "camera_focus",
                r#"{"on":"object","object":"$subject","fstop":1.8,"blades":9,"blade_curvature":0.4}"#,
            ),
            ("camera_shake", r#"{"shake":"handheld_still","strength":0.6}"#),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "interview",
        name: "Interview",
        help: "50 mm on a tripod, the subject on a third",
        round: 20.0,
        up: 0.0,
        room: 1.1,
        focal: 50.0,
        aim: 0.7,
        nodes: &[
            SUBJECT,
            ("camera_operator", r#"{"follow":"$subject","at_x":-0.33,"dead":0.2}"#),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "handheld follow",
        name: "Handheld Follow",
        help: "Walks behind the subject and reacts a moment late",
        round: 170.0,
        up: 10.0,
        focal: 28.0,
        room: 1.6,
        nodes: &[SUBJECT, GLIDES, HELD, ("camera_shake", r#"{"shake":"walking"}"#)],
        ..PLAIN
    },
    ReadyShot {
        id: "steadicam follow",
        name: "Steadicam Follow",
        help: "Glides along beside the subject",
        round: 70.0,
        up: 5.0,
        focal: 32.0,
        room: 1.6,
        nodes: &[
            SUBJECT,
            GLIDES,
            HELD,
            ("camera_shake", r#"{"shake":"handheld_still","strength":0.4}"#),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "push in",
        name: "Slow Push In",
        help: "Some seconds towards the subject: something matters",
        up: 3.0,
        focal: 40.0,
        room: 1.7,
        nodes: &[
            SUBJECT,
            (
                "camera_move",
                r#"{"move":"push in","amount":"$away*0.4","length":96.0}"#,
            ),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "crane reveal",
        name: "Crane Reveal",
        help: "Rises and looks down to show the place",
        round: 0.0,
        up: 4.0,
        focal: 24.0,
        room: 1.6,
        nodes: &[
            ("camera_rig", r#"{"rig":"crane"}"#),
            (
                "camera_move",
                r#"{"move":"rise and look down","amount":"$size*2.5","length":120.0}"#,
            ),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "orbit",
        name: "Orbit",
        help: "A quarter turn round the subject",
        room: 1.5,
        nodes: &[
            SUBJECT,
            ("camera_move", r#"{"move":"orbit","amount":90.0,"length":120.0}"#),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "vertigo",
        name: "Vertigo",
        help: "The room stretches while the subject keeps its size",
        round: 0.0,
        up: 2.0,
        room: 1.2,
        nodes: &[("camera_move", r#"{"move":"dolly zoom","amount":2.2,"length":72.0}"#)],
        ..PLAIN
    },
    ReadyShot {
        id: "whip pan",
        name: "Whip Pan",
        help: "Snaps round to the subject",
        nodes: &[("camera_move", r#"{"move":"whip pan","amount":80.0,"length":9.0}"#)],
        ..PLAIN
    },
    ReadyShot {
        id: "car mount",
        name: "Car Mount",
        help: "Bolted to the subject and rattling with the road",
        round: 205.0,
        up: 12.0,
        focal: 24.0,
        room: 1.5,
        nodes: &[
            ("camera_rig", r#"{"rig":"car mount","follow":"$subject","turn":true}"#),
            ("camera_shake", r#"{"shake":"rough_road"}"#),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "drone",
        name: "Drone",
        help: "High behind, leaning into its turns",
        round: 180.0,
        up: 30.0,
        focal: 24.0,
        room: 2.6,
        nodes: &[
            ("camera_rig", r#"{"rig":"drone","follow":"$subject","bank":0.8}"#),
            HELD,
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "giant",
        name: "Make It Huge",
        help: "Low, wide and slow, and the ground shakes with its weight",
        round: 15.0,
        up: -3.0,
        focal: 24.0,
        room: 1.25,
        aim: 0.6,
        nodes: &[
            ("camera_impact", "{}"),
            ("camera_shake", r#"{"shake":"handheld_still","strength":0.5}"#),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "miniature",
        name: "Miniature",
        help: "From above with a leaning lens: a real place looks like a model",
        up: 42.0,
        focal: 60.0,
        room: 1.6,
        nodes: &[
            ("camera_lens", r#"{"focal":60.0,"tilt":8.0}"#),
            ("camera_focus", r#"{"fstop":1.0}"#),
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "scope",
        name: "Anamorphic Scope",
        help: "A 2.39 picture with oval blur and a little of the lens's bend",
        focal: 50.0,
        room: 1.4,
        size: Some([2048, 858]),
        nodes: &[
            (
                "camera_lens",
                r#"{"focal":50.0,"squeeze":2.0,"k1":0.02,"uneven_x":0.015,"cats_eye":0.4,"natural_dark":0.3}"#,
            ),
            SUBJECT,
        ],
        ..PLAIN
    },
    ReadyShot {
        id: "imax",
        name: "IMAX 1.43",
        help: "The tallest cinema picture, as shown from 15-perf 70 mm film. Keep the action in the 2.39 crop for other screens",
        focal: 50.0,
        room: 1.8,
        size: Some([4096, 2864]),
        body: r#"{"sensor":"imax_15_70"}"#,
        nodes: &[("camera_focus", r#"{"fstop":5.6}"#)],
        ..PLAIN
    },
    ReadyShot {
        id: "imax digital",
        name: "IMAX 1.90",
        help: "The picture of digital IMAX screens",
        focal: 50.0,
        room: 1.7,
        size: Some([4096, 2160]),
        body: r#"{"sensor":"alexa_65"}"#,
        nodes: &[("camera_focus", r#"{"fstop":4.0}"#)],
        ..PLAIN
    },
    ReadyShot {
        id: "3d",
        name: "3D Pair",
        help: "Two cameras an eye's width apart, the subject at the screen",
        room: 1.5,
        nodes: &[("camera_stereo", r#"{"converge":"$away","eye_distance":"$eyes"}"#)],
        ..PLAIN
    },
    ReadyShot {
        id: "phone",
        name: "Phone Video",
        help: "Upright, all sharp, and it wobbles as phones do",
        focal: 26.0,
        up: 4.0,
        room: 1.4,
        size: Some([1080, 1920]),
        body: r#"{"rolling":"top_bottom","rolling_share":0.2}"#,
        nodes: &[("camera_shake", r#"{"shake":"handheld_restless"}"#)],
        ..PLAIN
    },
];

/// What a shot is placed round.
pub struct Around {
    /// The object to follow and to focus on, when there is one.
    pub subject: Option<Value>,
    pub center: Vector,
    /// How long, wide and high it is.
    pub size: Vector,
    /// The width of the picture over its height, for a shot that has no size of its own.
    pub aspect: f64,
}

/// A node to make, with its settings.
pub type Step = (&'static str, Map);

fn read(text: &str) -> Map {
    let all = Value::read(text).expect("written in this file");
    all.map().cloned().expect("settings by name")
}

/// To a tenth of a millimeter, so that no number looks odd in the panel.
fn neat(x: f64) -> f64 {
    (x * 1e4).round() / 1e4
}

impl ReadyShot {
    /// The types of its nodes, from the body to the camera.
    pub fn kinds(&self) -> impl Iterator<Item = &'static str> {
        let more = self
            .nodes
            .iter()
            .map(|(kind, _)| *kind)
            .filter(|kind| *kind != "camera_lens");
        ["camera_body", "camera_lens"]
            .into_iter()
            .chain(more)
            .chain([super::CAMERA])
    }

    pub fn size(&self) -> Option<[u32; 2]> {
        self.size
    }

    /// Its nodes from the body on, the lens second, without the camera at the end.
    pub fn build(&self, round: &Around) -> Vec<Step> {
        let aspect = self.size.map_or(round.aspect, |[w, h]| f64::from(w) / f64::from(h));
        let [long, wide, high] = round.size.map(|x| x.max(1e-3));
        let size = long.max(wide).max(high);
        let look = plus(round.center, [0.0, 0.0, 1.0], (self.aim - 0.5) * high);

        let mut lens = read("{}");
        lens.set("focal", self.focal.into());
        for (_, more) in self.nodes.iter().filter(|(kind, _)| *kind == "camera_lens") {
            read(more).iter().for_each(|(id, value)| lens.set(id, value.clone()));
        }
        let mut body = read(self.body);
        let half = 0.5 * Lens::of(body.iter().chain(lens.iter())).angle(aspect, None);
        let across = long.hypot(wide);
        let away = 0.5 * self.room * high.max(across / aspect) / half.to_radians().tan() + 0.5 * across;
        let (turn, up) = (self.round.to_radians(), self.up.to_radians());
        let way = [turn.sin() * up.cos(), -turn.cos() * up.cos(), up.sin()];
        let mut eye = plus(look, way, away);
        eye[2] = eye[2].max(round.center[2] - 0.5 * high + 0.02 * size); // not under the ground it stands on
        body.set("position", eye.map(neat).into());
        body.set("target", look.map(neat).into());

        let filled = |value: &Value| -> Option<Value> {
            let Some(word) = value.text().and_then(|t| t.strip_prefix('$')) else {
                return Some(value.clone());
            };
            let (word, by) = word.split_once('*').unwrap_or((word, "1"));
            let number = match word {
                "subject" => return round.subject.clone(),
                "size" => size,
                "away" => away,
                _ => (1000.0 * away / 30.0).min(65.0), // comfortable for the eyes, and no farther apart than they are
            };
            Some(neat(number * by.parse().unwrap_or(1.0)).into())
        };
        let mut all = vec![("camera_body", body), ("camera_lens", lens)];
        for (kind, settings) in self.nodes.iter().filter(|(kind, _)| *kind != "camera_lens") {
            let mut settings: Map = (read(settings).iter())
                .filter_map(|(id, value)| Some((id.clone(), filled(value)?)))
                .collect();
            let nobody = round.subject.is_none();
            if nobody && *kind == "camera_operator" {
                settings.set("point", look.map(neat).into());
            }
            if nobody && *kind == "camera_focus" && settings.get("on").is_some() {
                settings.set("on", "point".into());
                settings.set("point", look.map(neat).into());
            }
            if settings.get("rig") == Some(&"crane".into()) {
                // the body is the foot of the crane: behind the camera, so that the shot begins as it was framed
                const LIFT: f64 = 20.0;
                const ARM: f64 = 4.0;
                let to = less(look, eye);
                let (swing, lift) = (to[0].atan2(to[1]), LIFT.to_radians());
                let arm = [swing.sin() * lift.cos(), swing.cos() * lift.cos(), lift.sin()];
                all[0].1.set("position", plus(eye, arm, -ARM).map(neat).into());
                settings.set("arm", ARM.into());
                settings.set("lift", LIFT.into());
                settings.set("swing", neat(swing.to_degrees()).into());
            }
            all.push((kind, settings));
        }
        all
    }
}

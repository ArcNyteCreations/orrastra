// SPDX-License-Identifier: GPL-3.0-or-later
//! A person looks at finished renders, compares two, and saves what they see. The pictures are made here, without rendering.

mod stage;

use std::path::Path;

use half::f16;
use orrastra_core::{Desk, Finals, Folders, KeptPicture, Start};
use orrastra_window::File;
use stage::{Camera, Stage};

/// Smoothly from dark to bright, so that a picture that is a little off shows.
fn keep(finals: &Finals, id: &str, tint: [f32; 3], samples: &str) {
    let size = [160u32, 90];
    let light = (0..size[0] * size[1]).map(|i| {
        let (x, y) = (i % size[0], i / size[0]);
        let bright = (x as f32 + 1.0) / size[0] as f32 * if (x / 20 + y / 15) % 2 == 0 { 1.0 } else { 0.4 };
        let [r, g, b] = tint.map(|t| f16::from_f32(t * bright));
        [r, g, b, f16::ONE]
    });
    let picture = KeptPicture {
        size,
        whole: size,
        begin: [0, 0],
        pixel: 1.0,
        frame: 7,
        finished: true,
        about: vec![("Scene".into(), "Test".into()), ("Samples".into(), samples.into())],
        made: [
            ("Samples".to_owned(), samples.to_owned()),
            ("Width".into(), "160".into()),
        ]
        .into(),
        light: light.collect(),
        depth: (0..size[0] * size[1]).map(|i| (i % size[0]) as f32).collect(),
    };
    let file = finals.picture_file(id);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    picture.write(&file).unwrap();
}

struct Looks {
    s: Stage,
    camera: Camera,
}

impl Looks {
    /// The window as it is once pictures are read and on the card.
    fn take(&mut self) -> Vec<u8> {
        self.s.until(|_| true);
        let size = self.s.size;
        let picture = self.s.step(vec![]);
        self.camera.whole(&picture, size)
    }

    fn pixel(&self, all: &[u8], at: [f32; 2]) -> [u8; 3] {
        let i = (at[1] as usize * self.s.size[0] as usize + at[0] as usize) * 4;
        [all[i], all[i + 1], all[i + 2]]
    }
}

fn png(place: &Path) -> Vec<u8> {
    let file = std::io::BufReader::new(std::fs::File::open(place).unwrap());
    let mut png = png::Decoder::new(file);
    png.set_transformations(png::Transformations::STRIP_16);
    let mut png = png.read_info().unwrap();
    let mut all = vec![0; png.output_buffer_size().unwrap()];
    let info = png.next_frame(&mut all).unwrap();
    assert_eq!((info.width, info.height), (160, 90));
    let each = info.color_type.samples();
    all.chunks(each).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

#[test]
fn two_renders_are_compared_and_a_saved_one_looks_as_in_the_window() {
    let home = tempfile::tempdir().unwrap();
    let folders = Folders {
        person: home.path().join("person"),
        local: home.path().join("local"),
    };
    let finals = Finals::new(home.path().join("local/renders"));
    keep(&finals, "001-red", [1.0, 0.1, 0.1], "64");
    keep(&finals, "002-blue", [0.1, 0.1, 1.0], "256");
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    let mut s = Stage::of(desk);
    s.until(|_| true);
    s.key("F11");
    s.step(vec![]);

    let [_, (beside, _)] = s.window.windows()[..] else {
        panic!("F11 opens a window of its own");
    };
    (s.at, s.size) = (beside, [900.0, 600.0]);
    s.step(vec![]); // its letters are its own
    let camera = Camera::new(&s);
    let mut l = Looks { s, camera };
    while l.s.window.desk().slots().newest() != Some(1) {
        l.s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    l.take();
    assert!(l.s.says("Render in slot 2: Test, frame 7"));

    // the newest is there, as large as it fits
    let r = l.s.find("Render in slot 2: Test, frame 7").unwrap().1;
    let (left, right) = ([r.x + r.w * 0.3, r.y + r.h * 0.44], [r.x + r.w * 0.8, r.y + r.h * 0.44]);
    l.s.go(left);
    l.s.key("Num 1");
    let all = l.take();
    l.camera.save(&mut l.s, "slots-one");
    let middle = [r.x + r.w / 2.0, r.y + r.h / 2.0];

    // what is saved has the very pixels the window shows at 100 %
    l.s.key("Alt+S");
    l.s.step(vec![]);
    let file = l.s.window.wants_file();
    assert_eq!(file, Some(File::SaveRender));
    let place = home.path().join("saved.png");
    l.s.window.chosen(File::SaveRender, Some(&place));
    l.s.until(|_| place.exists());
    let saved = png(&place);
    let begin = [(middle[0] - 80.0).round(), (middle[1] - 45.0).round()];
    let mut off = 0;
    for y in 0..90 {
        for x in 0..160 {
            let seen = l.pixel(&all, [begin[0] + x as f32, begin[1] + y as f32]);
            let i = (y * 160 + x) * 3;
            off = off.max((0..3).map(|k| seen[k].abs_diff(saved[i + k])).max().unwrap());
        }
    }
    assert!(off <= 1, "a saved pixel is {off} of 255 off from what the window shows");

    // a line between the two: the shown one at its left, the one before at its right
    l.s.key("Home");
    l.s.key("W");
    let all = l.take();
    let [a, b] = [left, right].map(|p| l.pixel(&all, p));
    assert!(a[2] > a[0] && b[0] > b[2], "{a:?} {b:?}");
    l.s.key("I");
    l.take();
    assert!(l.s.says("Samples: 256 64") && !l.s.says("Width"));
    l.camera.save(&mut l.s, "slots-wipe");
    l.s.key("I");
    l.s.drag(middle, [r.x + r.w * 0.9, middle[1]]);
    let all = l.take();
    let b = l.pixel(&all, right);
    assert!(b[2] > b[0], "the line didn't move: {b:?}");
    // the other way around
    l.s.key("X");
    let all = l.take();
    let b = l.pixel(&all, right);
    assert!(b[0] > b[2], "{b:?}");
    l.s.key("S");
    l.take();
    l.camera.save(&mut l.s, "slots-side");
    l.s.key("D");
    l.take();
    l.camera.save(&mut l.s, "slots-difference");
    l.s.key("D");
    l.s.key("Z");
    let all = l.take();
    let [a, b] = [left, right].map(|p| l.pixel(&all, p));
    assert!(
        a[0] == a[2] && a[0] > b[0] + 40,
        "near is brighter than far: {a:?} {b:?}"
    );

    l.s.key("F11");
    l.s.step(vec![]);
    assert_eq!(l.s.window.windows().len(), 1, "F11 closes it again");
}

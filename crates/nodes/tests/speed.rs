// SPDX-License-Identifier: GPL-3.0-or-later
//! How long Point Code takes over 10 million points, to hold against the old app on the same machine: `speed.py` beside the old
//! answers does the same there. `cargo test --release -p orrastra-nodes --test speed -- --ignored --nocapture`

mod works;

use std::time::{Duration, Instant};

use orrastra_geometry::{Column, Cuts, Geometry};
use orrastra_nodes::{NodeCode, Sort};
use orrastra_scene::Scene;

use works::{Works, node, wire};

const MANY: u64 = 10_000_000;
const CODES: [&str; 4] = [
    "@P = @P * 1.1 + vec(0, 0.1, 0)",
    "@out = sin(@P.x * 3) * cos(@P.y) + sqrt(abs(@P.z))",
    "if @P.x > 0:\n    @P.y += 0.5 * @P.x ** 2\nelse:\n    @P.z = mix(@P.z, 1, 0.3)",
    "@P += noise3(@P * 3) * 0.1",
];

const POINTS: &[NodeCode] = &[NodeCode {
    of: "library_model", // a type that is not here yet
    version: 1,
    reads: &[],
    sort: Sort::Rows,
    work: |call| {
        let cuts = Cuts::even(MANY);
        let place = Column::make(call.bench, &cuts, 3, |rows| {
            let one = |k: u64| ((k * 7919) % 10_007) as f32 / 5000.0 - 1.0;
            Ok((3 * rows.start..3 * rows.end).map(one).collect::<Vec<f32>>())
        })?;
        Ok(vec![Geometry::points(place, cuts).into()])
    },
}];

#[test]
#[ignore = "a measurement, not a check"]
fn code_over_ten_million_points() {
    let works = Works::new(std::thread::available_parallelism().unwrap().get(), 8 << 30, POINTS);
    let mut scene = Scene::new();
    node(&mut scene, "points", "library_model", []);
    works.work(&scene, ["points"]);
    for code in CODES {
        let took = (0..3).map(|i| {
            let id = format!("it{i}");
            let code = format!("{code}\n# {i}"); // else the answer is known from before
            node(&mut scene, &id, "point_code", [("code", code.as_str().into())]);
            wire(&mut scene, "points.geometry", &format!("{id}.geometry"));
            let start = Instant::now();
            let results = works.work(&scene, [&id]);
            let took = start.elapsed();
            let wrong = &results.all.values().next().unwrap().wrong;
            assert!(wrong.is_none(), "{}", wrong.as_ref().unwrap());
            took
        });
        println!("{:?} {code:?}", took.min().unwrap_or(Duration::MAX));
    }
}

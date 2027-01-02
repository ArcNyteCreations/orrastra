// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands in front of a light, as its node works it out.

mod works;

use orrastra_nodes::Data;
use orrastra_nodes::light::Light;
use orrastra_nodes::light::front::InFront;
use orrastra_scene::{Scene, Value};

use works::{Works, node, want};

fn light<const N: usize>(works: &Works, settings: [(&str, Value); N]) -> Result<(Light, InFront), String> {
    let mut scene = Scene::new();
    node(&mut scene, "a", "light", settings);
    let results = works.work(&scene, ["a"]);
    if !results.wrong.is_empty() {
        return Err(format!("{:?}", results.wrong));
    }
    match results.all[&want("a")].data.as_deref() {
        Some([Data::Light(light)]) => Ok((**light).clone()),
        _ => Err(format!("{:?}", results.wrong)),
    }
}

/// A file of a lamp that sends light below only: 200 candela from north over east, and 100 from south over west.
const LAMP: &str = "IESNA:LM-63-2002\nTILT=NONE\n1 -1 1 3 6 1 2 0 0 0 1 1 50\n0 45 90\n0 90 91 180 270 360\n200 200 200\n200 200 200\n100 100 100\n100 100 100\n100 100 100\n200 200 200\n";

#[test]
fn a_real_lamps_file_says_how_much_goes_where() {
    let works = Works::new(2, 1 << 26, &[]);
    let file = works.folder.join("lamp.ies");
    let name = || Value::from(file.to_string_lossy().as_ref());
    std::fs::write(&file, LAMP).unwrap();
    let (shaped, in_front) = light(&works, [("ies_file", name()), ("power", 50.0.into())]).unwrap();
    let profile = in_front.profile.as_ref().unwrap();
    assert!(
        (shaped.with(Some(profile)).watts() - 50.0).abs() < 1e-9,
        "its Power counts"
    );
    assert!(
        profile.picture.mean().iter().all(|x| (x - 1.0).abs() < 0.01),
        "{:?}",
        profile.picture.mean()
    );
    // candela by way: straight down, up, and around the compass from +y on to +x
    let per = profile.lumens / (4.0 * std::f64::consts::PI);
    for (way, wants) in [
        ([0.0, 0.0, -1.0], 200.0),
        ([0.0, 0.0, 1.0], 0.0),
        ([0.0, 0.8, -0.6], 200.0),
        ([0.8, 0.0, -0.6], 200.0),
        ([0.0, -0.8, -0.6], 100.0),
        ([-0.8, 0.0, -0.6], 100.0),
    ] {
        let is = f64::from(profile.picture.at(way)[0]) * per;
        // straight down all sides meet, and between its numbers a profile is a curve
        let near = if way == [0.0, 0.0, -1.0] { 60.0 } else { 4.0 };
        assert!((is - wants).abs() < near, "{way:?}: {is} cd, not {wants}");
    }
    let (light_, in_front) = light(
        &works,
        [
            ("ies_file", name()),
            ("ies_strength", "file".into()),
            ("exposure", 1.0.into()),
        ],
    )
    .unwrap();
    let watts = light_.with(in_front.profile.as_ref()).watts();
    assert!(
        (watts * 683.0 / profile.lumens - 2.0).abs() < 1e-6,
        "{watts} W for {} lm",
        profile.lumens
    );

    std::fs::remove_file(&file).unwrap();
    let gone = light(&works, [("ies_file", name())]).unwrap_err();
    assert!(gone.contains("lamp.ies"), "{gone}");
    assert!(
        light(&works, [("ies_file", name()), ("kind", "sun".into())]).is_ok(),
        "a sun has none"
    );
}

/// A full warming gel makes daylight a studio lamp, and a pattern lets part of the light through and has no seam.
#[test]
fn gels_and_patterns_are_as_their_names_say() {
    let works = Works::new(2, 1 << 26, &[]);
    let color = |kelvin: f64, gel: &str| {
        let (light, _) = light(
            &works,
            [
                ("use_temperature", true.into()),
                ("temperature", kelvin.into()),
                ("gel", gel.into()),
            ],
        )
        .unwrap();
        let all: [f64; 3] = std::array::from_fn(|k| light.color[k] * light.gel[k]);
        all.map(|x| x / all[1])
    };
    for (kelvin, gel, becomes) in [(5600.0, "warmer", 3200.0), (3200.0, "cooler", 5700.0)] {
        let (is, wants) = (color(kelvin, gel), color(becomes, "none"));
        assert!(
            (0..3).all(|k| (is[k] / wants[k] - 1.0).abs() < 0.03),
            "{gel}: {is:?}, not {wants:?}"
        );
    }
    let pictures = std::env::var_os("ORRASTRA_PICTURES");
    for of in [
        "window", "blinds", "leaves", "branches", "bars", "grid", "dots", "breakup", "clouds", "water", "gradient",
    ] {
        let (_, in_front) = light(&works, [("pattern", of.into())]).unwrap();
        let picture = in_front.slide.unwrap();
        let [wide, high] = picture.size();
        let of_dot = |i: usize, j: usize| {
            let dot = picture.dots()[j * wide + i];
            f64::from(dot & 511) * 2f64.powi((dot >> 27) as i32 - 24)
        };
        let all: Vec<f64> = (0..wide * high)
            .map(|n| of_dot(n % wide, high - 1 - n / wide))
            .collect();
        let mean = all.iter().sum::<f64>() / all.len() as f64;
        assert!(
            (0.2..0.9).contains(&mean) && all.iter().all(|x| (0.0..1.01).contains(x)),
            "{of}: {mean}"
        );
        if let Some(folder) = &pictures {
            let dots: Vec<u8> = all.iter().map(|x| (x * 255.0) as u8).collect();
            let to = std::path::Path::new(folder).join(format!("pattern-{of}.png"));
            image::save_buffer(to, &dots, wide as u32, high as u32, image::ColorType::L8).unwrap();
        }
    }
}

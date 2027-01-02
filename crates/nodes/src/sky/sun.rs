// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the sun stands, by place and time (after Jean Meeus, Astronomical Algorithms, 1998, chapter 25, the shorter way: good to a hundredth of
//! a degree for centuries). Air bends its light up by half a degree at the horizon, which is left out, as in Blender.

/// A time as clocks at a place show it. Numbers beyond a month or a day run on into the next.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// In degrees, north and east of the middle.
    pub latitude: f64,
    pub longitude: f64,
    pub year: f64,
    pub month: f64,
    pub day: f64,
    pub hour: f64,
    /// Hours that the clocks are ahead of Greenwich.
    pub zone: f64,
}

/// Days since noon of January 1, 2000 in Greenwich.
fn days(m: &Moment) -> f64 {
    // whole months, with January and February as the last ones of the year before
    let months = m.year.floor() * 12.0 + m.month.floor() - 3.0;
    let (year, month) = ((months / 12.0).floor(), months.rem_euclid(12.0));
    let before = 365.0 * year + (year / 4.0).floor() - (year / 100.0).floor() + (year / 400.0).floor();
    let of_year = ((153.0 * month + 2.0) / 5.0).floor();
    before + of_year + m.day - 730_426.0 + (m.hour - m.zone) / 24.0 - 0.5
}

/// How high the sun stands over the level, and where on the compass: 0 is north and 90 is east. In degrees.
pub fn sun_at(m: &Moment) -> [f64; 2] {
    let days = days(m);
    let t = days / 36525.0;
    let sin = |degrees: f64| degrees.to_radians().sin();
    let long = 280.46646 + t * (36000.76983 + t * 0.0003032);
    let about = 357.52911 + t * (35999.05029 - t * 0.0001537);
    let more = (1.914602 - t * (0.004817 + t * 0.000014)) * sin(about)
        + (0.019993 - t * 0.000101) * sin(2.0 * about)
        + 0.000289 * sin(3.0 * about);
    let node = 125.04 - 1934.136 * t;
    let seen = (long + more - 0.00569 - 0.00478 * sin(node)).to_radians();
    let tilt = (23.439291 - 0.0130042 * t + 0.00256 * node.to_radians().cos()).to_radians();
    let right = (tilt.cos() * seen.sin()).atan2(seen.cos());
    let up = (tilt.sin() * seen.sin()).asin();
    // how far the earth has turned
    let turned = 280.46061837 + 360.98564736629 * days + t * t * 0.000387933;
    let hour = (turned + m.longitude).to_radians() - right;
    let here = m.latitude.to_radians();
    let high = here.sin() * up.sin() + here.cos() * up.cos() * hour.cos();
    let east = -up.cos() * hour.sin();
    let north = up.sin() * here.cos() - up.cos() * here.sin() * hour.cos();
    [
        high.clamp(-1.0, 1.0).asin().to_degrees(),
        east.atan2(north).to_degrees().rem_euclid(360.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: Moment = Moment {
        latitude: 40.0,
        longitude: 0.0,
        year: 2026.0,
        month: 6.0,
        day: 21.0,
        hour: 12.0,
        zone: 0.0,
    };

    /// What calendars and almanacs say, and no formula of ours.
    #[test]
    fn the_sun_stands_where_almanacs_have_it() {
        let near = |got: f64, wants: f64, by: f64| assert!((got - wants).abs() < by, "{got}, not {wants}");
        // 90 less the latitude, and the tilt of the earth on top in June and off in December
        near(sun_at(&NOON)[0], 50.0 + 23.436, 0.02);
        let winter = Moment { month: 12.0, ..NOON };
        near(sun_at(&winter)[0], 50.0 - 23.436, 0.02);
        // clocks are 16.4 minutes behind it early in November and 14.2 before it in the middle of February
        let crosses = |month: f64, day: f64| {
            let round = |hour| {
                sun_at(&Moment {
                    month,
                    day,
                    hour,
                    ..NOON
                })[1]
            };
            let (a, b) = (round(11.5), round(12.5));
            11.5 + (180.0 - a) / (b - a)
        };
        near((12.0 - crosses(11.0, 3.0)) * 60.0, 16.4, 0.3);
        near((12.0 - crosses(2.0, 11.0)) * 60.0, -14.2, 0.3);
        // the start of spring 2026: March 20, 14:46 in Greenwich. The sun is over the equator and rises in the east everywhere
        let spring = Moment {
            month: 3.0,
            day: 20.0,
            hour: 14.0 + 46.0 / 60.0,
            latitude: 90.0,
            ..NOON
        };
        near(sun_at(&spring)[0], 0.0, 0.005);
        let dawn = Moment {
            latitude: 0.0,
            hour: 6.0 + 7.5 / 60.0,
            ..spring
        };
        near(sun_at(&dawn)[1], 90.0, 0.3);
        near(sun_at(&dawn)[0], 0.0, 0.3);
        // south of the equator it crosses in the north
        let south = sun_at(&Moment {
            latitude: -34.0,
            ..NOON
        })[1];
        assert!(!(2.0..358.0).contains(&south), "{south}");
        // the same moment by other clocks, and told in days and months that run over
        let there = sun_at(&Moment {
            longitude: -118.0,
            hour: 9.5,
            zone: -8.0,
            ..NOON
        });
        let other = Moment {
            longitude: -118.0,
            month: 5.0,
            day: 52.0,
            hour: 17.5,
            ..NOON
        };
        let again = sun_at(&other);
        near(there[0], again[0], 1e-6);
        near(there[1], again[1], 1e-6);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! How large screws, nuts and their holes are. Metric ones by ISO 273 (holes), ISO 4762, 4017, 10642 and 7380-1 (heads) and ISO 4032
//! (nuts); inch ones by ASME B18.2.1, B18.2.2 and B18.3, with the drills that are sold for them.

/// One thread size, in millimeters or inches.
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    name: &'static str,
    /// Across the thread, and from one turn to the next.
    pub d: f64,
    pub pitch: f64,
    /// A hole the screw goes through: close, normal, loose; and one that a thread is cut into.
    pub holes: [f64; 4],
    /// Each across, high, and the wrench. The countersunk one goes to a sharp edge and is as high as its cone.
    pub socket: [f64; 3],
    pub hex: [f64; 2],
    pub sunk: [f64; 2],
    pub round: [f64; 3],
    pub nut: f64,
    /// Across the sunk place for a socket head.
    pub bore: f64,
    /// Of the cone of a countersunk head, in degrees.
    pub cone: f64,
    /// How much thinner than its name says the thread of a screw is, so that it turns in a nut: class 6g of ISO 965-1.
    pub slack: f64,
}

#[expect(clippy::too_many_arguments)]
const fn size(
    name: &'static str,
    thread: [f64; 2],
    holes: [f64; 4],
    socket: [f64; 3],
    hex: [f64; 2],
    sunk: [f64; 2],
    round: [f64; 3],
    [nut, bore, cone]: [f64; 3],
) -> Size {
    let [d, pitch] = thread;
    Size {
        name,
        d,
        pitch,
        holes,
        socket,
        hex,
        sunk,
        round,
        nut,
        bore,
        cone,
        slack: 0.0,
    }
}

#[rustfmt::skip]
const METRIC: [Size; 13] = [
    //             thread      holes                     socket head       hex head      countersunk   round head       nut, bore, cone
    size("M1.6", [1.6, 0.35], [1.7, 1.8, 2.0, 1.25],   [3.0, 1.6, 1.5],  [3.2, 1.1],  [3.6, 0.9],   [2.8, 0.9, 0.9],  [1.3, 3.5, 90.0]),
    size("M2",   [2.0, 0.4],  [2.2, 2.4, 2.6, 1.6],    [3.8, 2.0, 1.5],  [4.0, 1.4],  [4.7, 1.3],   [3.5, 1.1, 1.3],  [1.6, 4.4, 90.0]),
    size("M2.5", [2.5, 0.45], [2.7, 2.9, 3.1, 2.05],   [4.5, 2.5, 2.0],  [5.0, 1.7],  [5.88, 1.5],  [4.5, 1.5, 1.5],  [2.0, 5.5, 90.0]),
    size("M3",   [3.0, 0.5],  [3.2, 3.4, 3.6, 2.5],    [5.5, 3.0, 2.5],  [5.5, 2.0],  [6.72, 2.0],  [5.7, 1.65, 2.0], [2.4, 6.5, 90.0]),
    size("M4",   [4.0, 0.7],  [4.3, 4.5, 4.8, 3.3],    [7.0, 4.0, 3.0],  [7.0, 2.8],  [8.96, 2.5],  [7.6, 2.2, 2.5],  [3.2, 8.0, 90.0]),
    size("M5",   [5.0, 0.8],  [5.3, 5.5, 5.8, 4.2],    [8.5, 5.0, 4.0],  [8.0, 3.5],  [11.2, 3.0],  [9.5, 2.75, 3.0], [4.7, 9.5, 90.0]),
    size("M6",   [6.0, 1.0],  [6.4, 6.6, 7.0, 5.0],    [10.0, 6.0, 5.0], [10.0, 4.0], [13.44, 4.0], [10.5, 3.3, 4.0], [5.2, 11.0, 90.0]),
    size("M8",   [8.0, 1.25], [8.4, 9.0, 10.0, 6.8],   [13.0, 8.0, 6.0], [13.0, 5.3], [17.92, 5.0], [14.0, 4.4, 5.0], [6.8, 14.0, 90.0]),
    size("M10",  [10.0, 1.5], [10.5, 11.0, 12.0, 8.5], [16.0, 10.0, 8.0], [16.0, 6.4], [22.4, 6.0], [17.5, 5.5, 6.0], [8.4, 17.5, 90.0]),
    size("M12",  [12.0, 1.75], [13.0, 13.5, 14.5, 10.2], [18.0, 12.0, 10.0], [18.0, 7.5], [26.88, 8.0], [21.0, 6.6, 8.0], [10.8, 20.0, 90.0]),
    size("M16",  [16.0, 2.0], [17.0, 17.5, 18.5, 14.0], [24.0, 16.0, 14.0], [24.0, 10.0], [33.6, 10.0], [28.0, 8.8, 10.0], [14.8, 26.0, 90.0]),
    size("M20",  [20.0, 2.5], [21.0, 22.0, 24.0, 17.5], [30.0, 20.0, 17.0], [30.0, 12.5], [40.32, 12.0], [35.0, 11.0, 12.0], [18.0, 32.0, 90.0]),
    size("M24",  [24.0, 3.0], [25.0, 26.0, 28.0, 21.0], [36.0, 24.0, 19.0], [36.0, 15.0], [48.0, 14.0], [42.0, 13.2, 14.0], [21.5, 39.0, 90.0]),
];

#[rustfmt::skip]
const INCH: [Size; 10] = [
    size("#4",   [0.112, 1.0 / 40.0], [0.116, 0.1285, 0.144, 0.089],    [0.183, 0.112, 0.0938], [0.1875, 0.06], [0.255, 0.0625], [0.213, 0.059, 0.0625], [0.0938, 0.2188, 82.0]),
    size("#6",   [0.138, 1.0 / 32.0], [0.144, 0.1495, 0.1695, 0.1065],  [0.226, 0.138, 0.1094], [0.25, 0.093],  [0.307, 0.0781], [0.262, 0.073, 0.0781], [0.1094, 0.2812, 82.0]),
    size("#8",   [0.164, 1.0 / 32.0], [0.1695, 0.18, 0.1935, 0.136],    [0.27, 0.164, 0.1406],  [0.25, 0.11],   [0.359, 0.0938], [0.312, 0.087, 0.0938], [0.125, 0.3125, 82.0]),
    size("#10",  [0.19, 1.0 / 24.0],  [0.196, 0.2055, 0.221, 0.1495],   [0.312, 0.19, 0.1562],  [0.3125, 0.12], [0.411, 0.125],  [0.361, 0.101, 0.125],  [0.125, 0.375, 82.0]),
    size("1/4",  [0.25, 1.0 / 20.0],  [0.257, 0.2656, 0.2812, 0.201],   [0.375, 0.25, 0.1875],  [0.4375, 0.1562], [0.531, 0.1562], [0.437, 0.132, 0.1562], [0.2188, 0.4375, 82.0]),
    size("5/16", [0.3125, 1.0 / 18.0], [0.3281, 0.3438, 0.375, 0.257],  [0.469, 0.3125, 0.25],  [0.5, 0.2031],  [0.656, 0.1875], [0.547, 0.166, 0.1875], [0.2656, 0.5312, 82.0]),
    size("3/8",  [0.375, 1.0 / 16.0], [0.3906, 0.4062, 0.4375, 0.3125], [0.562, 0.375, 0.3125], [0.5625, 0.2344], [0.781, 0.2188], [0.656, 0.199, 0.2188], [0.3281, 0.625, 82.0]),
    size("1/2",  [0.5, 1.0 / 13.0],   [0.5156, 0.5312, 0.5625, 0.4219], [0.75, 0.5, 0.375],     [0.75, 0.3125], [0.938, 0.3125], [0.875, 0.265, 0.3125], [0.4375, 0.8125, 82.0]),
    size("5/8",  [0.625, 1.0 / 11.0], [0.6406, 0.6562, 0.6875, 0.5312], [0.938, 0.625, 0.5],    [0.9375, 0.3906], [1.188, 0.375], [1.0, 0.331, 0.375], [0.5469, 1.0, 82.0]),
    size("3/4",  [0.75, 1.0 / 10.0],  [0.7656, 0.7812, 0.8125, 0.6562], [1.125, 0.75, 0.625],   [1.125, 0.4688], [1.438, 0.5],   [1.312, 0.413, 0.5], [0.6406, 1.1875, 82.0]),
];

impl Size {
    /// `unit`: how many millimeters one of its numbers is.
    fn with_slack(self, unit: f64) -> Size {
        let slack = (0.015 + 0.011 * self.pitch * unit) / unit;
        Size { slack, ..self }
    }

    /// The same, this many times as large. What it is in numbers doesn't say the cone.
    fn times(self, by: f64) -> Size {
        let all = |x: f64| x * by;
        Size {
            name: self.name,
            d: all(self.d),
            pitch: all(self.pitch),
            holes: self.holes.map(all),
            socket: self.socket.map(all),
            hex: self.hex.map(all),
            sunk: self.sunk.map(all),
            round: self.round.map(all),
            nut: all(self.nut),
            bore: all(self.bore),
            cone: self.cone,
            slack: all(self.slack),
        }
    }
}

/// By its name, in meters. For *own* the metric size that is nearest to `across`, made that large.
pub(super) fn size_of(name: &str, across: f64) -> Option<Size> {
    if name == "own" {
        let off = |s: &Size| libm::log(s.d * 1e-3 / across).abs();
        let near = METRIC.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        return near
            .filter(|_| across > 0.0)
            .map(|s| s.with_slack(1.0).times(across / s.d));
    }
    let of = |all: &[Size], unit: f64| {
        let found = all.iter().find(|s| s.name == name);
        found.map(|s| s.with_slack(unit * 1e3).times(unit))
    };
    of(&METRIC, 1e-3).or_else(|| of(&INCH, 0.0254))
}

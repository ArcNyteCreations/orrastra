// SPDX-License-Identifier: GPL-3.0-or-later
//! What things are made of: how heavy it is, and how it looks when nothing was done to it. The ids are those of the old app where
//! it had one, because the shapes of its scenes name them.

/// One kind of matter.
#[derive(Clone, Copy, Debug)]
pub struct Matter {
    pub id: &'static str,
    pub name: &'static str,
    /// In kg/m³.
    pub density: f64,
    /// As it looks on screen: red, green and blue from 0 to 1, not linear.
    seen: [f64; 3],
    metal: bool,
    pub roughness: f64,
    pub ior: f64,
    /// How much light goes through.
    pub clear: f64,
    /// Only scenes of the old app name it: it is another one here, or a finish.
    pub old: bool,
}

impl Matter {
    /// Its color, linear.
    pub fn color(&self) -> [f64; 3] {
        self.seen.map(linear)
    }

    pub fn metallic(&self) -> f64 {
        f64::from(u8::from(self.metal))
    }
}

/// From how a color looks on screen to how much light it gives back.
pub(crate) fn linear(x: f64) -> f64 {
    let x = if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    };
    (x * 1e6).round() / 1e6
}

const fn matt(id: &'static str, name: &'static str, density: f64, seen: [f64; 3], roughness: f64) -> Matter {
    Matter {
        id,
        name,
        density,
        seen,
        metal: false,
        roughness,
        ior: 1.5,
        clear: 0.0,
        old: false,
    }
}

const fn metal(id: &'static str, name: &'static str, density: f64, seen: [f64; 3], roughness: f64) -> Matter {
    Matter {
        metal: true,
        ..matt(id, name, density, seen, roughness)
    }
}

const fn clear(id: &'static str, name: &'static str, density: f64, seen: [f64; 3], rest: [f64; 3]) -> Matter {
    let [roughness, ior, clear] = rest;
    Matter {
        ior,
        clear,
        ..matt(id, name, density, seen, roughness)
    }
}

const fn old(matter: Matter) -> Matter {
    Matter { old: true, ..matter }
}

/// Everything known, by kind. Densities are rounded from tables of engineers and minerals. The looks of what the old app had are
/// the old app's.
pub static MATTER: [Matter; 45] = [
    metal("steel", "Steel", 7850.0, [0.56, 0.57, 0.58], 0.3),
    metal("stainless_steel", "Stainless Steel", 7930.0, [0.63, 0.62, 0.61], 0.25),
    metal("cast_iron", "Cast Iron", 7200.0, [0.38, 0.37, 0.36], 0.6),
    metal("aluminium", "Aluminum", 2700.0, [0.91, 0.92, 0.92], 0.25),
    metal("titanium", "Titanium", 4500.0, [0.54, 0.50, 0.45], 0.3),
    metal("copper", "Copper", 8960.0, [0.95, 0.64, 0.54], 0.25),
    metal("brass", "Brass", 8500.0, [0.91, 0.78, 0.42], 0.3),
    metal("bronze", "Bronze", 8800.0, [0.80, 0.60, 0.40], 0.35),
    metal("silver", "Silver", 10490.0, [0.97, 0.96, 0.91], 0.2),
    metal("gold", "Gold", 19300.0, [1.0, 0.78, 0.34], 0.2),
    metal("lead", "Lead", 11340.0, [0.44, 0.45, 0.47], 0.55),
    matt("concrete", "Concrete", 2400.0, [0.55, 0.54, 0.52], 0.9),
    matt("brick", "Brick", 1900.0, [0.55, 0.30, 0.22], 0.9),
    matt("stone", "Stone", 2700.0, [0.50, 0.49, 0.47], 0.8),
    matt("sandstone", "Sandstone", 2300.0, [0.72, 0.60, 0.44], 0.85),
    matt("plasterboard", "Plasterboard", 700.0, [0.85, 0.84, 0.82], 0.9),
    matt("clay", "Clay", 1800.0, [0.62, 0.60, 0.58], 0.6),
    matt("ceramic", "Ceramic", 2400.0, [0.88, 0.87, 0.84], 0.25),
    matt("wood", "Wood", 600.0, [0.55, 0.40, 0.26], 0.6),
    matt("oak", "Oak", 750.0, [0.50, 0.35, 0.20], 0.6),
    matt("pine", "Pine", 500.0, [0.68, 0.51, 0.31], 0.6),
    matt("cork", "Cork", 200.0, [0.70, 0.53, 0.37], 0.9),
    matt("paper", "Paper", 800.0, [0.93, 0.92, 0.89], 0.9),
    matt("leather", "Leather", 900.0, [0.30, 0.18, 0.11], 0.45),
    matt("plastic", "Plastic", 1050.0, [0.60, 0.60, 0.62], 0.35),
    clear("acrylic", "Acrylic", 1180.0, [1.0; 3], [0.0, 1.49, 1.0]),
    clear("polycarbonate", "Polycarbonate", 1200.0, [1.0; 3], [0.02, 1.585, 1.0]),
    matt("rubber", "Rubber", 1100.0, [0.08, 0.08, 0.09], 0.7),
    matt("foam", "Foam", 30.0, [0.90, 0.88, 0.80], 0.95),
    clear("glass", "Glass", 2500.0, [1.0; 3], [0.0, 1.5, 1.0]),
    clear("quartz", "Quartz", 2650.0, [1.0; 3], [0.05, 1.544, 1.0]),
    clear("salt", "Salt", 2170.0, [0.977, 0.977, 0.968], [0.3, 1.544, 0.6]),
    clear("ice", "Ice", 917.0, [0.962, 0.982, 1.0], [0.12, 1.31, 1.0]),
    clear("water", "Water", 1000.0, [1.0; 3], [0.0, 1.333, 1.0]),
    matt("wax", "Wax", 900.0, [0.90, 0.84, 0.70], 0.4),
    // what things are coated with, dry
    matt("paint", "Paint", 1300.0, [0.80, 0.80, 0.78], 0.35),
    matt("primer", "Primer", 1500.0, [0.55, 0.34, 0.28], 0.8),
    clear("varnish", "Varnish", 1050.0, [1.0; 3], [0.08, 1.5, 1.0]),
    clear("oil", "Oil", 920.0, [1.0; 3], [0.15, 1.47, 1.0]),
    matt("moss", "Moss", 300.0, [0.24, 0.33, 0.12], 0.95),
    matt("frost", "Frost", 200.0, [0.90, 0.92, 0.95], 0.95),
    old(matt("rust", "Rust", 4160.0, [0.43, 0.20, 0.09], 0.9)),
    old(matt("timber", "Timber", 600.0, [0.55, 0.40, 0.26], 0.6)),
    old(metal("spring_steel", "Spring Steel", 7850.0, [0.55, 0.56, 0.58], 0.18)),
    old(metal("sheet_steel", "Sheet Steel", 7850.0, [0.62, 0.64, 0.68], 0.3)),
];

pub fn matter(id: &str) -> Option<&'static Matter> {
    MATTER.iter().find(|m| m.id == id)
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What the programs share with us, byte for byte: the other half of the records in `shaders`.

use orrastra_field::V3;

macro_rules! shared {
    ($(#[$of:meta])* $name:ident { $($(#[$about:meta])* $field:ident: $kind:ty,)* }) => {
        $(#[$of])*
        #[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
        #[repr(C)]
        pub(crate) struct $name { $($(#[$about])* pub $field: $kind,)* }
    };
}

pub(crate) use shared;

/// Bytes of a path, of a waiting shadow ray, and of what is held for each pixel.
pub(crate) const PATH: u64 = 112;
pub(crate) const SHADOW_RAY: u64 = 100;
/// What a path needs more under a surface.
pub(crate) const UNDER: u64 = 68;
pub(crate) const SUM: u64 = 48;
pub(crate) const GIVEN: u64 = 32;

/// The sums of a pixel: light from a lamp or the sky, light that came over other surfaces, and three that nothing gives yet.
pub(crate) const SUMS: usize = 5;
pub(crate) const USED: [usize; 2] = [0, 1];

shared!(FormOnCard {
    low: V3,
    kind: u32,
    high: V3,
    /// 1: nothing is inside of it.
    hollow: u32,
    /// The record of its kind.
    data: u64,
});

shared!(ThingOnCard {
    back: [V3; 3],
    at: V3,
    least: f32,
    material: u32,
    /// The address of its [`FormOnCard`].
    form: u64,
    id: u32,
    object: u32,
    moves: u32,
    throws: u32,
});

shared!(Page {
    low: V3,
    turned: u32,
    high: V3,
    nodes_many: u32,
    tree: u64,
    things: u64,
    nodes: u64,
    made_of: u64,
    back: [V3; 3],
    at: V3,
    rows: [V3; 3],
    least: f32,
    id: u32,
    object: u32,
});

shared!(
    /// What a [`crate::material::Packed`] is on the card.
    MaterialOnCard {
        values: u64,
        words: u64,
        /// Only those that say how open it is.
        open: u64,
        pictures: u64,
        /// See [`crate::holes`]. 0: there is no map.
        holes: u64,
        words_many: u32,
        open_many: u32,
        flags: u32,
        /// Of its parts.
        first: u32,
        /// See [`crate::Material::group`].
        group: u32,
        /// Of a clear one, among them: [`ClearOnCard`].
        rank: u32,
    }
);

shared!(ObjectOnCard {
    back: [[f32; 4]; 3],
    rows: [[f32; 4]; 3],
    low: V3,
    index: f32,
    size: V3,
    random: f32,
    color: [f32; 4],
    moves: u32,
    middle: V3,
});

shared!(PictureOnCard {
    dots: u64,
    wide: u32,
    high: u32,
    kind: u32,
    spare: u32,
});

shared!(SubjectOnCard {
    shapes: ShapesOnCard,
    /// [`MaterialsOnCard`] and [`LightsOnCard`].
    materials: u64,
    lights: u64,
    /// [`AirOnCard`], or 0 where there is no smoke and no fog.
    air: u64,
});

shared!(AirOnCard {
    /// [`crate::tree::Node`].
    nodes: u64,
    /// [`SmokeOnCard`].
    all: u64,
    nodes_many: u32,
    fogs_many: u32,
    /// [`FogOnCard`].
    fogs: u64,
});

shared!(FogOnCard {
    color: V3,
    thick: f32,
    level: f32,
    fades: f32,
    leans: f32,
    spare: u32,
});

shared!(SmokeOnCard {
    back: [V3; 3],
    at: V3,
    bricks: [u32; 3],
    leans: f32,
    color: V3,
    thick: f32,
    where_: u64,
    most: u64,
    corners: u64,
});

shared!(ShapesOnCard {
    pages: u64,
    pages_many: u32,
    beside: u32,
    eye: V3,
    wire_wide: f32,
    wire_grows: f32,
    strands: u32,
    clear_many: u32,
    spare: u32,
    ways: u64,
    clear_nodes: u64,
});

shared!(MaterialsOnCard {
    all: u64,
    /// [`crate::tables`].
    tables: u64,
    /// [`ObjectOnCard`].
    objects: u64,
    /// [`ClearOnCard`], by rank. The first is air.
    clear: u64,
    /// Whether light goes straight through any.
    straight: u64,
    /// Whether any has a map of its holes.
    holes: u64,
});

shared!(
    /// What is known of a clear material where another one meets it.
    ClearOnCard {
        material: u32,
        ior: f32,
        tint: V3,
        /// 1: some of what is made of it can't be asked whether a place is inside.
        by_list: u32,
        /// Of the light in it, with each meter.
        lost: V3,
        leans: f32,
        scattered: V3,
        /// [`crate::GlassShadow`].
        shadow: u32,
        much: f32,
        splits: f32,
    }
);

shared!(LightsOnCard {
    sun: V3,
    sun_wide: f32,
    sunlight: V3,
    lamps_many: u32,
    sky: V3,
    suns_many: u32,
    /// [`LampOnCard`], suns first.
    lamps: u64,
    /// [`crate::lights::Branch`].
    tree: u64,
    sun_number: u32,
    seen: u32,
    around: V3,
    skies_many: u32,
});

shared!(AimOnCard {
    low: V3,
    lamp: u32,
    high: V3,
    upto: f32,
    share: f32,
    spare: [u32; 3],
});

shared!(LampOnCard {
    at: V3,
    kind: u32,
    x: V3,
    half_x: f32,
    y: V3,
    half_y: f32,
    light: V3,
    edge: f32,
    soft: f32,
    trail: u32,
    number: u32,
    flags: u32,
    shares: V3,
    moves: u32,
    /// [`LightPictureOnCard`], of a sky.
    picture: u64,
    /// [`FrontOnCard`], where something stands in front of it.
    front: u64,
});

shared!(FrontOnCard {
    at: V3,
    has: u32,
    x: V3,
    before: f32,
    y: V3,
    strength: f32,
    z: V3,
    much: f32,
    on_slide: [f32; 4],
    shift: [f32; 2],
    half: [f32; 2],
    aside: [f32; 4],
    ahead: [f32; 4],
    long: f32,
    focus: f32,
    /// Two [`LightPictureOnCard`]; 0: none.
    slide: u64,
    profile: u64,
});

shared!(LightPictureOnCard {
    dots: u64,
    chances: u64,
    size: [u32; 2],
    cells: [u32; 2],
    fine: u32,
    spare: u32,
});

shared!(PlainOnCard {
    points: u64,
    corners: u64,
    boxes: u64,
    columns: u64,
    boxes_many: u32,
    columns_many: u32,
});

shared!(ViewOnCard {
    at: V3,
    kind: u32,
    right: V3,
    high: f32,
    up: V3,
    near: f32,
    back: V3,
    far: f32,
    round: V3,
    falloff: f32,
    decentre: [f32; 2],
    uneven: [f32; 2],
    aside: [f32; 2],
    grows: f32,
    bends: u32,
    number: [f32; 8],
    iris: [f32; 2],
    focus: f32,
    sides: u32,
    lean: [f32; 2],
    turn: f32,
    curved: f32,
    whole: [u32; 2],
    begin: [i32; 2],
    moments: u64,
    many: u32,
    spare: u32,
});

shared!(ShutterOnCard {
    opens: u64,
    frame: f32,
    rolling: u32,
    line: f32,
    apart: u32,
});

shared!(Pixels {
    size: [u32; 2],
    spare: [u32; 2],
    sums: [u64; SUMS],
    samples: u64,
    coarse: u64,
    given: u64,
});

shared!(Engine {
    subject: SubjectOnCard,
    view: ViewOnCard,
    pixels: Pixels,
    paths: u64,
    shadows: u64,
    ready: u64,
    slow: u64,
    free: u64,
    counts: u64,
    paths_most: u32,
    bounces_most: u32,
    seed: u32,
    picture: u32,
    inside: [u32; 2],
    most_bounced: f32,
    least_alpha: f32,
    shutter: ShutterOnCard,
    /// [`AimOnCard`].
    aims: u64,
    aims_many: u32,
    spare: u32,
    /// Paths under a surface, and what each needs there. 0: there are none.
    deep: u64,
    unders: u64,
});

shared!(Counts {
    ready: [u32; 2],
    slow: [u32; 2],
    free: [u32; 2],
    begun: u64,
    many: [u32; 3],
    from: [u32; 3],
    make_first: u64,
    /// Of new paths, of bounces, of slow rays, of paths from lamps.
    groups: [[u32; 3]; 4],
    throw_first: u64,
    throw_many: u32,
    ended: u32,
    bounces: u32,
    shadows: u32,
    slowed: u32,
    slowed_shadows: u32,
    goes: u32,
    bad: u32,
    capped: u32,
    cut: u32,
    crowded: u32,
    spent: u32,
    slow_spent: u32,
    shadow_spent: u32,
    deep: [u32; 2],
    deep_many: u32,
    deep_from: u32,
    deep_groups: [u32; 3],
    deep_spent: u32,
});

shared!(Told {
    engine: u64,
    most: u32,
    most_slow: u32,
    until: u64,
    rows: [u32; 2],
    spent_most: u32,
    spare: u32,
});

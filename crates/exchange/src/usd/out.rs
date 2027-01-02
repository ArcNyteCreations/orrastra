// SPDX-License-Identifier: GPL-3.0-or-later
//! A material as a package of USD: on a ball, told twice. Once as OpenPBR by the nodes of MaterialX, and once as the plain surface that
//! every viewer knows.

use std::fmt::Write;
use std::io::Cursor;

use anyhow::{Context, Result};
use openusd::{usda, usdc, usdz};

use crate::gltf::out::ball;
use crate::mtlx::{Says, Wrote, plain};

/// How bright a white screen is, as OpenPBR counts light.
const NITS: f32 = 1000.0;

/// The bytes of a `.usdz` with this material. The pictures lie in it by the names that `all` has for them. `more`: see
/// [`crate::mtlx::written`].
pub fn written(
    name: &str,
    all: &[Wrote],
    thin: bool,
    more: &[[String; 4]],
    pictures: &[(String, Vec<u8>)],
) -> Result<Vec<u8>> {
    let text = told(name, all, thin, more);
    let layer = usda::parse(&text).context("the material can't be written as USD")?;
    let mut binary = Cursor::new(vec![]);
    usdc::CrateWriter::write(&layer, &mut binary)?;
    let mut package = usdz::ArchiveWriter::new(Cursor::new(vec![]));
    // phones open it only when the first is a binary one
    package.add_layer(&format!("{}.usdc", plain(name)), &binary.into_inner())?;
    for (name, bytes) in pictures {
        package.add_layer(name, bytes)?;
    }
    Ok(package.finish()?.into_inner())
}

fn numbers(all: &[f32]) -> String {
    match all {
        [one] => one.to_string(),
        all => format!("({})", all.iter().map(f32::to_string).collect::<Vec<_>>().join(", ")),
    }
}

fn kind(gives: &str) -> &'static str {
    match gives {
        "color3" => "color3f",
        "vector3" => "float3",
        _ => "float",
    }
}

fn told(name: &str, all: &[Wrote], thin: bool, more: &[[String; 4]]) -> String {
    let plain = plain(name);
    let at = format!("/{plain}/Looks/{plain}");
    let said = name
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\n', '\r'], " ");
    let (mut nodes, mut inputs) = (String::new(), String::new());
    for Wrote { input, gives, of } in all {
        let (gives, kind) = (*gives, kind(gives));
        match of {
            Says::Numbers(all) => {
                let _ = writeln!(inputs, "{kind} inputs:{input} = {}", numbers(all));
            }
            Says::Picture { file, screen, times } => {
                let space = if *screen { "srgb_texture" } else { "raw" };
                let mut last = format!("{input}_image");
                let _ = write!(
                    nodes,
                    "def Shader \"{last}\" {{
uniform token info:id = \"ND_image_{gives}\"
asset inputs:file = @{file}@ (colorSpace = \"{space}\")
float2 inputs:texcoord.connect = <{at}/OpenPBR_st.outputs:out>
{kind} outputs:out
}}
"
                );
                if gives == "vector3" {
                    let _ = write!(
                        nodes,
                        "def Shader \"{input}_map\" {{
uniform token info:id = \"ND_normalmap_float\"
float3 inputs:in.connect = <{at}/{last}.outputs:out>
float3 outputs:out
}}
"
                    );
                    last = format!("{input}_map");
                } else if *times != 1.0 {
                    let by = if gives == "color3" { "color3FA" } else { "float" };
                    let _ = write!(
                        nodes,
                        "def Shader \"{input}_times\" {{
uniform token info:id = \"ND_multiply_{by}\"
{kind} inputs:in1.connect = <{at}/{last}.outputs:out>
float inputs:in2 = {times}
{kind} outputs:out
}}
"
                    );
                    last = format!("{input}_times");
                }
                let _ = writeln!(inputs, "{kind} inputs:{input}.connect = <{at}/{last}.outputs:out>");
            }
        }
    }
    if !nodes.is_empty() {
        nodes += "def Shader \"OpenPBR_st\" {
uniform token info:id = \"ND_texcoord_vector2\"
float2 outputs:out
}
";
    }
    if thin {
        inputs += "bool inputs:geometry_thin_walled = 1\n";
    }
    for [name, gives, value, unit] in more {
        // the scene counts in meters
        let by = match unit.as_str() {
            "nanometer" => 1e-9,
            "micrometer" => 1e-6,
            "millimeter" => 1e-3,
            "centimeter" => 1e-2,
            "inch" => 0.0254,
            "foot" => 0.3048,
            "yard" => 0.9144,
            "kilometer" => 1e3,
            _ => 1.0,
        };
        let value: Option<Vec<f64>> = (value.split(',')).map(|x| x.trim().parse().ok()).collect();
        if let Some(value) = value.filter(|v| v.len() == if gives == "color3" { 3 } else { 1 }) {
            let value: Vec<f32> = value.iter().map(|x| (x * by) as f32).collect();
            let _ = writeln!(inputs, "{} inputs:{name} = {}", kind(gives), numbers(&value));
        }
    }
    let preview = preview(&at, all);
    let ball = ball();
    let many = |all: &[[f32; 3]]| all.iter().map(|p| numbers(p)).collect::<Vec<_>>().join(", ");
    let flat = ball.flat.iter().map(|[u, v]| numbers(&[*u, 1.0 - v]));
    let corners: Vec<String> = ball.corners.iter().map(u32::to_string).collect();
    format!(
        "#usda 1.0
(
defaultPrim = \"{plain}\"
metersPerUnit = 1
upAxis = \"Y\"
)
def Xform \"{plain}\" (kind = \"component\") {{
def Mesh \"Ball\" (prepend apiSchemas = [\"MaterialBindingAPI\"]) {{
float3[] extent = [(-0.5, -0.5, -0.5), (0.5, 0.5, 0.5)]
int[] faceVertexCounts = [{}]
int[] faceVertexIndices = [{}]
point3f[] points = [{}]
normal3f[] normals = [{}] (interpolation = \"vertex\")
texCoord2f[] primvars:st = [{}] (interpolation = \"vertex\")
uniform token subdivisionScheme = \"none\"
rel material:binding = <{at}>
}}
def Scope \"Looks\" {{
def Material \"{plain}\" (
displayName = \"{said}\"
prepend apiSchemas = [\"MaterialXConfigAPI\"]
) {{
string config:mtlx:version = \"1.39\"
token outputs:mtlx:surface.connect = <{at}/OpenPBR.outputs:out>
token outputs:surface.connect = <{at}/Preview.outputs:surface>
def Shader \"OpenPBR\" {{
uniform token info:id = \"ND_open_pbr_surface_surfaceshader\"
{inputs}token outputs:out
}}
{nodes}{preview}}}
}}
}}
",
        vec!["3"; corners.len() / 3].join(", "),
        corners.join(", "),
        many(&ball.places),
        many(&ball.normals),
        flat.collect::<Vec<_>>().join(", "),
    )
}

/// The same as far as the plain surface goes.
fn preview(at: &str, all: &[Wrote]) -> String {
    let of = |name: &str| all.iter().find(|w| w.input == name).map(|w| &w.of);
    let fixed = |name: &str, usual: f32| match of(name) {
        Some(Says::Numbers(all)) => all.first().copied().unwrap_or(usual),
        Some(Says::Picture { times, .. }) => *times,
        None => usual,
    };
    let (mut nodes, mut inputs) = (String::new(), String::new());
    let mut add = |ours: &str, theirs: &str, usual: &[f32], by: f32| {
        let is_color = usual.len() == 3;
        let kind = match (is_color, ours) {
            (true, _) => "color3f",
            (_, "geometry_normal") => "normal3f",
            _ => "float",
        };
        match of(ours) {
            Some(Says::Picture { file, screen, times }) => {
                let (space, by) = (if *screen { "sRGB" } else { "raw" }, by * times);
                let (scale, bias, out, gives) = match ours {
                    "geometry_normal" => ("(2, 2, 2, 1)".to_owned(), "(-1, -1, -1, 0)", "rgb", "float3"),
                    _ if is_color => (format!("({by}, {by}, {by}, 1)"), "(0, 0, 0, 0)", "rgb", "float3"),
                    _ => (format!("({by}, {by}, {by}, 1)"), "(0, 0, 0, 0)", "r", "float"),
                };
                let _ = write!(
                    nodes,
                    "def Shader \"Preview_{theirs}\" {{
uniform token info:id = \"UsdUVTexture\"
asset inputs:file = @{file}@
token inputs:sourceColorSpace = \"{space}\"
float2 inputs:st.connect = <{at}/Preview_st.outputs:result>
token inputs:wrapS = \"repeat\"
token inputs:wrapT = \"repeat\"
float4 inputs:scale = {scale}
float4 inputs:bias = {bias}
{gives} outputs:{out}
}}
"
                );
                let _ = writeln!(
                    inputs,
                    "{kind} inputs:{theirs}.connect = <{at}/Preview_{theirs}.outputs:{out}>"
                );
            }
            Some(Says::Numbers(all)) => {
                let all: Vec<f32> = all.iter().map(|x| x * by).collect();
                let _ = writeln!(inputs, "{kind} inputs:{theirs} = {}", numbers(&all));
            }
            None if ours != "geometry_normal" => {
                let usual: Vec<f32> = usual.iter().map(|x| x * by).collect();
                let _ = writeln!(inputs, "{kind} inputs:{theirs} = {}", numbers(&usual));
            }
            None => {}
        }
    };
    // it knows no glass: what lets light through is seen through instead, and a little of it stays
    let clear = (1.0 - fixed("transmission_weight", 0.0)).clamp(0.1, 1.0);
    let glow = fixed("emission_luminance", 0.0) / NITS;
    add("base_color", "diffuseColor", &[0.8; 3], fixed("base_weight", 1.0));
    add("emission_color", "emissiveColor", &[1.0; 3], glow);
    add("base_metalness", "metallic", &[0.0], 1.0);
    add("specular_roughness", "roughness", &[0.3], 1.0);
    add("coat_weight", "clearcoat", &[0.0], 1.0);
    add("coat_roughness", "clearcoatRoughness", &[0.0], 1.0);
    add("specular_ior", "ior", &[1.5], 1.0);
    add("geometry_opacity", "opacity", &[1.0], clear);
    add("geometry_normal", "normal", &[0.0], 1.0);
    if !nodes.is_empty() {
        nodes += "def Shader \"Preview_st\" {
uniform token info:id = \"UsdPrimvarReader_float2\"
string inputs:varname = \"st\"
float2 outputs:result
}
";
    }
    format!(
        "def Shader \"Preview\" {{
uniform token info:id = \"UsdPreviewSurface\"
{inputs}token outputs:surface
}}
{nodes}"
    )
}

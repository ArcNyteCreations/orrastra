// SPDX-License-Identifier: GPL-3.0-or-later
//! Files of USD with more in them than a sample has.

use std::fmt::Write;

use orrastra_exchange::mtlx::Recipes;
use orrastra_exchange::usd::recipes;

fn is_known(shader: &str) -> bool {
    shader == "UsdPreviewSurface"
}

/// A material whose shader takes in `pictures` of them.
fn material(name: &str, shader: &str, pictures: usize) -> String {
    let mut all = format!(
        "def Material \"{name}\" {{\ntoken outputs:surface.connect = <S.outputs:surface>\n\
         def Shader \"S\" {{\nuniform token info:id = \"{shader}\"\ntoken outputs:surface\n"
    );
    for n in 0..pictures {
        let _ = writeln!(all, "float inputs:p{n}.connect = <../T{n}.outputs:r>");
    }
    all += "}\n";
    for n in 0..pictures {
        let _ = write!(
            all,
            "def Shader \"T{n}\" {{\nuniform token info:id = \"UsdUVTexture\"\n\
             asset inputs:file = @{name}_{n}.png@\nfloat outputs:r\n}}\n"
        );
    }
    all + "}\n"
}

/// Of 3,000 materials 500 were missing, and nothing said so. Files of MaterialX and USD share the limit, and these are quicker to read.
#[test]
fn no_material_is_left_out_without_a_word() {
    let mut all = String::from("<materialx version=\"1.39\">");
    for n in 0..3000 {
        let _ = write!(all, "<standard_surface name=\"S{n}\" type=\"surfaceshader\">");
        for k in 0..7 {
            let _ = write!(all, "<input name=\"p{k}\" type=\"float\" nodename=\"T{n}_{k}\"/>");
        }
        all += "</standard_surface>";
        for k in 0..7 {
            let _ = write!(all, "<image name=\"T{n}_{k}\" type=\"float\"/>");
        }
    }
    let found = Recipes::read(&(all + "</materialx>")).unwrap();
    assert_eq!((found.materials.len(), found.nodes.len()), (3000, 24_000));

    let found = Recipes::read(
        r#"<materialx version="1.39">
            <standard_surface name="S" type="surfaceshader"><input name="base" type="float" nodename="T"/></standard_surface>
            <image name="T" type="float"/>
            <add name="R" type="surfaceshader"><input name="in1" type="surfaceshader" nodename="R"/></add>
            <surfacematerial name="Round" type="material"><input name="surfaceshader" type="surfaceshader" nodename="R"/></surfacematerial>
            <surfacematerial name="Good" type="material"><input name="surfaceshader" type="surfaceshader" nodename="S"/></surfacematerial>
        </materialx>"#,
    )
    .unwrap();
    assert_eq!((found.materials.len(), found.left_out.unwrap().0), (1, 1));

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("round.usda");
    let round = material("Round", "UsdPreviewSurface", 1).replace(
        "asset inputs:file",
        "float inputs:in.connect = <../S.outputs:surface>\nasset inputs:file",
    );
    std::fs::write(
        &file,
        "#usda 1.0\n".to_owned() + &material("Good", "UsdPreviewSurface", 1) + &round,
    )
    .unwrap();
    let found = recipes(&file, is_known).unwrap();
    assert_eq!(found.materials.len(), 1);
    let (many, why) = found.left_out.unwrap();
    assert!(many == 1 && why.contains("circle"), "{many} {why}");
}

/// Each keeps its own text, as a file that can be read by itself, also where it lies in something that is there many times.
#[test]
fn strange_materials_keep_their_own_text() {
    let folder = tempfile::tempdir().unwrap();
    let looks = format!(
        "#usda 1.0\n(defaultPrim = \"Kit\")\ndef \"Kit\" {{\n{}}}\n",
        material("Glint", "Glint", 1)
    );
    std::fs::write(folder.path().join("kit.usda"), looks).unwrap();
    let file = folder.path().join("town.usda");
    let worn = "(instanceable = true\nreferences = @./kit.usda@)";
    let mut all = format!("#usda 1.0\n(metersPerUnit = 0.01)\ndef \"A\" {worn} {{}}\ndef \"B\" {worn} {{}}\n");
    for n in 0..40 {
        all += &material(&format!("M{n}"), "Other", 1);
    }
    std::fs::write(&file, all).unwrap();
    let found = recipes(&file, is_known).unwrap();
    assert_eq!(found.materials.len(), 41); // that of A and B is the same
    for one in &found.materials {
        let alone = folder.path().join("alone.usda");
        std::fs::write(&alone, &*one.text).unwrap();
        let again = recipes(&alone, |_| true).unwrap();
        assert_eq!(
            (&again.materials[0].name, again.materials.len()),
            (&one.name, 1),
            "{}",
            one.text
        );
        let nodes = |r: &Recipes, at: usize| {
            let node = &r.nodes[at];
            (node.kind.clone(), node.inputs.len())
        };
        let (here, there) = (one.surface.unwrap(), again.materials[0].surface.unwrap());
        assert_eq!(nodes(&again, there), nodes(&found, here));
        assert_eq!(again.meters, 0.01);
    }
    let glint = found.materials.iter().find(|m| &*m.name == "Glint").unwrap();
    assert!(glint.text.contains("Glint_0.png"), "{}", glint.text);
}

/// A drive that stands for a server was taken for that server, and a file on it was refused. A link is the same for the reader.
#[cfg(unix)]
#[test]
fn files_are_named_as_the_person_named_the_first() {
    use orrastra_exchange::mtlx::From;
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    std::fs::create_dir_all(at("really/town")).unwrap();
    std::fs::create_dir(at("really/maps")).unwrap();
    std::os::unix::fs::symlink(at("really"), at("drive")).unwrap();
    std::fs::write(at("really/maps/a.png"), "").unwrap();
    let all = "#usda 1.0\n".to_owned() + &material("A", "UsdPreviewSurface", 1);
    std::fs::write(at("really/maps/a.usda"), all.replace("A_0.png", "./a.png")).unwrap();
    std::fs::write(at("drive/town/b.usda"), "#usda 1.0\n(subLayers = [@../maps/a.usda@])\n").unwrap();
    let found = recipes(&at("drive/town/b.usda"), is_known).unwrap();
    let picture = found.nodes.iter().find_map(|n| n.input("file")).unwrap();
    let From::Value(said) = &picture.from else { panic!() };
    assert_eq!(said, at("drive/maps/a.png").to_str().unwrap());
}

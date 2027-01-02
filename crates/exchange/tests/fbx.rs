// SPDX-License-Identifier: GPL-3.0-or-later
//! FBX and OBJ files made here, read back.

use std::path::{Path, PathBuf};

use orrastra_exchange::{Channel, Form, Model, Piece, SeeThrough};

/// A flag 1 m wide and high, half a quad and half a triangle of two materials, on a pole that stands 2 m to the right and goes up by
/// 1 m from second 1 to 2. In centimeters with Y up. A movement of its own pushes a corner of the flag out.
fn flag() -> String {
    let curve = |id: u32, [a, b]: [f64; 2]| {
        format!(
            r#"AnimationCurve: {id}, "AnimCurve::", "" {{
            KeyTime: *2 {{ a: 46186158000,92372316000 }}
            KeyValueFloat: *2 {{ a: {a},{b} }}
            KeyAttrFlags: *1 {{ a: 4 }}
            KeyAttrDataFloat: *4 {{ a: 0,0,0,0 }}
            KeyAttrRefCount: *1 {{ a: 2 }} }}
            "#
        )
    };
    let stack = |id: u32, name: &str| {
        format!(
            r#"AnimationStack: {id}, "AnimStack::{name}", "" {{ Properties70: {{
                P: "LocalStart", "KTime", "Time", "",46186158000
                P: "LocalStop", "KTime", "Time", "",92372316000 }} }}
            AnimationLayer: {}, "AnimLayer::", "" {{ }}
            "#,
            id + 1
        )
    };
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXVersion: 7400 }}
GlobalSettings: {{ Version: 1000
    Properties70: {{
        P: "UpAxis", "int", "Integer", "",1
        P: "UpAxisSign", "int", "Integer", "",1
        P: "FrontAxis", "int", "Integer", "",2
        P: "FrontAxisSign", "int", "Integer", "",1
        P: "CoordAxis", "int", "Integer", "",0
        P: "CoordAxisSign", "int", "Integer", "",1
        P: "UnitScaleFactor", "double", "Number", "",1 }} }}
Objects: {{
    Model: 1, "Model::Pole", "Null" {{ Properties70: {{ P: "Lcl Translation", "Lcl Translation", "", "A",200,0,0 }} }}
    Model: 2, "Model::Flag", "Mesh" {{ Version: 232 }}
    Model: 3, "Model::Spare flag", "Mesh" {{ Properties70: {{ P: "Visibility", "Visibility", "", "A",0 }} }}
    Model: 4, "Model::Eye", "Camera" {{ }}
    NodeAttribute: 5, "NodeAttribute::", "Camera" {{ TypeFlags: "Camera" }}
    Geometry: 10, "Geometry::", "Mesh" {{
        Vertices: *15 {{ a: 0,0,0,100,0,0,100,50,0,0,50,0,0,100,0 }}
        PolygonVertexIndex: *7 {{ a: 0,1,2,-4,3,2,-5 }}
        PreviewDivisionLevels: 1
        Smoothness: 2
        LayerElementUV: 0 {{ Name: "UVMap"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            UV: *14 {{ a: 0,0,1,0,1,0.5,0,0.5,0,0.5,1,0.5,0,1 }} }}
        LayerElementMaterial: 0 {{ Name: ""
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "IndexToDirect"
            Materials: *2 {{ a: 1,0 }} }}
        Layer: 0 {{ Version: 100
            LayerElement: {{ Type: "LayerElementMaterial" TypedIndex: 0 }}
            LayerElement: {{ Type: "LayerElementUV" TypedIndex: 0 }} }} }}
    Geometry: 11, "Geometry::Out", "Shape" {{
        Indexes: *1 {{ a: 4 }}
        Vertices: *3 {{ a: 0,0,50 }} }}
    Deformer: 12, "Deformer::", "BlendShape" {{ }}
    Deformer: 13, "SubDeformer::Out", "BlendShapeChannel" {{ DeformPercent: 0
        FullWeights: *1 {{ a: 100 }} }}
    Material: 20, "Material::Cloth", "" {{ ShadingModel: "phong"
        Properties70: {{ P: "DiffuseColor", "Color", "", "A",0,0,0 }} }}
    Material: 21, "Material::Hem", "" {{ ShadingModel: "phong"
        Properties70: {{
            P: "DiffuseColor", "Color", "", "A",1,0.5,0
            P: "TransparentColor", "Color", "", "A",1,1,1
            P: "TransparencyFactor", "Number", "", "A",0.25 }} }}
    Texture: 30, "Texture::", "" {{
        FileName: "C:\work\flag.png"
        RelativeFilename: "..\..\work\flag.png" }}
    {} {} {} {}
    AnimationCurveNode: 50, "AnimCurveNode::T", "" {{ Properties70: {{ P: "d|X", "Number", "", "A",200
        P: "d|Y", "Number", "", "A",0 }} }}
    AnimationCurveNode: 51, "AnimCurveNode::DeformPercent", "" {{ Properties70: {{ P: "d|DeformPercent", "Number", "", "A",0 }} }}
}}
Connections: {{
    C: "OO",1,0
    C: "OO",2,1
    C: "OO",3,0
    C: "OO",4,0
    C: "OO",5,4
    C: "OO",10,2
    C: "OO",10,3
    C: "OO",12,10
    C: "OO",13,12
    C: "OO",11,13
    C: "OO",20,2
    C: "OO",21,2
    C: "OP",30,20, "DiffuseColor"
    C: "OO",41,40
    C: "OO",43,42
    C: "OO",50,41
    C: "OP",50,1, "Lcl Translation"
    C: "OP",60,50, "d|Y"
    C: "OO",51,43
    C: "OP",51,13, "DeformPercent"
    C: "OP",61,51, "d|DeformPercent"
}}
"#,
        stack(40, "Up"),
        stack(42, "Out"),
        curve(60, [0.0, 100.0]),
        curve(61, [0.0, 100.0]),
    )
}

fn write(folder: &Path, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn pieces(model: &Model, frame: f64) -> Vec<Piece> {
    let mut all = vec![];
    let keep = |piece| {
        all.push(piece);
        Ok(())
    };
    model.read(frame, &model.chosen(""), keep).unwrap();
    all
}

fn near(a: &[[f32; 3]], b: &[[f32; 3]]) {
    let mut pairs = a.as_flattened().iter().zip(b.as_flattened());
    let far = pairs.any(|(a, b)| (a - b).abs() > 1e-5);
    assert!(a.len() == b.len() && !far, "{a:?} is not {b:?}");
}

#[test]
fn an_fbx_stands_upright_in_meters_and_moves() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), "flag.fbx", flag());
    let model = Model::open(&path, 24.0).unwrap();
    assert_eq!(model.frames, [24.0, 48.0]);
    assert_eq!(
        model.left_out,
        ["1 camera", "1 hidden thing", "the subdivision that rounds its faces"]
    );
    let names: Vec<_> = model.things.iter().map(|t| (&*t.name, t.parent, t.moves)).collect();
    assert!(names.contains(&("Pole", None, true)) && names.contains(&("Spare flag", None, true)));

    let [flag] = &pieces(&model, 24.0)[..] else {
        panic!("there is one flag to see")
    };
    let still = [
        [2.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        [3.0, 0.0, 0.5],
        [2.0, 0.0, 0.5],
        [2.0, 0.0, 1.0],
    ];
    near(&flag.points, &still);
    // the faces of one material lie together, and a quad stays one
    let of = |name: &str| model.materials.iter().position(|m| *m.name == *name);
    assert_eq!(flag.materials, [(1, of("Cloth")), (1, of("Hem"))]);
    assert_eq!(
        (&flag.many[..], &flag.corners[..]),
        (&[3, 4][..], &[3, 2, 4, 0, 1, 2, 3][..])
    );
    assert_eq!(flag.uv[..3], [[0.0, 0.5], [1.0, 0.5], [0.0, 1.0]]);
    near(&flag.normals, &[[0.0, -1.0, 0.0]; 7]);

    // both movements count: the pole goes up, the corner comes out
    let flag = &pieces(&model, 36.0)[0];
    near(
        &flag.points,
        &[
            [2.0, 0.0, 0.5],
            [3.0, 0.0, 0.5],
            [3.0, 0.0, 1.0],
            [2.0, 0.0, 1.0],
            [2.0, -0.25, 1.5],
        ],
    );
    // seen from itself, and then put where it stands, it is the same
    let at = flag.thing;
    assert!(model.things[at].bends, "its corner comes out");
    let place = model.places(36.0).unwrap()[at];
    let own = model.read_own(36.0, at, model.things[at].plain, |own| {
        assert!(own.corners == flag.corners && own.points != flag.points);
        let stood = own.points.iter().map(|p| {
            let p = p.map(f64::from);
            place.map(|[x, y, z, far]| (x * p[0] + y * p[1] + z * p[2] + far) as f32)
        });
        near(&stood.collect::<Vec<_>>(), &flag.points);
        Ok(())
    });
    own.unwrap();
    // what it kept in memory can go at any time
    model.let_go();
    assert_eq!(model.held(), 0);
    near(&pieces(&model, 0.0)[0].points, &still);
    let spare = model.chosen("Spare*");
    model
        .read(0.0, &spare, |piece| {
            near(&piece.points[..1], &[[0.0; 3]]);
            Ok(())
        })
        .unwrap();
}

#[test]
fn an_fbx_finds_its_pictures() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), "source/flag.fbx", flag());
    let picture = || {
        let model = Model::open(&path, 24.0).unwrap();
        let of = |name: &str| model.materials.iter().find(|m| *m.name == *name).unwrap();
        // the black beside a picture doesn't count
        assert_eq!(of("Cloth").color, [1.0; 3]);
        assert_eq!((of("Hem").color, of("Hem").opacity), ([1.0, 0.5, 0.0], 0.75));
        assert_eq!(of("Hem").see_through, SeeThrough::Mixed);
        of("Cloth").color_picture.as_ref().unwrap().file.clone()
    };
    // nowhere: it is missed where it is looked for first
    assert_eq!(picture(), folder.path().join("source/flag.png"));
    let beside = write(folder.path(), "textures/flag.png", "");
    assert_eq!(picture(), beside);
    let own = write(folder.path(), "source/flag.fbm/flag.png", "");
    assert_eq!(picture(), own);
}

#[test]
fn an_obj_comes_with_its_faces_lines_and_looks() {
    let folder = tempfile::tempdir().unwrap();
    let text = "mtllib looks.mtl\no Wall\nv 0 0 0\nv 1 0 0\nv 1 2 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
        usemtl Brick\nf -4/1 -3/2 -2/3 -1/4\no Wire\nv 5 0 0\nv 6 0 0\nl 5 6\n";
    let path = write(folder.path(), "wall.obj", text);
    let model = Model::open(&path, 24.0).unwrap();
    assert_eq!(model.left_out, ["its materials, as looks.mtl is missing beside it"]);

    let looks = "newmtl Brick\nKd 0.5 0.25 1\nPr 0.3\nmap_Pr rough.png\nmap_Pm metal.png\nmap_d brick.png\nmap_Kd brick.png\n\
        map_Bump brick_height.png\n";
    let looks = write(folder.path(), "looks.mtl", looks);
    let model = Model::open(&path, 24.0).unwrap();
    assert_eq!((&model.left_out[..], &model.files[1]), (&[][..], &looks));
    let all = pieces(&model, 0.0);
    near(
        &all[0].points[..4],
        &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 2.0], [0.0, 0.0, 2.0]],
    );
    assert_eq!((&all[0].many[..], all[0].uv[2]), (&[4][..], [1.0, 1.0]));
    let wire = &all[1];
    assert_eq!((wire.form, &wire.many[..]), (Form::Curves, &[2][..]));
    near(&wire.points, &[[5.0, 0.0, 0.0], [6.0, 0.0, 0.0]]);
    let brick = &model.materials[0];
    let shown = |of: &Option<orrastra_exchange::Shown>| {
        let of = of.as_ref().unwrap();
        (of.file.file_name().unwrap().to_str().unwrap().to_owned(), of.channel)
    };
    assert_eq!(shown(&brick.rough_picture), ("rough.png".into(), Channel::Red));
    assert_eq!(shown(&brick.metal_picture), ("metal.png".into(), Channel::Red));
    assert_eq!(shown(&brick.opacity_picture), ("brick.png".into(), Channel::Alpha));
    assert_eq!(shown(&brick.height_picture), ("brick_height.png".into(), Channel::All));
    assert!(brick.normal_picture.is_none() && !brick.upside_down);

    // what lies outside the folder is nobody's business
    write(folder.path(), "looks.mtl", "newmtl Secret\n");
    let path = write(folder.path(), "in/wall.obj", text.replace("looks.mtl", "../looks.mtl"));
    let model = Model::open(&path, 24.0).unwrap();
    assert_eq!(model.left_out, ["its materials, as they are outside its folder"]);
    assert!(model.files.len() == 1 && !model.materials.iter().any(|m| *m.name == *"Secret"));
}

#[test]
fn a_broken_file_says_why_and_never_stops_the_program() {
    let folder = tempfile::tempdir().unwrap();
    let says = |name: &str, text: &[u8]| {
        let path = write(folder.path(), name, text);
        let read = Model::open(&path, 24.0).and_then(|model| model.read(30.0, &model.chosen(""), |_| Ok(())));
        read.err().map(|e| format!("{e:#}"))
    };
    assert_eq!(says("a.fbx", b"").unwrap(), "a.fbx can't be read: it is empty");
    assert_eq!(says("a.obj", b"").unwrap(), "a.obj can't be read: it is empty");
    assert_eq!(
        says("a.fbx", &[b'#'; 5000]).unwrap(),
        "a.fbx can't be read: it is damaged"
    );
    let long = flag().replace(
        "LocalStop\", \"KTime\", \"Time\", \"\",92372316000",
        "LocalStop\", \"KTime\", \"Time\", \"\",923723160000000000",
    );
    assert!(
        says("a.fbx", long.as_bytes())
            .unwrap()
            .contains("at most 100000 can be read")
    );

    let whole = flag().into_bytes();
    for cut in (0..whole.len()).step_by(61) {
        says("a.fbx", &whole[..cut]);
    }
    for (i, with) in (0..whole.len()).step_by(7).zip(b"9-,:{}\" \xff\0".iter().cycle()) {
        let mut text = whole.clone();
        text[i] = *with;
        says("a.fbx", &text);
    }
    for text in [
        "f 1 2 3\n",
        "v 0 0 0\nf 1 2 -9 99999999999\n",
        "v nan inf 1e999\nf 1 1 1\n",
        "v 0 0 0\nl 1 7\np 9\n",
    ] {
        says("a.obj", text.as_bytes());
    }
}

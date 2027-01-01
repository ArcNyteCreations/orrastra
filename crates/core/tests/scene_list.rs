// SPDX-License-Identifier: GPL-3.0-or-later
//! Collections, what they hide, and the rows of the scene list.

use std::time::{Duration, Instant};

use orrastra_core::{Args, Edit, Filter, Outliner, Row, RowKind, Sort, State, change, command, hidden_by};
use orrastra_scene::{Collection, Name, Object, Scene, V3, Value};

fn args<const N: usize>(all: [(&str, &str); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v.into())).collect()
}

fn go<const N: usize>(edit: &mut Edit, id: &str, all: [(&str, &str); N]) {
    let args = command(id).unwrap_or_else(|| panic!("no {id}")).ready(&args(all));
    change(edit, id, &args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
}

fn refused<const N: usize>(edit: &mut Edit, id: &str, all: [(&str, &str); N]) -> String {
    let args = command(id).unwrap().ready(&args(all));
    let before = edit.state.clone();
    let why = change(edit, id, &args).expect_err(id).to_string();
    edit.state = before;
    why
}

fn read(scene: &Scene, filter: &Filter) -> Outliner {
    let state = State {
        scene: scene.clone(),
        ..State::default()
    };
    Outliner::read(&state, &Outliner::default(), filter, || Ok(())).unwrap()
}

/// The rows as a person sees them: `..Cube` is two steps in.
fn rows(scene: &Scene, filter: &Filter) -> Vec<String> {
    let name = |r: &Row| match r.kind {
        RowKind::Scene => "Scene".into(),
        RowKind::Collection => format!("[{}]", scene.collections().get(&r.id).unwrap().label().unwrap_or(&r.id)),
        _ => scene.label(&r.id).to_string(),
    };
    let all = read(scene, filter);
    let all = all.rows.iter().map(|r| ".".repeat(r.depth as usize) + &name(r));
    all.collect()
}

fn list(edit: &Edit) -> Vec<String> {
    rows(&edit.state.scene, &Filter::default())
}

/// [Hall] with a Cube and [Shelf] in it, which has a Sphere; a Cone in the scene itself.
fn hall() -> Edit {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "new_collection", [("label", "Hall")]);
    go(&mut edit, "add_cube", []);
    go(&mut edit, "new_collection", [("label", "Shelf")]);
    go(&mut edit, "add_sphere", []);
    go(&mut edit, "pick_collections", [("collections", "")]);
    go(&mut edit, "add_cone", []);
    edit
}

fn seen(edit: &Edit, label: &str) -> bool {
    let scene = &edit.state.scene;
    let id = scene.called(label).next().unwrap();
    scene.shows(scene.objects().get(id).unwrap(), "view")
}

#[test]
fn what_is_new_goes_into_the_active_collection_and_can_be_moved() {
    let mut edit = hall();
    let first = ["Scene", ".[Hall]", "..[Shelf]", "...Sphere", "..Cube", ".Cone"];
    assert_eq!(list(&edit), first);
    let places = |edit: &Edit| -> Vec<V3> {
        let scene = &edit.state.scene;
        scene
            .objects()
            .iter()
            .map(|(id, _)| {
                orrastra_nodes::places(scene, orrastra_nodes::Time::first(scene))
                    .world(id)
                    .unwrap()
                    .at
            })
            .collect()
    };
    let before = places(&edit);
    // in two at once, then out of one of them
    go(
        &mut edit,
        "link_to_collection",
        [("objects", "Cone"), ("collection", "Shelf")],
    );
    go(
        &mut edit,
        "link_to_collection",
        [("objects", "Cone"), ("collection", "Hall")],
    );
    let both = [
        "Scene",
        ".[Hall]",
        "..[Shelf]",
        "...Cone",
        "...Sphere",
        "..Cone",
        "..Cube",
    ];
    assert_eq!(list(&edit), both);
    let all = read(&edit.state.scene, &Filter::default());
    assert_eq!(all.of, 3, "one object in two collections is still one");
    let move_it = [("objects", "Cone"), ("collection", "Shelf"), ("from", "Hall")];
    go(&mut edit, "move_to_collection", move_it);
    // a collection goes along with all in it
    let out = [("collections", "Shelf"), ("inside", ""), ("above", "Hall")];
    go(&mut edit, "move_collections", out);
    let moved = ["Scene", ".[Shelf]", "..Cone", "..Sphere", ".[Hall]", "..Cube"];
    assert_eq!(list(&edit), moved);
    go(
        &mut edit,
        "move_collections",
        [("collections", "Hall"), ("inside", "Shelf")],
    );
    let why = refused(
        &mut edit,
        "move_collections",
        [("collections", "Shelf"), ("inside", "Hall")],
    );
    assert_eq!(why, "Shelf can't go into Hall, which is in it already");
    assert_eq!(places(&edit), before, "collections move nothing");
}

#[test]
fn deleting_a_collection_keeps_what_is_in_it() {
    let mut edit = hall();
    go(&mut edit, "delete_collection", [("collections", "Hall")]);
    assert_eq!(list(&edit), ["Scene", ".[Shelf]", "..Sphere", ".Cone", ".Cube"]);
    // with all in it: but not what is elsewhere too
    let mut edit = hall();
    go(&mut edit, "group", [("objects", "Sphere"), ("label", "Round")]);
    go(&mut edit, "delete_collection_hierarchy", [("collections", "Hall")]);
    assert_eq!(list(&edit), ["Scene", ".[Round]", "..Sphere", ".Cone"]);
    // excluded is not locked
    let mut edit = hall();
    let off = [("objects", ""), ("collections", "Hall"), ("switch", "include")];
    go(&mut edit, "set_switch", off);
    go(&mut edit, "delete_collection_hierarchy", [("collections", "Hall")]);
    assert_eq!(list(&edit), ["Scene", ".Cone"]);
}

/// It is what the switches are for: one place to turn a hundred things off, and all of it as it was afterwards.
#[test]
fn what_hides_an_object_is_said_and_isolating_twice_changes_nothing() {
    let mut edit = hall();
    let why = |edit: &Edit, label: &str| -> Vec<String> {
        let id = edit.state.scene.called(label).next().unwrap();
        hidden_by(&edit.state.scene, orrastra_nodes::Time::first(&edit.state.scene), id)
            .iter()
            .map(|h| h.to_string())
            .collect()
    };
    assert!(why(&edit, "Sphere").is_empty());
    let off = [("objects", ""), ("collections", "Hall"), ("switch", "viewport")];
    go(&mut edit, "set_switch", off);
    go(&mut edit, "hide", [("objects", "Sphere")]);
    assert_eq!(
        why(&edit, "Sphere"),
        ["It is hidden", "Its collection Hall is disabled in viewports"]
    );
    go(&mut edit, "show_all", []);
    assert!(!seen(&edit, "Sphere"), "what is disabled stays so with Alt+H");
    let on = Args::from_iter([
        ("collections".into(), "Hall".into()),
        ("switch".into(), "viewport".into()),
        ("on".into(), true.into()),
    ]);
    change(&mut edit, "set_switch", &command("set_switch").unwrap().ready(&on)).unwrap();
    assert!(seen(&edit, "Sphere"));

    // one that was hidden before is so again afterwards
    go(&mut edit, "group", [("objects", "Cone"), ("label", "Pit")]);
    go(&mut edit, "group", [("objects", "Cone"), ("label", "Attic")]);
    go(
        &mut edit,
        "set_switch",
        [("objects", ""), ("collections", "Attic"), ("switch", "view")],
    );
    let as_it_was = |edit: &Edit| -> Vec<bool> {
        let all = edit.state.scene.collections().in_order();
        all.iter().map(|(_, c)| c.is("view")).collect()
    };
    let before = as_it_was(&edit);
    go(&mut edit, "isolate_collection", [("collection", "Shelf")]);
    assert!(seen(&edit, "Sphere") && !seen(&edit, "Cone"));
    go(&mut edit, "isolate_collection", [("collection", "Shelf")]);
    assert_eq!(as_it_was(&edit), before);
    // also when something new came in between
    go(&mut edit, "isolate_collection", [("collection", "Shelf")]);
    go(&mut edit, "new_collection", [("label", "Shed"), ("inside", "")]);
    go(&mut edit, "isolate_collection", [("collection", "Shelf")]);
    go(&mut edit, "isolate_collection", [("collection", "Shelf")]);
    assert_eq!(as_it_was(&edit), [before, vec![true]].concat());
}

#[test]
fn the_order_and_the_switches_are_kept_in_the_file() {
    let mut edit = hall();
    let by_hand = Filter {
        sort: Sort::ByHand,
        ..Filter::default()
    };
    for shape in ["add_cube", "add_cylinder", "add_torus"] {
        go(&mut edit, shape, []);
    }
    go(
        &mut edit,
        "order_objects",
        [("objects", "Torus,Cylinder"), ("before", "Cone")],
    );
    go(
        &mut edit,
        "color_collections",
        [("collections", "Shelf"), ("color", "Blue")],
    );
    let last = [".Cylinder", ".Torus", ".Cone", ".Cube.001"];
    assert_eq!(rows(&edit.state.scene, &by_hand)[5..], last);
    let path = std::env::temp_dir().join(format!("orrastra-list-{}.orrastra", std::process::id()));
    orrastra_scene::save(&edit.state.scene, &path, Default::default()).unwrap();
    let back = orrastra_scene::open(&path, |_| Ok(())).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(rows(&back, &by_hand), rows(&edit.state.scene, &by_hand));
    let shelf = |s: &Scene| -> Vec<Option<Name>> {
        let all = s.collections().in_order();
        all.iter().map(|(_, c)| c.color().cloned()).collect()
    };
    assert_eq!(shelf(&back), [None, Some("Blue".into())]);
}

/// A search shows where a thing is: what it is in stays, though it doesn't fit.
#[test]
fn a_search_finds_rows_and_shows_what_they_are_in() {
    let mut edit = hall();
    go(&mut edit, "parent", [("objects", "Cube"), ("to", "Cone")]);
    let find = |query: &str| Filter {
        query: query.into(),
        ..Filter::default()
    };
    let scene = &edit.state.scene;
    assert_eq!(
        rows(scene, &find("SPH")),
        ["Scene", ".[Hall]", "..[Shelf]", "...Sphere"]
    );
    let all = read(scene, &find("sph"));
    assert_eq!((all.fits, all.of), (1, 3));
    let fits: Vec<bool> = all.rows.iter().map(|r| r.fits).collect();
    assert_eq!(fits, [false, false, false, true]);
    let exact = Filter {
        exact: true,
        case: true,
        ..find("cube")
    };
    assert_eq!(rows(scene, &exact), ["Scene"]);
}

/// Lights are objects like all others, in collections and under parents, and can be looked for apart.
#[test]
fn lights_can_be_looked_for_apart() {
    let mut edit = hall();
    go(&mut edit, "pick_collections", [("collections", "Shelf")]);
    go(&mut edit, "add_point_light", []);
    let only = |kind| Filter {
        kinds: vec![kind],
        ..Filter::default()
    };
    let scene = &edit.state.scene;
    let lit = ["Scene", ".[Hall]", "..[Shelf]", "...Point"];
    assert_eq!(rows(scene, &only(RowKind::Light)), lit);
    let shapes = ["Scene", ".[Hall]", "..[Shelf]", "...Sphere", "..Cube", ".Cone"];
    assert_eq!(rows(scene, &only(RowKind::Object)), shapes);
}

/// Nothing in a file may be out of sight, also when something wrote it wrongly.
#[test]
fn a_circle_in_a_file_hides_nothing() {
    let mut scene = Scene::default();
    for (id, inside) in [("a", "b"), ("b", "a"), ("lost", "gone")] {
        let mut one = Collection::new(id);
        one.set("parent", inside.into());
        scene.set_collection(id, Some(one));
    }
    for (id, parent, inside) in [("x", "y", "a"), ("y", "x", "a"), ("z", "gone", "gone")] {
        let mut object = Object::new(id, None);
        object.set("parent", parent.into());
        object.set("collections", Value::List([inside.into()].into()));
        scene.set_object(id, object);
    }
    let filter = Filter {
        opened: std::sync::Arc::new(["x", "y", "z"].map(Name::from).into()),
        ..Filter::default()
    };
    let rows = rows(&scene, &filter);
    for one in ["[a]", "[b]", "[lost]", "x", "y", "z"] {
        let many = rows.iter().filter(|r| r.trim_start_matches('.') == one).count();
        assert_eq!(many, 1, "{one} in {rows:?}");
    }
}

/// The rows of a scene far bigger than any we have are there before anyone waits for them.
#[test]
fn the_rows_of_a_huge_scene_come_quickly() {
    let mut scene = Scene::default();
    for i in 0..1_000 {
        let mut one = Collection::new(&format!("Shelf {i}"));
        if i % 10 > 0 {
            one.set("parent", format!("set{}", i - i % 10).as_str().into());
        }
        scene.set_collection(&format!("set{i}"), Some(one));
    }
    for i in 0..100_000 {
        let mut object = Object::new(&format!("Part {i}"), None);
        object.set(
            "collections",
            Value::List([format!("set{}", i % 1_000).as_str().into()].into()),
        );
        scene.set_object(&format!("part{i}"), object);
    }
    let mut state = State {
        scene,
        ..State::default()
    };
    let slow = if cfg!(debug_assertions) { 10 } else { 1 };
    let quick = |old: &Outliner, state: &State, filter: &Filter, most: u64, what: &str| {
        let took = |_| {
            let began = Instant::now();
            let new = Outliner::read(state, old, filter, || Ok(())).unwrap();
            (began.elapsed(), new)
        };
        let (best, new) = (0..3).map(took).min_by_key(|t| t.0).unwrap();
        assert!(best < Duration::from_millis(most * slow), "{what} took {best:?}");
        new
    };
    let filter = Filter::default();
    let all = quick(&Outliner::default(), &state, &filter, 400, "all of it");
    assert_eq!(all.rows.len(), 101_001);
    let search = Filter {
        query: "part 777".into(),
        ..Filter::default()
    };
    let found = quick(&all, &state, &search, 100, "a search");
    assert_eq!(found.fits, 111);
    // while something is dragged the list has to come along with every picture
    let mut object = Object::clone(state.scene.objects().get("part5").unwrap());
    object.set("location", [1.0, 2.0, 3.0].into());
    let by_hand = Filter {
        sort: Sort::ByHand,
        ..Filter::default()
    };
    let in_order = quick(&all, &state, &by_hand, 400, "another order");
    state.scene.set_object("part5", object);
    quick(&all, &state, &filter, 60, "a move");
    quick(&in_order, &state, &by_hand, 60, "a move in a list sorted by hand");
    let last: Name = "part99999".into();
    state.scene.order_objects(&[last], Some("part0"));
    let new = quick(&in_order, &state, &by_hand, 400, "a new order");
    let first = |list: &Outliner| {
        list.rows
            .iter()
            .find(|r| r.kind.is_object() && *r.inside == *"set999")
            .unwrap()
            .id
            .clone()
    };
    assert_eq!(
        [first(&in_order), first(&new)],
        ["part999".into(), Name::from("part99999")]
    );
    // the 3D view asks this for every object, whenever anything changed
    let began = Instant::now();
    let shown = state.scene.all_shown("view");
    let many = state.scene.objects().iter().filter(|(_, o)| shown(o)).count();
    assert_eq!(many, 100_000);
    let took = began.elapsed();
    assert!(took < Duration::from_millis(60 * slow), "what is shown took {took:?}");
}

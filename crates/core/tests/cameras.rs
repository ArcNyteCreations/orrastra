// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera commands as a script uses them, against what the old app answered (`tests/old-app/cameras.py`).

use std::time::{Duration, Instant};

use orrastra_core::{Desk, LineKind};
use orrastra_scene::Value;

/// Runs a script to its end. It must say only "fine".
fn fine(code: &str) {
    let desk = Desk::open(|| {});
    let code = format!("{code}\nprint('fine')");
    desk.run("run_script", [("code", code.as_str().into()), ("name", "Test".into())]);
    let began = Instant::now();
    while desk.behind() || desk.python().running().is_some() {
        assert!(began.elapsed() < Duration::from_secs(60), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
    }
    let (log, _) = desk.python().log();
    let from = log.iter().rposition(|l| l.kind == LineKind::Begin).map_or(0, |i| i + 1);
    let said = log[from..].iter().filter(|l| l.kind != LineKind::Note);
    let said: Vec<&str> = said.map(|l| &*l.text).collect();
    assert_eq!(said.join("\n").trim_end(), "fine");
    desk.close();
}

const CRATE: &str = "
def near(a, b, off=1e-6):
    if isinstance(a, dict):
        return set(a) == set(b) and all(near(a[k], b[k], off) for k in a)
    if isinstance(a, (list, tuple)):
        return len(a) == len(b) and all(near(x, y, off) for x, y in zip(a, b))
    if isinstance(a, (int, float)) and not isinstance(a, bool):
        return abs(a - b) < off * max(1, abs(b))
    return a == b

def told(frame):
    got = app.list_cameras(frame=frame)
    names = {c['camera']: c['name'] for c in got['cameras']}
    at = {c['name']: {'size': c['size'], 'at': c.get('at', c.get('error'))} for c in got['cameras']}
    return {'in_use': names.get(got['in_use'], ''), 'cuts': got['cuts'], 'cameras': at}

crate = app.add_cube()
app.rename(objects=[crate], label='crate')
app.set_node_param(node=crate, param='size', value=[1.0, 0.5, 1.5])
app.set_object_param(object=crate, param='location', value=[1.5, 2.25, 0.75])
";

#[test]
fn the_commands_do_what_they_did() {
    let text = std::fs::read_to_string("../../tests/old-app/answers/cameras.jsonl").unwrap();
    let lines: Vec<&str> = text.lines().filter(|line| line.starts_with("{\"steps\"")).collect();
    assert_eq!(lines.len(), 6);
    std::thread::scope(|all| {
        for line in lines {
            all.spawn(move || {
                let line = Value::from(line).write_short();
                fine(&format!(
                    "{CRATE}
import json
line = json.loads({line})
for (command, inputs), then in zip(line['steps'], line['then']):
    if 'target' in inputs:
        inputs['aim'] = inputs.pop('target')
    getattr(app, command)(**inputs)
    for frame, theirs in then.items():
        ours = told(int(frame))
        for name in {{'Camera', 'Close 2'}} & set(ours['cameras']):
            # placed round a box: theirs was measured on a grid, a little too large
            a, b = (all['cameras'][name]['at'] for all in (ours, theirs))
            assert near(a.pop('eye'), b.pop('eye'), 0.08) and near(a.pop('up'), b.pop('up'), 0.01), (a, b)
        assert near(ours, theirs), (command, inputs, frame, ours, theirs)"
                ));
            });
        }
    });
}

/// It hangs on something that is moved and turned, and is still put where it is told to stand.
#[test]
fn a_camera_goes_where_it_is_told() {
    fine(&format!(
        "{CRATE}
camera = app.create_camera(name='Side', shot='orbit', object='crate')
app.set_object_param(object=crate, param='rotation', value=[0, 0, 50])
app.parent(objects=[camera], to=crate)
app.move(objects=[crate], by=[3, 1, 0])
app.aim_camera(camera='Side', eye=[0, -6, 2], aim=[1, 2, 3], fov=40)
at = told(0)['cameras']['Side']['at']
assert near(at['eye'], [0, -6, 2]) and near(at['fov'], 40, 1e-4), at
world = app.get_objects(names=[camera])[camera]
row = [world['world'][i] for i in range(12)]
o = world['origin']
stands = [sum(row[4 * r + k] * o[k] for k in range(3)) + row[4 * r + 3] for r in range(3)]
assert near(stands, [0, -6, 2]), (stands, world)

app.focus_camera(camera='Side', on='crate', fstop=2)
app.rename(objects=[crate], label='box')
assert 'error' not in app.list_cameras()['cameras'][0]
app.focus_camera(camera='Side', on='2.5')
assert told(0)['cameras']['Side']['at']['lens']['focus'] == 2.5
app.create_camera(name='Other', use=False)
app.cut_to_camera(camera='Other', frame=12)
assert (told(11)['in_use'], told(12)['in_use']) == ('Side', 'Other')
app.remove_cut(frame=20)
assert told(12)['in_use'] == 'Side'
app.set_view_settings(settings={{'thirds': True, 'crop': '2.39'}})
seen = app.get_view_settings()
assert seen['thirds'] and seen['crop'] == '2.39' and seen['fill'] == 0.88
for wrong in [lambda: app.set_view_settings(settings={{'thirds': 3}}), lambda: app.aim_camera(camera='Sid'), lambda: app.focus_camera(camera='Side', on='nobody')]:
    try:
        wrong()
    except Exception:
        continue
    raise AssertionError('it takes anything')
for name in ['Wide', 'Near']:
    app.save_view(name=name, view={{'target': [1, 2, 3], 'distance': 4, 'yaw': 0.5, 'pitch': 0.25}})
app.rename_view(name='Wide', label='Far')
app.remove_view(name='Near')
(view,) = app.list_views()
assert view['name'] == 'Far' and near([view[k] for k in ('target', 'distance', 'yaw', 'pitch')], [[1, 2, 3], 4, 0.5, 0.25]), view
app.delete(objects=[camera])
assert [c['name'] for c in app.list_cameras()['cameras']] == ['Other']"
    ));
}

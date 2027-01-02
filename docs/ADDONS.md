# Scripts and add-ons

For people who write them. What each tool takes is in the app: *Tool Help* in the Python panel, or `print(app.help("move"))`.

## Scripts

`app` has every tool by name: `app.add_cube()`, `app.move(objects=cube, by=[1, 0, 0])`.

- Lengths are in meters, angles in degrees, times in seconds, whatever the window shows.
- What makes something returns its id. An id stays, whatever the thing is renamed to. Where an object is asked for, its label does too.
- A tool works on the scene as it is at the frame that is shown, and where something has keys it changes the key there. `frame=12` with any tool takes another
  frame: `app.insert_key(objects=cube, frame=12)`. `app.get_frame()` says which is shown.
- All of a script is one step to undo. When it fails or is stopped, the scene is as it was. Files it wrote stay.
- `app.get_data(node=..., attribute="P")` gives a whole column at once, to read, as a `memoryview`. `numpy.asarray` of it copies nothing.
  A shape that lacks a step, because that one can't be done, is refused with the reason: what you make of it would pass for whole.
- `app.progress(done, total, "text")` shows how far it is. `app.version()` says which tools there are.
- A script in the folder `startup` of your Orrastra folder runs at each start. *Keep Script in Scene* puts one into the scene; where it runs by itself, the
  person who opens the scene is asked first, and asked again when the script has changed.

Without a window: `orrastra-run scene.orrastra --python job.py --save -- words for the script`. The exit code is 0 only when all went well.
`orrastra --safe` starts with all add-ons and start scripts off, `--offline` keeps add-ons from going online.

## An add-on

A folder, or a zip of one, with `addon.json` and `main.py`. *Script > Install Add-on* takes it. Packages it needs go in its folder `packages`.

```json
{
  "id": "tiles",
  "name": "Tiles",
  "version": "1.0",
  "help": "Lays tiles in rows",
  "licence": "MIT",
  "orrastra": {"from": "0.0.1", "until": "2"},
  "uses": ["files"],
  "settings": {"many": {"label": "Many", "integer": true, "min": 1, "max": 50, "default": 3, "help": "Tiles in a row"}},
  "commands": [{"id": "row", "name": "Row of Tiles", "help": "Lay a row", "menu": "Add", "keys": ["Ctrl+Alt+T"],
                "inputs": {"gap": {"label": "Gap", "unit": "m", "min": 0, "default": 0.1}}}],
  "panels": [{"name": "Tiles", "rows": [{"text": "Tiles side by side"}, {"setting": "many"}, {"command": "row"}]}],
  "on": ["opened"]
}
```

```python
def row(app, gap):
    for i in range(app.settings["many"]):
        app.move(objects=app.add_cube(), by=[i * (1 + gap), 0, 0])
    app.set_data("rows", app.data("rows", 0) + 1)  # kept in the scene, for this add-on

def opened(app):
    print("A scene was opened")
```

- **Tools** are in menus, search and scripts like ours, here as `app.tiles_row(gap=0.2)`. Each use is one step to undo.
- **Settings and inputs** are written like those of nodes: `label`, `help`, `unit`, `default`, `min`, `max`, `integer`, `toggle`, `text`, `choices`, `vector`.
- **`uses`** is shown before it is installed: `files` (outside its own folder), `internet`, `programs`. What it doesn't name is refused. That finds mistakes; it is no wall
  against somebody who means harm, so people install what they trust. Going online also needs the person's one switch.
- **`on`** can have `start`, `opened` and `saved`. The function has the same name.
- **`app.set_data(name, value, object=None)`** keeps something in the scene. It stays there when someone without the add-on opens and saves it.
- A key that something else has is not taken; the add-ons panel says so.
- Each add-on runs in a Python of its own. A crash or an endless loop in one stops nothing else.

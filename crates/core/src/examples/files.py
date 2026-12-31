# Makes a scene for each color of a list, and saves each beside this scene. Files that are written stay, whatever happens.
import tempfile
from pathlib import Path

folder = Path(tempfile.mkdtemp())
for name in ["red", "green", "blue"]:
    app.new_scene()
    cube = app.add_cube()
    app.rename(objects=cube, label=name)
    app.set_custom(object=cube, name="color", value=name)
    app.save_scene(path=str(folder / f"{name}.orrastra"))
print("saved in", folder)

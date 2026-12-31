# Lists the objects with where they are, and those that share a shape.
from collections import Counter

objects = app.get_objects()
shapes = Counter(o.get("node") for o in objects.values())
for id, o in objects.items():
    x, y, z = o["location"]
    also = shapes[o.get("node")] - 1
    print(f"{o['label']:<24} {x:9.3f} {y:9.3f} {z:9.3f}", f"shares its shape with {also}" if also else "")
print(len(objects), "objects")

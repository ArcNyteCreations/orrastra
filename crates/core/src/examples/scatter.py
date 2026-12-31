# Copies what is picked, each to a place and a turn of its own. The same seed gives the same places.
import random

seed, many, wide = 1, 20, 10.0
random.seed(seed)
picked = app.get_picked() or [app.add_cube()]
for i in range(many):
    copy = app.duplicate_linked(objects=random.choice(picked))
    app.move(objects=copy, by=[random.uniform(-wide, wide), random.uniform(-wide, wide), 0])
    app.rotate(objects=copy, by=[0, 0, random.uniform(0, 360)])  # in degrees

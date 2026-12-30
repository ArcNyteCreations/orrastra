# Puts a row of cubes beside each other. All of it is one step to undo.
many = 5
for i in range(many):
    cube = app.add_cube()
    app.move(objects=cube, by=[i * 1.5, 0, 0])  # in meters
    app.rename(objects=cube, label=f"Row {i + 1}")
    app.progress(i + 1, many)

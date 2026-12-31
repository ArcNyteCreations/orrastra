# Reads all points of a shape at once. numpy is quicker for big ones: numpy.asarray(points) copies nothing.
grid = app.add_node(type="grid")
points = app.get_data(node=grid, attribute="P")
print(points.shape[0], "points")
for axis, name in enumerate("XYZ"):
    all = [points[i, axis] for i in range(points.shape[0])]
    print(name, "from", min(all), "to", max(all))
print(app.list_data(node=grid))

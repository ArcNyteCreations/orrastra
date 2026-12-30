#version 440
// Boxes with round corners, and wires, for the node editor. Each is a little wider than it is, so its edge can be soft.
layout(location = 0) in vec2 at;
layout(location = 1) in vec2 local;  // from the middle of the box; of a wire: which side, -1 or 1
layout(location = 2) in vec2 side;   // half the box; of a wire: the way across it
layout(location = 3) in vec2 shape;  // how round, and how wide its border is or how soft its shadow; of a wire: -1, its width
layout(location = 4) in vec4 color;
layout(location = 5) in vec4 edge;

layout(location = 0) out vec2 v_local;
layout(location = 1) flat out vec2 v_half;
layout(location = 2) flat out vec2 v_shape;
layout(location = 3) flat out vec4 v_color;
layout(location = 4) flat out vec4 v_edge;

layout(std140, binding = 0) uniform buf {
    mat4 matrix;
    float opacity;
    float scale;  // pixels to one unit
};

void main() {
    float pixel = 1.0 / scale;
    vec2 place = at;
    if (shape.x < 0.0) {
        float half_wide = max(shape.y * 0.5, 0.6 * pixel);
        place += side * local.x * (half_wide + pixel);
        v_local = vec2(local.x * (half_wide + pixel), half_wide);
    } else {
        vec2 out_ = sign(local) * pixel;
        place += out_;
        v_local = local + out_;
    }
    v_half = side;
    v_shape = shape;
    v_color = color;
    v_edge = edge;
    gl_Position = matrix * vec4(place, 0.0, 1.0);
}

#version 440
layout(location = 0) in vec2 v_local;
layout(location = 1) flat in vec2 v_half;
layout(location = 2) flat in vec2 v_shape;
layout(location = 3) flat in vec4 v_color;
layout(location = 4) flat in vec4 v_edge;
layout(location = 0) out vec4 result;

layout(std140, binding = 0) uniform buf {
    mat4 matrix;
    float opacity;
    float scale;
};

void main() {
    vec4 color = v_color;
    float cover;
    if (v_shape.x < 0.0) {
        cover = clamp((v_local.y - abs(v_local.x)) * scale + 0.5, 0.0, 1.0);
    } else {
        vec2 q = abs(v_local) - v_half + v_shape.x;
        float far = min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - v_shape.x;  // from the edge, in units
        if (v_shape.y < 0.0) {  // a shadow
            float t = clamp(-far / -v_shape.y, 0.0, 1.0);
            cover = t * t;
        } else {
            cover = clamp(0.5 - far * scale, 0.0, 1.0);
            // a box thinner than a pixel covers only its share of it
            cover *= min(min(v_half.x, v_half.y) * 2.0 * scale, 1.0);
            if (v_shape.y > 0.0)
                color = mix(color, v_edge, clamp(0.5 + (far + v_shape.y) * scale, 0.0, 1.0));
        }
    }
    float alpha = color.a * cover * opacity;
    result = vec4(color.rgb * alpha, alpha);
}

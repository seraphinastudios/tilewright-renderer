// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Lines along the edge of a quad's art: see tilewright_scene::EdgeLine. This
// follows shader.wgsl in a module of its own, which only quads with a line use,
// so that no other quad pays for it.
//
// The line's colour and step are in the glow's colour and radius, its inner colour
// in the quad's and its share of light in the greyscale.

// Must match the constant of the same name beside line_rgba8.
const NUDGE: f32 = 0.015625;
// The ways to look for the edge, in steps: four for the first line, then eight for
// the inner one. Must match FIRST and INNER beside line_rgba8.
const LINE_WAYS = array<vec2<f32>, 12>(
    vec2<f32>(1.0, 0.0),
    vec2<f32>(-1.0, 0.0),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(0.0, -1.0),
    vec2<f32>(2.0, 0.0),
    vec2<f32>(-2.0, 0.0),
    vec2<f32>(0.0, 2.0),
    vec2<f32>(0.0, -2.0),
    vec2<f32>(1.0, 1.0),
    vec2<f32>(-1.0, 1.0),
    vec2<f32>(1.0, -1.0),
    vec2<f32>(-1.0, -1.0),
);

fn art_beside(input: VertexOutput, uv: vec2<f32>, steps: vec2<f32>) -> bool {
    let way = steps * input.glow_radius + vec2<f32>(NUDGE) / input.frame.zw;
    return sample_inside(uv + way, input.frame).a >= 128.0;
}

// Matches line_rgba8. Between the lines it draws nothing, but does not drop the
// pixel, which so gets its mark.
fn edge_line(input: VertexOutput, light: vec3<f32>) -> vec4<f32> {
    let uv = pixel_uv(input);
    if (sample_inside(uv, input.frame).a < 128.0) {
        discard;
    }
    var color = vec4<f32>(0.0);
    let ways = select(4u, 12u, input.color.a > 0.0);
    for (var index = 0u; index < ways; index = index + 1u) {
        let steps = LINE_WAYS[index];
        if (!art_beside(input, uv, steps)) {
            if (!art_beside(input, uv, steps + sign(steps) * 2.0)) {
                color = select(input.color, input.glow_color, index < 4u);
                break;
            }
        }
    }
    let lit = color.rgb * (vec3<f32>(1.0) + (light - vec3<f32>(1.0)) * input.grayscale);
    return bytes(vec4<f32>(lit, color.a) * 255.0) / 255.0;
}

@fragment
fn fragment_line(input: VertexOutput) -> @location(0) vec4<f32> {
    return edge_line(input, vec3<f32>(1.0));
}

@fragment
fn fragment_lit_line(input: LitVertexOutput) -> @location(0) vec4<f32> {
    var plain: VertexOutput;
    plain.position = input.position;
    plain.color = input.color;
    plain.uv = input.uv;
    plain.grayscale = input.grayscale;
    plain.glow_color = input.glow_color;
    plain.glow_radius = input.glow_radius;
    plain.flags = input.flags;
    plain.frame = input.frame;
    plain.screen_rect = input.screen_rect;
    plain.uv_rect = input.uv_rect;
    plain.shade = input.shade;
    return edge_line(plain, light_at_point(input.light_at, input.light_tiles, input.light_layer).rgb);
}

// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Quads with a relief map. This follows shader.wgsl in one module. A light
// field is always bound; quads without light name none of its layers.

// Must match tilewright_render_resources::PLACE_STEPS, SHARE_STEPS and the
// square of SHORT_PLACE.
const WAY_STEPS = vec4<f32>(4095.0, 4095.0, 4095.0, 16383.0);
const SHORT_PLACE_SQUARED: f32 = 0.00390625;

struct ReliefVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    // The texture coordinate and the corner's shade.
    @location(1) uv: vec3<f32>,
    // The effect amount and greyscale.
    @location(2) @interpolate(flat) tone: vec2<f32>,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) @interpolate(flat) frame: vec4<f32>,
    @location(5) @interpolate(flat) screen_rect: vec4<f32>,
    @location(6) @interpolate(flat) uv_rect: vec4<f32>,
    @location(7) light_at: vec3<f32>,
    @location(8) @interpolate(flat) light_tiles: vec4<f32>,
    // As light_layer of a lit quad, then the map's origin with its sheet, for `split`.
    @location(9) @interpolate(flat) layer: vec4<u32>,
    @location(10) red: vec4<f32>,
    @location(11) green: vec4<f32>,
    @location(12) blue: vec4<f32>,
};

// Four numbers of 16 bits, with their signs.
fn signed_halves(words: vec2<u32>) -> vec4<f32> {
    return vec4<f32>(bitcast<vec4<i32>>(halves(words) << vec4<u32>(16u)) >> vec4<u32>(16u));
}

fn relief_vertex(loaded: Loaded) -> ReliefVertexOutput {
    let quad = loaded.quad;
    // The corner's own part of ReliefRecord in records.rs.
    let relief = loaded.more.y + loaded.corner * 2u;
    let first = record(relief);
    let second = record(relief + 1u);
    var output: ReliefVertexOutput;
    output.position = position_of(loaded);
    output.color = numbers(quad);
    output.uv = vec3<f32>(loaded.place.zw, f32(shade_of(loaded)) / SHADE_STEPS);
    output.tone = bitcast<vec2<f32>>(loaded.tone.yz);
    output.flags = loaded.tone.w;
    output.frame = frame_of(loaded);
    output.screen_rect = numbers(quad + 2u);
    output.uv_rect = numbers(quad + 3u);
    output.light_at = light_place(loaded);
    output.light_tiles = vec4<f32>(halves(loaded.areas.zw));
    output.layer = vec4<u32>(light_layer(loaded), (second.z & 0xffffu) | (second.w << 16u), second.z >> 16u);
    output.red = signed_halves(first.xy) / WAY_STEPS;
    output.green = signed_halves(first.zw) / WAY_STEPS;
    output.blue = signed_halves(second.xy) / WAY_STEPS;
    return output;
}

@vertex
fn vertex_relief(@builtin(vertex_index) vertex: u32) -> ReliefVertexOutput {
    return relief_vertex(load(vertex));
}

// How far a texel leans right and up, in steps of 1/127.
fn map_texel(origin: vec2<f32>, point: vec2<f32>) -> vec2<f32> {
    let at = split(origin + point);
    var texel: vec4<f32>;
    if (at.z >= OWN) {
        texel = textureLoad(own_map, at.xy, 0, 0);
    } else {
        texel = stored(at);
    }
    return bytes(texel * 255.0).xy - vec2<f32>(128.0);
}

// Matches relief_lean. Linear sampling does not round, and between equal
// texels it gives exactly theirs.
fn map_at(uv: vec2<f32>, size: vec2<f32>, origin: vec2<f32>) -> vec2<f32> {
    let last = size - vec2<f32>(1.0);
    if (NEAREST) {
        return map_texel(origin, min(floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(BELOW_ONE)) * size), last));
    }
    let point = max(fma(uv, size, vec2<f32>(-0.5)), vec2<f32>(0.0));
    let low = min(floor(point), last);
    let high = min(low + vec2<f32>(1.0), last);
    let amount = fract(point);
    let upper = map_texel(origin, low);
    let lower = map_texel(origin, vec2<f32>(low.x, high.y));
    let top = upper + (map_texel(origin, vec2<f32>(high.x, low.y)) - upper) * amount.x;
    let bottom = lower + (map_texel(origin, high) - lower) * amount.x;
    return top + (bottom - top) * amount.y;
}

// Matches relief_bend for one colour. `off` is how far the point's normal is
// from a level one, so a level point gives exactly 1.
fn bend(off: vec3<f32>, way: vec4<f32>) -> f32 {
    let long = sqrt(max(way.x * way.x + way.y * way.y + way.z * way.z, SHORT_PLACE_SQUARED));
    return clamp(1.0 + (off.x * way.x + off.y * way.y + off.z * way.z) / long * way.w, 0.0, 2.0);
}

@fragment
fn fragment_relief(input: ReliefVertexOutput) -> @location(0) vec4<f32> {
    var plain: VertexOutput;
    plain.position = input.position;
    plain.color = input.color;
    plain.uv = input.uv.xy;
    plain.effect = input.tone.x;
    plain.grayscale = input.tone.y;
    // Such a quad neither glows nor is a spot or water.
    plain.flags = input.flags & (FLAG_ALIGNED | FLAG_SHADED | FLAG_HELD);
    plain.frame = input.frame;
    plain.screen_rect = input.screen_rect;
    plain.uv_rect = input.uv_rect;
    plain.shade = vec3<f32>(input.uv.z, 0.0, 0.0);
    let light = light_at_point(input.light_at, input.light_tiles, input.layer.xy);
    let lean = map_at(pixel_uv(plain), input.frame.zw, vec2<f32>(input.layer.zw)) / 127.0;
    let off = vec3<f32>(lean, sqrt(max(1.0 - (lean.x * lean.x + lean.y * lean.y), 0.0)) - 1.0);
    let bent = vec3<f32>(bend(off, input.red), bend(off, input.green), bend(off, input.blue));
    return marked(colored(plain, vec4<f32>(light.rgb * bent, light.a)));
}

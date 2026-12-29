// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    // The frame-relative texture coordinate: 0-1 spans the frame.
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) effect: f32,
    @location(3) @interpolate(flat) grayscale: f32,
    @location(4) @interpolate(flat) glow_color: vec4<f32>,
    @location(5) @interpolate(flat) glow_radius: vec2<f32>,
    @location(6) @interpolate(flat) flags: u32,
    // The frame's origin, with its sheet as `split` reads it, and its size in texels.
    @location(7) @interpolate(flat) frame: vec4<f32>,
    // Original snapped physical bounds, before conversion to NDC. A held quad
    // that is not aligned has none, and its lowest and highest shade here.
    @location(8) @interpolate(flat) screen_rect: vec4<f32>,
    @location(9) @interpolate(flat) uv_rect: vec4<f32>,
    // The corner's shade, and where it lies in the pattern of its water.
    @location(10) shade: vec3<f32>,
};

// What the vertex shaders know of each quad: see QuadRecord in records.rs. It is
// the same for all of a frame, as is what else is in the first group.
@group(0) @binding(0) var records: texture_2d<u32>;

const FLAG_GLOW: u32 = 1u;
const FLAG_ALIGNED: u32 = 2u;
const FLAG_SHADED: u32 = 4u;
const FLAG_SPOT: u32 = 8u;
// Water does not glow, so its time, ripple and glint are in the glow's colour
// and its corners' points in the glow's radius.
const FLAG_WATER: u32 = 16u;
// With several samples a pixel, a pixel's centre can lie outside the quad, and
// its texture coordinate past the art. Matches holds_uvs.
const FLAG_HELD: u32 = 32u;
// Must match tilewright_render_resources::SHADE_STEPS.
const SHADE_STEPS: f32 = 32767.0;
override NEAREST: bool = true;
// Whether the pipeline marks where quads draw, in the stencil. Only discarded
// fragments leave a mark as it is.
override MARKS: bool = false;
const BELOW_ONE: f32 = 0.99999988;

// Must match tilewright_render_resources::GLOW_DIRECTIONS.
const GLOW_DIRECTIONS = array<vec2<f32>, 16>(
    vec2<f32>(1.0, 0.0),
    vec2<f32>(0.9238795, 0.38268343),
    vec2<f32>(0.70710677, 0.70710677),
    vec2<f32>(0.38268343, 0.9238795),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(-0.38268343, 0.9238795),
    vec2<f32>(-0.70710677, 0.70710677),
    vec2<f32>(-0.9238795, 0.38268343),
    vec2<f32>(-1.0, 0.0),
    vec2<f32>(-0.9238795, -0.38268343),
    vec2<f32>(-0.70710677, -0.70710677),
    vec2<f32>(-0.38268343, -0.9238795),
    vec2<f32>(0.0, -1.0),
    vec2<f32>(0.38268343, -0.9238795),
    vec2<f32>(0.70710677, -0.70710677),
    vec2<f32>(0.9238795, -0.38268343),
);

// Must match tilewright_render_resources::GRAYSCALE_WEIGHTS.
const GRAYSCALE_WEIGHTS = vec3<f32>(0.299, 0.587, 0.114);

// Texels of a quad's record.
const QUAD_TEXELS: u32 = 16u;
// The corners of a quad's two triangles, 4 bits each from the lowest: 0, 1, 2,
// then 0, 2, 3.
const CORNERS: u32 = 0x320210u;

// A texel of the records, of which 2,048 are in a row.
fn record(place: u32) -> vec4<u32> {
    return textureLoad(records, vec2<i32>(i32(place & 2047u), i32(place >> 11u)), 0);
}

fn numbers(place: u32) -> vec4<f32> {
    return bitcast<vec4<f32>>(record(place));
}

fn halves(words: vec2<u32>) -> vec4<u32> {
    return vec4<u32>(words.x & 0xffffu, words.x >> 16u, words.y & 0xffffu, words.y >> 16u);
}

// What the record of a vertex's quad says about it.
struct Loaded {
    // The record's first texel.
    quad: u32,
    corner: u32,
    // The depth, the effect's amount, the greyscale and the flags with the layer.
    tone: vec4<u32>,
    // The frame and the tiles whose light the quad may show, in halves.
    areas: vec4<u32>,
    // In halves the light's layer and samples a tile, then the place of the
    // relief's record, then the four corners' shades in halves.
    more: vec4<u32>,
    // The corner's place and texture coordinates.
    place: vec4<f32>,
    // Its glow radius, or where it lies in its water, and its place in the light.
    ways: vec4<f32>,
}

fn load(vertex: u32) -> Loaded {
    var loaded: Loaded;
    let quad = vertex / 6u * QUAD_TEXELS;
    let corner = (CORNERS >> (vertex % 6u * 4u)) & 3u;
    loaded.quad = quad;
    loaded.corner = corner;
    loaded.tone = record(quad + 4u);
    loaded.areas = record(quad + 5u);
    loaded.more = record(quad + 6u);
    loaded.place = numbers(quad + 7u + corner * 2u);
    loaded.ways = numbers(quad + 8u + corner * 2u);
    return loaded;
}

fn position_of(loaded: Loaded) -> vec4<f32> {
    return vec4<f32>(loaded.place.xy, bitcast<f32>(loaded.tone.x), 1.0);
}

// The corner's shade, in steps.
fn shade_of(loaded: Loaded) -> u32 {
    let pair = select(loaded.more.z, loaded.more.w, loaded.corner > 1u);
    return (pair >> ((loaded.corner & 1u) * 16u)) & 0xffffu;
}

// The frame, with its sheet as `split` reads it.
fn frame_of(loaded: Loaded) -> vec4<f32> {
    let sheet = (loaded.tone.w >> 8u) << 16u;
    return vec4<f32>(halves(loaded.areas.xy) | vec4<u32>(sheet, 0u, 0u, 0u));
}

fn placed(loaded: Loaded) -> VertexOutput {
    let quad = loaded.quad;
    let shade = shade_of(loaded);
    var output: VertexOutput;
    output.position = position_of(loaded);
    output.color = numbers(quad);
    output.uv = loaded.place.zw;
    output.effect = bitcast<f32>(loaded.tone.y);
    output.grayscale = bitcast<f32>(loaded.tone.z);
    output.glow_color = numbers(quad + 1u);
    output.glow_radius = loaded.ways.xy;
    output.flags = loaded.tone.w;
    output.frame = frame_of(loaded);
    output.screen_rect = numbers(quad + 2u);
    output.uv_rect = numbers(quad + 3u);
    output.shade = vec3<f32>(f32(shade) / SHADE_STEPS, loaded.ways.xy);
    return output;
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex: u32) -> VertexOutput {
    return placed(load(vertex));
}

// Round nonnegative byte-domain values as Rust f32::round does. WGSL round
// uses ties-to-even, which is not the renderer's RGBA8 contract.
fn bytes(value: vec4<f32>) -> vec4<f32> {
    // Adding 0.5 first can round a value just below a tie upward. Compare
    // the fractional part instead, including at powers of two.
    let rounded = floor(value) + select(vec4<f32>(0.0), vec4<f32>(1.0), fract(value) >= vec4<f32>(0.5));
    return clamp(rounded, vec4<f32>(0.0), vec4<f32>(255.0));
}

fn texel(frame: vec4<f32>, point: vec2<f32>) -> vec4<f32> {
    let at = split(frame.xy + point);
    return bytes(textureLoad(pictures, at.xy, at.z, 0) * 255.0);
}

// Matches sample_frame_rgba8: clamp to the frame, round horizontal blends,
// then round their vertical blend. No neighboring atlas texel is loaded.
fn sample_inside(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32> {
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec4<f32>(0.0);
    }
    let last = frame.zw - vec2<f32>(1.0);
    if (NEAREST) {
        let point = min(floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(BELOW_ONE)) * frame.zw), last);
        return texel(frame, point);
    }
    // At negative coordinates the reference's fract().max(0) is zero.
    let point = max(fma(uv, frame.zw, vec2<f32>(-0.5)), vec2<f32>(0.0));
    let low = min(floor(point), last);
    let high = min(low + vec2<f32>(1.0), last);
    let amount = fract(point);
    let top = bytes(fma(texel(frame, low), vec4<f32>(1.0 - amount.x),
                        texel(frame, vec2<f32>(high.x, low.y)) * amount.x));
    let bottom = bytes(fma(texel(frame, vec2<f32>(low.x, high.y)), vec4<f32>(1.0 - amount.x),
                           texel(frame, high) * amount.x));
    return bytes(fma(top, vec4<f32>(1.0 - amount.y), bottom * amount.y));
}

fn free_uv(input: VertexOutput) -> vec2<f32> {
    if ((input.flags & FLAG_ALIGNED) != 0u) {
        // Hardware coverage can include a snapped edge while interpolated UV
        // is slightly negative after the NDC round trip. Use the same physical
        // pixel center and operation order as for_each_quad_pixel instead.
        let fraction = (input.position.xy - input.screen_rect.xy)
                     / (input.screen_rect.zw - input.screen_rect.xy);
        return input.uv_rect.xy + fraction * (input.uv_rect.zw - input.uv_rect.xy);
    }
    // Rotated/skewed geometry or non-aligned UVs retain triangle interpolation.
    return input.uv;
}

fn pixel_uv(input: VertexOutput) -> vec2<f32> {
    let uv = free_uv(input);
    if ((input.flags & FLAG_HELD) != 0u) {
        return clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    }
    return uv;
}

// Matches spot_rgba8.
fn spot(uv: vec2<f32>) -> vec4<f32> {
    let way = uv * 2.0 - vec2<f32>(1.0);
    let left = max(1.0 - (way.x * way.x + way.y * way.y), 0.0);
    return bytes(vec4<f32>(255.0, 255.0, 255.0, left * left * 255.0));
}

// Matches tilewright_render_resources::water_surface and water_texel.
fn wave(at: f32) -> f32 {
    let way = (at - floor(at)) * 2.0 - 1.0;
    return 4.0 * way * (1.0 - abs(way));
}

fn water(texel: vec4<f32>, values: vec3<f32>, at: vec2<f32>) -> vec4<f32> {
    let time = values.x;
    let point = at / 16.0;
    let bent = point + vec2<f32>(wave(3.0 * point.x + 5.0 * point.y + 3.0 * time) * 0.03,
                                 wave(-6.0 * point.x + 4.0 * point.y - 4.0 * time) * 0.03);
    let slow = vec3<f32>(wave(point.x + 2.0 * point.y + time),
                         wave(2.0 * point.x - point.y - time),
                         wave(-point.x + point.y + time));
    let a = wave(7.0 * bent.x + 11.0 * bent.y + 11.0 * time + slow.x * 0.6);
    let b = wave(-13.0 * bent.x + 6.0 * bent.y + 9.0 * time + slow.y * 0.6);
    let c = wave(5.0 * bent.x - 15.0 * bent.y + 13.0 * time + slow.z * 0.6);
    let height = (a * (1.0 + slow.y * 0.8) + b * (1.0 + slow.z * 0.8) + c * (1.0 + slow.x * 0.8)) / 3.0;
    let line = max(1.0 - abs(a + c) * 3.0, 0.0);
    let ripple = 1.0 + clamp(height, -1.0, 1.0) * values.y * 0.5;
    let glint = line * line * max(b, 0.0) * values.z * 255.0;
    return vec4<f32>(texel.rgb * ripple + glint, texel.a);
}

// The quad's colour at a pixel, under light: red, green and blue brightness
// and a greyscale amount, or 1, 1, 1, 0 for none.
fn colored(input: VertexOutput, light: vec4<f32>) -> vec4<f32> {
    let uv = pixel_uv(input);
    if ((input.flags & FLAG_GLOW) != 0u) {
        // The pixel itself, then each direction whole and half, until one is opaque, as
        // none is more. One read serves all: drivers without a graphics card go through
        // this for quads without glow too.
        var alpha = 0.0;
        var way = vec2<f32>(0.0);
        let count = select(1u, 33u, any(input.glow_radius > vec2<f32>(0.0)));
        for (var index = 0u; index < count && alpha < 255.0; index = index + 1u) {
            if ((index & 1u) != 0u) {
                way = GLOW_DIRECTIONS[index >> 1u] * input.glow_radius;
            }
            alpha = max(alpha, sample_inside(uv + way, input.frame).a);
            way *= 0.5;
        }
        return bytes(vec4<f32>(input.glow_color.rgb * 255.0, input.glow_color.a * alpha)) / 255.0;
    }
    var output: vec4<f32>;
    if ((input.flags & FLAG_SPOT) != 0u) {
        output = spot(uv) * input.color;
    } else {
        output = sample_inside(uv, input.frame);
        if ((input.flags & FLAG_WATER) != 0u) {
            output = water(output, input.glow_color.xyz, input.shade.yz);
        }
        output = output * input.color;
    }
    if ((input.flags & FLAG_SHADED) != 0u) {
        var shade = input.shade.x;
        if ((input.flags & FLAG_HELD) != 0u) {
            let bounds = select(input.screen_rect.xy, input.uv, (input.flags & FLAG_ALIGNED) != 0u);
            shade = clamp(shade, bounds.x, bounds.y);
        }
        output = vec4<f32>(output.rgb * shade, output.a);
    }
    output = vec4<f32>(output.rgb * light.rgb, output.a);
    let grayscale = max(input.grayscale, light.a);
    if (grayscale > 0.0) {
        let gray = output.r * GRAYSCALE_WEIGHTS.r + output.g * GRAYSCALE_WEIGHTS.g
                 + output.b * GRAYSCALE_WEIGHTS.b;
        output = vec4<f32>(output.rgb + (vec3<f32>(gray) - output.rgb) * grayscale, output.a);
    }
    output = bytes(output);
    output = bytes(vec4<f32>(fma(output.rgb, vec3<f32>(1.0 - input.effect), output.bgr * input.effect), output.a));
    return output / 255.0;
}

// Drops a pixel that draws nothing, if it would leave a mark.
fn marked(color: vec4<f32>) -> vec4<f32> {
    if (MARKS && color.a == 0.0) {
        discard;
    }
    return color;
}

@fragment
fn fragment_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return marked(colored(input, vec4<f32>(1.0, 1.0, 1.0, 0.0)));
}

// Scenes with a light field draw through the entry points below, which read the
// field's texture. Every tile owns its samples, so blending never reads another
// tile's.
//
// The texture wraps around: light_room has the place of the field's first tile
// in it, and how many tiles it has room for, which are no fewer than the
// field's.
@group(0) @binding(1) var light_field: texture_2d_array<u32>;
@group(0) @binding(2) var<uniform> light_room: vec4<f32>;
// Must match tilewright_scene::LIGHT_STEPS.
const LIGHT_STEPS: f32 = 32767.0;
// Must match tilewright_render_resources::LIGHT_NUDGE.
const LIGHT_NUDGE: f32 = 1.0 / 1023.0;

struct LitVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) effect: f32,
    @location(3) @interpolate(flat) grayscale: f32,
    @location(4) @interpolate(flat) glow_color: vec4<f32>,
    @location(5) @interpolate(flat) glow_radius: vec2<f32>,
    @location(6) @interpolate(flat) flags: u32,
    @location(7) @interpolate(flat) frame: vec4<f32>,
    @location(8) @interpolate(flat) screen_rect: vec4<f32>,
    @location(9) @interpolate(flat) uv_rect: vec4<f32>,
    @location(10) shade: vec3<f32>,
    // Tiles from the field's corner, and the way from the ground plane to the
    // raised one.
    @location(11) light_at: vec3<f32>,
    // The first and last tile whose light the quad may show.
    @location(12) @interpolate(flat) light_tiles: vec4<f32>,
    // The ground plane's layer, and the samples along a tile's side; 0 for a
    // quad without light.
    @location(13) @interpolate(flat) light_layer: vec2<u32>,
};

// Where a corner lies in the light field, as light_at.
fn light_place(loaded: Loaded) -> vec3<f32> {
    return vec3<f32>(loaded.ways.zw, numbers(loaded.quad + 15u)[loaded.corner]);
}

fn light_layer(loaded: Loaded) -> vec2<u32> {
    return vec2<u32>(loaded.more.x & 0xffffu, loaded.more.x >> 16u);
}

@vertex
fn vertex_lit(@builtin(vertex_index) vertex: u32) -> LitVertexOutput {
    let loaded = load(vertex);
    let plain = placed(loaded);
    var output: LitVertexOutput;
    output.position = plain.position;
    output.color = plain.color;
    output.uv = plain.uv;
    output.effect = plain.effect;
    output.grayscale = plain.grayscale;
    output.glow_color = plain.glow_color;
    output.glow_radius = plain.glow_radius;
    output.flags = plain.flags;
    output.frame = plain.frame;
    output.screen_rect = plain.screen_rect;
    output.uv_rect = plain.uv_rect;
    output.shade = plain.shade;
    output.light_at = light_place(loaded);
    output.light_tiles = vec4<f32>(halves(loaded.areas.zw));
    output.light_layer = light_layer(loaded);
    return output;
}

// Matches sample_light, one plane of it.
fn light_plane(low: vec2<i32>, amount: vec2<f32>, layer: i32) -> vec4<f32> {
    let a = vec4<f32>(textureLoad(light_field, low, layer, 0));
    let b = vec4<f32>(textureLoad(light_field, low + vec2<i32>(1, 0), layer, 0));
    let c = vec4<f32>(textureLoad(light_field, low + vec2<i32>(0, 1), layer, 0));
    let d = vec4<f32>(textureLoad(light_field, low + vec2<i32>(1, 1), layer, 0));
    let top = a + (b - a) * amount.x;
    let bottom = c + (d - c) * amount.x;
    return (top + (bottom - top) * amount.y) / LIGHT_STEPS;
}

// Matches sample_light: the light at a point of the field, or 1, 1, 1, 0
// without light.
fn light_at_point(at: vec3<f32>, tiles: vec4<f32>, light_layer: vec2<u32>) -> vec4<f32> {
    if (light_layer.y == 0u) {
        return vec4<f32>(1.0, 1.0, 1.0, 0.0);
    }
    let steps = f32(light_layer.y);
    let tile = clamp(floor(at.xy + LIGHT_NUDGE), tiles.xy, tiles.zw - vec2<f32>(1.0));
    let point = clamp(at.xy - tile, vec2<f32>(0.0), vec2<f32>(1.0)) * (steps - 1.0);
    let low = min(floor(point), vec2<f32>(steps - 2.0));
    let along = tile + light_room.xy;
    let place = along - select(vec2<f32>(0.0), light_room.zw, along >= light_room.zw);
    let texel = vec2<i32>(place * steps + low);
    let layer = i32(light_layer.x);
    let ground = light_plane(texel, point - low, layer);
    let raised = light_plane(texel, point - low, layer + 1);
    let light = ground + (raised - ground) * clamp(at.z, 0.0, 1.0);
    return vec4<f32>(light.rgb, min(light.a, 1.0));
}

@fragment
fn fragment_lit(input: LitVertexOutput) -> @location(0) vec4<f32> {
    var plain: VertexOutput;
    plain.position = input.position;
    plain.color = input.color;
    plain.uv = input.uv;
    plain.effect = input.effect;
    plain.grayscale = input.grayscale;
    plain.glow_color = input.glow_color;
    plain.glow_radius = input.glow_radius;
    plain.flags = input.flags;
    plain.frame = input.frame;
    plain.screen_rect = input.screen_rect;
    plain.uv_rect = input.uv_rect;
    plain.shade = input.shade;
    return marked(colored(plain, light_at_point(input.light_at, input.light_tiles, input.light_layer)));
}

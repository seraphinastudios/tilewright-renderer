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
    // The frame's origin and size in texels.
    @location(7) @interpolate(flat) frame: vec4<f32>,
    // Original snapped physical bounds, before conversion to NDC. A held quad
    // that is not aligned has none, and its lowest and highest shade here.
    @location(8) @interpolate(flat) screen_rect: vec4<f32>,
    @location(9) @interpolate(flat) uv_rect: vec4<f32>,
    // The corner's shade, and where it lies in the pattern of its water.
    @location(10) shade: vec3<f32>,
};

// The sampler binding remains in the shared resource layout. Texel loads
// implement the reference's staged RGBA8 interpolation without depending on
// a backend's filter precision or atlas-coordinate normalization.
@group(0) @binding(0) var sprite_texture: texture_2d<f32>;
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
// Draws an EdgeLine, which has its colour and step in the glow's colour and
// radius, its inner colour in the quad's and its share of light in the
// greyscale.
const FLAG_LINE: u32 = 64u;
// Must match the constant of the same name beside line_rgba8.
const NUDGE: f32 = 0.015625;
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

fn placed(
    position: vec3<f32>,
    color: vec4<f32>,
    uv: vec2<f32>,
    effect: f32,
    grayscale: f32,
    glow_color: vec4<f32>,
    glow_radius: vec2<f32>,
    flags: u32,
    frame: vec4<u32>,
    screen_rect: vec4<f32>,
    uv_rect: vec4<f32>,
) -> VertexOutput {
    var output: VertexOutput;
    output.position = vec4<f32>(position, 1.0);
    output.color = color;
    output.uv = uv;
    output.effect = effect;
    output.grayscale = grayscale;
    output.glow_color = glow_color;
    output.glow_radius = glow_radius;
    output.flags = flags;
    output.frame = vec4<f32>(frame);
    output.screen_rect = screen_rect;
    output.uv_rect = uv_rect;
    // Each corner's shade fills the high half of its flags.
    output.shade = vec3<f32>(f32(flags >> 16u) / SHADE_STEPS, glow_radius);
    return output;
}

@vertex
fn vertex_main(
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) effect: f32,
    @location(4) grayscale: f32,
    @location(5) glow_color: vec4<f32>,
    @location(6) glow_radius: vec2<f32>,
    @location(7) flags: u32,
    @location(8) frame: vec4<u32>,
    @location(9) screen_rect: vec4<f32>,
    @location(10) uv_rect: vec4<f32>,
) -> VertexOutput {
    return placed(position, color, uv, effect, grayscale, glow_color, glow_radius, flags, frame, screen_rect, uv_rect);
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
    return bytes(textureLoad(sprite_texture, vec2<i32>(frame.xy + point), 0) * 255.0);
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
    let a = wave(7.0 * bent.x + 11.0 * bent.y + 11.0 * time);
    let b = wave(-13.0 * bent.x + 6.0 * bent.y + 9.0 * time);
    let c = wave(5.0 * bent.x - 15.0 * bent.y + 13.0 * time);
    let line = max(1.0 - abs(a + c) * 3.0, 0.0);
    let ripple = 1.0 + (a + b + c) / 3.0 * values.y * 0.5;
    let glint = line * line * max(b, 0.0) * values.z * 255.0;
    return vec4<f32>(texel.rgb * ripple + glint, texel.a);
}

// Matches line_rgba8.
fn art_beside(input: VertexOutput, uv: vec2<f32>, steps: vec2<f32>) -> bool {
    let way = steps * input.glow_radius + vec2<f32>(NUDGE) / input.frame.zw;
    return sample_inside(uv + way, input.frame).a >= 128.0;
}

fn free_beside(input: VertexOutput, uv: vec2<f32>, steps: vec2<f32>) -> bool {
    return !art_beside(input, uv, steps) && !art_beside(input, uv, steps + sign(steps) * 2.0);
}

fn edge_line(input: VertexOutput, uv: vec2<f32>, light: vec3<f32>) -> vec4<f32> {
    if (sample_inside(uv, input.frame).a < 128.0) {
        discard;
    }
    var color = vec4<f32>(0.0);
    if (free_beside(input, uv, vec2<f32>(1.0, 0.0)) || free_beside(input, uv, vec2<f32>(-1.0, 0.0))
        || free_beside(input, uv, vec2<f32>(0.0, 1.0)) || free_beside(input, uv, vec2<f32>(0.0, -1.0))) {
        color = input.glow_color;
    } else if (input.color.a > 0.0
        && (free_beside(input, uv, vec2<f32>(2.0, 0.0)) || free_beside(input, uv, vec2<f32>(-2.0, 0.0))
            || free_beside(input, uv, vec2<f32>(0.0, 2.0)) || free_beside(input, uv, vec2<f32>(0.0, -2.0))
            || free_beside(input, uv, vec2<f32>(1.0, 1.0)) || free_beside(input, uv, vec2<f32>(-1.0, 1.0))
            || free_beside(input, uv, vec2<f32>(1.0, -1.0)) || free_beside(input, uv, vec2<f32>(-1.0, -1.0)))) {
        color = input.color;
    }
    let lit = color.rgb * (vec3<f32>(1.0) + (light - vec3<f32>(1.0)) * input.grayscale);
    return bytes(vec4<f32>(lit, color.a) * 255.0) / 255.0;
}

// The quad's colour at a pixel, under light: red, green and blue brightness
// and a greyscale amount, or 1, 1, 1, 0 for none.
fn colored(input: VertexOutput, light: vec4<f32>) -> vec4<f32> {
    let uv = pixel_uv(input);
    if ((input.flags & FLAG_LINE) != 0u) {
        return edge_line(input, uv, light.rgb);
    }
    if ((input.flags & FLAG_GLOW) != 0u) {
        var alpha = sample_inside(uv, input.frame).a;
        if (any(input.glow_radius > vec2<f32>(0.0))) {
            for (var index = 0u; index < 16u; index = index + 1u) {
                let direction = GLOW_DIRECTIONS[index] * input.glow_radius;
                alpha = max(alpha, sample_inside(uv + direction, input.frame).a);
                alpha = max(alpha, sample_inside(uv + direction * 0.5, input.frame).a);
            }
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

// Drops a pixel that draws nothing, if it would leave a mark. Between its
// lines, art leaves one without drawing.
fn marked(color: vec4<f32>, flags: u32) -> vec4<f32> {
    if (MARKS && color.a == 0.0 && (flags & FLAG_LINE) == 0u) {
        discard;
    }
    return color;
}

@fragment
fn fragment_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return marked(colored(input, vec4<f32>(1.0, 1.0, 1.0, 0.0)), input.flags);
}

// Scenes with a light field draw through the entry points below, which add a
// second vertex buffer and the field's texture. Every tile owns its samples,
// so blending never reads another tile's.
//
// The texture wraps around: light_room has the place of the field's first tile
// in it, and how many tiles it has room for, which are no fewer than the
// field's.
@group(1) @binding(0) var light_field: texture_2d_array<u32>;
@group(1) @binding(1) var<uniform> light_room: vec4<f32>;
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

@vertex
fn vertex_lit(
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) effect: f32,
    @location(4) grayscale: f32,
    @location(5) glow_color: vec4<f32>,
    @location(6) glow_radius: vec2<f32>,
    @location(7) flags: u32,
    @location(8) frame: vec4<u32>,
    @location(9) screen_rect: vec4<f32>,
    @location(10) uv_rect: vec4<f32>,
    @location(11) light_at: vec3<f32>,
    @location(12) light_tiles: vec4<u32>,
    @location(13) light_layer: vec2<u32>,
) -> LitVertexOutput {
    let plain = placed(position, color, uv, effect, grayscale, glow_color, glow_radius,
                       flags, frame, screen_rect, uv_rect);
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
    output.light_at = light_at;
    output.light_tiles = vec4<f32>(light_tiles);
    output.light_layer = light_layer;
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
    return marked(colored(plain, light_at_point(input.light_at, input.light_tiles, input.light_layer)), plain.flags);
}

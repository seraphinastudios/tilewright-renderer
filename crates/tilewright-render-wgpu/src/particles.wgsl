// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Draws particles. What a pixel gets is worked out in whole numbers, step by
// step as particle_rgba8 in tilewright-render-resources does; the two must
// stay the same.

struct Frame {
    // Not for particles.
    light_room: vec4<f32>,
    // The view's width and height in pixels.
    view: vec2<f32>,
}
// The first group is that of quads.
@group(0) @binding(2) var<uniform> shared_by_all: Frame;

// Must match tilewright_scene::PARTICLE_STEPS.
const STEPS: i32 = 8;
// Must match PARTICLE_TURN_ONE.
const TURN_ONE: f32 = 16384.0;
const EDGE: i32 = 1024;
const RING: u32 = 1u;
const STREAK: u32 = 2u;
const FLAKE: u32 = 3u;
const ART: u32 = 4u;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) center: vec2<i32>,
    @location(1) @interpolate(flat) half_size: vec2<i32>,
    @location(2) @interpolate(flat) turn: vec2<i32>,
    @location(3) @interpolate(flat) frame: vec4<u32>,
    @location(4) @interpolate(flat) color: vec4<u32>,
    // Shine, shape and the sheet of its art.
    @location(5) @interpolate(flat) look: vec3<u32>,
};

@vertex
fn vertex_main(
    @builtin(vertex_index) corner: u32,
    @location(0) center: vec2<i32>,
    @location(1) half_size: vec2<u32>,
    @location(2) turn: vec2<i32>,
    @location(3) frame: vec4<u32>,
    @location(4) color: vec4<u32>,
    @location(5) look: vec4<u32>,
) -> VertexOutput {
    // Two pixels more on every side: the fragment decides what shows.
    let side = vec2<f32>(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - vec2<f32>(1.0);
    let reach = side * (vec2<f32>(half_size) + vec2<f32>(16.0));
    let axis = vec2<f32>(turn) / TURN_ONE;
    let offset = vec2<f32>(reach.x * axis.x - reach.y * axis.y,
                           reach.x * axis.y + reach.y * axis.x);
    let at = (vec2<f32>(center) + offset) / f32(STEPS);
    var output: VertexOutput;
    let view = shared_by_all.view;
    output.position = vec4<f32>(at.x * 2.0 / view.x - 1.0, 1.0 - at.y * 2.0 / view.y, 0.0, 1.0);
    output.center = center;
    output.half_size = vec2<i32>(half_size);
    output.turn = turn;
    output.frame = frame;
    output.color = color;
    output.look = look.xyz;
    return output;
}

// One part of 255 of another, rounded.
fn part(value: i32, of_all: i32) -> i32 {
    return (value * of_all + 127) / 255;
}

// How strong a built-in shape is at a point inside its edge, 0 to 255.
fn strength(shape: u32, u: i32, v: i32) -> i32 {
    let near = max(EDGE * EDGE - u * u - v * v, 0) / 4096;
    if (shape == RING) {
        let ring = near * (256 - near) / 64;
        let thin = ring * ring / 256;
        return thin * thin / 257;
    }
    if (shape == STREAK) {
        let across = 256 - v * v / 4096;
        let far = u * u / 4096;
        return across * across / 256 * (256 - far * far / 256) / 257;
    }
    if (shape == FLAKE) {
        let point = max(256 - abs(u) * abs(v) / 341, 0);
        return near * near / 256 * point / 257;
    }
    return near * near / 257;
}

// A colour multiplied with its opacity, and how much of what is behind it goes.
fn covering(color: vec4<i32>, shine: u32) -> vec4<f32> {
    let drawn = vec4<i32>(part(color.r, color.a), part(color.g, color.a),
                          part(color.b, color.a), part(color.a, 255 - i32(shine)));
    return vec4<f32>(drawn) / 255.0;
}

// The colour of art at a way from the middle. The first edge on each axis
// belongs to it, and the last does not.
fn art_color(way: vec2<i32>, input: VertexOutput) -> vec4<i32> {
    // In eighths of a step from the first edge.
    let size = input.half_size * 16;
    let at = (way >> vec2<u32>(11u)) + size / 2;
    if (at.x < 0 || at.y < 0 || at.x >= size.x || at.y >= size.y) {
        return vec4<i32>(0);
    }
    let frame = vec4<i32>(input.frame);
    let spot = unfold(frame.xy + at * frame.zw / size, i32(input.look.z));
    let texel = textureLoad(pictures, spot.xy, spot.z, 0);
    let bytes = vec4<i32>(floor(texel * 255.0 + 0.5));
    let color = vec4<i32>(input.color);
    return vec4<i32>(part(color.r, bytes.r), part(color.g, bytes.g),
                     part(color.b, bytes.b), part(color.a, bytes.a));
}

@fragment
fn fragment_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let way = vec2<i32>(floor(input.position.xy)) * STEPS + vec2<i32>(STEPS / 2) - input.center;
    let turned = vec2<i32>(way.x * input.turn.x + way.y * input.turn.y,
                           way.y * input.turn.x - way.x * input.turn.y);
    if (input.look.y == ART) {
        return covering(art_color(turned, input), input.look.x);
    }
    let at = turned / (input.half_size * 16);
    if (abs(at.x) >= EDGE || abs(at.y) >= EDGE) {
        return vec4<f32>(0.0);
    }
    var color = vec4<i32>(input.color);
    color.a = part(strength(input.look.y, at.x, at.y), color.a);
    return covering(color, input.look.x);
}

// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// tilewright_render_resources::bloom_rgba8 in four passes, the last of which
// also does its grade_rgba8. Everything is in whole numbers, so each pass
// gives the reference's exact values.

struct Kernel {
    // Threshold, strength, reach.
    values: vec4<u32>,
    // Four weights each, from the middle outwards.
    weights: array<vec4<u32>, 9>,
    // For red, green and blue, in 4,096ths.
    grade: array<vec4<i32>, 3>,
};

@group(0) @binding(0) var<uniform> kernel: Kernel;
@group(0) @binding(1) var world: texture_2d<f32>;
@group(0) @binding(2) var blocks: texture_2d<u32>;

const BLOCK: i32 = 4;

@vertex
fn cover(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn world_levels(at: vec2<i32>) -> vec4<u32> {
    return vec4<u32>(textureLoad(world, at, 0) * 255.0 + 0.5);
}

@fragment
fn bright(@builtin(position) position: vec4<f32>) -> @location(0) vec4<u32> {
    let origin = vec2<i32>(position.xy) * BLOCK;
    let last = vec2<i32>(textureDimensions(world)) - 1;
    let threshold = kernel.values.x;
    var sum = vec3<u32>(8u);
    for (var step = 0; step < BLOCK * BLOCK; step += 1) {
        let at = min(origin + vec2<i32>(step % BLOCK, step / BLOCK), last);
        let color = world_levels(at).rgb;
        let most = max(color.r, max(color.g, color.b));
        if most > threshold {
            sum += (color * ((most - threshold) * 256u) + most / 2u) / most;
        }
    }
    return vec4<u32>(sum >> vec3<u32>(4u), 0u);
}

fn blur(at: vec2<i32>, step: vec2<i32>) -> vec4<u32> {
    let last = vec2<i32>(textureDimensions(blocks)) - 1;
    var sum = vec3<u32>(32768u) + kernel.weights[0].x * textureLoad(blocks, at, 0).rgb;
    for (var tap = 1; tap <= i32(kernel.values.z); tap += 1) {
        let weight = kernel.weights[tap / 4][tap % 4];
        let after = textureLoad(blocks, min(at + tap * step, last), 0).rgb;
        let before = textureLoad(blocks, max(at - tap * step, vec2<i32>(0)), 0).rgb;
        sum += weight * (after + before);
    }
    return vec4<u32>(sum >> vec3<u32>(16u), 0u);
}

@fragment
fn blur_across(@builtin(position) position: vec4<f32>) -> @location(0) vec4<u32> {
    return blur(vec2<i32>(position.xy), vec2<i32>(1, 0));
}

@fragment
fn blur_down(@builtin(position) position: vec4<f32>) -> @location(0) vec4<u32> {
    return blur(vec2<i32>(position.xy), vec2<i32>(0, 1));
}

// The bloom at a pixel, in 65,280ths.
fn spread(at: vec2<i32>) -> vec3<u32> {
    let last = vec2<i32>(textureDimensions(blocks)) - 1;
    // In eighths of a block from the middle of the block before the first.
    let place = 2 * at + 5;
    let next = min(place / 8, last);
    let before = max(place / 8 - 1, vec2<i32>(0));
    let part = vec2<u32>(place % 8);
    let rest = 8u - part;
    let sum = rest.x * rest.y * textureLoad(blocks, before, 0).rgb
        + part.x * rest.y * textureLoad(blocks, vec2<i32>(next.x, before.y), 0).rgb
        + rest.x * part.y * textureLoad(blocks, vec2<i32>(before.x, next.y), 0).rgb
        + part.x * part.y * textureLoad(blocks, next, 0).rgb;
    return min((sum * kernel.values.y + 8192u) >> vec3<u32>(14u), vec3<u32>(65280u));
}

fn graded(color: vec3<u32>) -> vec3<u32> {
    let from_color = vec4<i32>(vec3<i32>(color), 1);
    let sum = vec3<i32>(
        dot(kernel.grade[0], from_color),
        dot(kernel.grade[1], from_color),
        dot(kernel.grade[2], from_color),
    );
    let level = (sum + 2048) >> vec3<u32>(12u);
    return vec3<u32>(clamp(level, vec3<i32>(0), vec3<i32>(255)));
}

@fragment
fn screen(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let color = world_levels(at);
    var screened = color.rgb;
    if kernel.values.y > 0u {
        screened += ((255u - color.rgb) * spread(at) + 32640u) / 65280u;
    }
    return vec4<f32>(vec4<u32>(graded(screened), color.a)) / 255.0;
}

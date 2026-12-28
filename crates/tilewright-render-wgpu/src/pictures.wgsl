// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Many pictures, side by side on the layers of a few textures: see pictures.rs. This
// comes before every shader that reads them. Texel loads implement the reference's
// staged RGBA8 interpolation without depending on a backend's filter precision or
// atlas-coordinate normalization.
@group(1) @binding(0) var block_0: texture_2d_array<f32>;
@group(1) @binding(1) var block_1: texture_2d_array<f32>;
@group(1) @binding(2) var block_2: texture_2d_array<f32>;
@group(1) @binding(3) var block_3: texture_2d_array<f32>;
@group(1) @binding(4) var block_4: texture_2d_array<f32>;
// Art and a relief map that lie in none of them.
@group(1) @binding(5) var own_art: texture_2d_array<f32>;
@group(1) @binding(6) var own_map: texture_2d_array<f32>;

// Must match LAYERS in pictures.rs, and that times the number of blocks.
const LAYERS: i32 = 4;
const OWN: i32 = 20;

// A texel's column and row on its layer, and its sheet, which is above the 16 bits of
// the column.
fn split(place: vec2<f32>) -> vec3<i32> {
    let at = vec2<i32>(place);
    return vec3<i32>(at.x & 0xffff, at.y, at.x >> 16u);
}

// A texel of a block, at what `split` gave.
fn stored(at: vec3<i32>) -> vec4<f32> {
    let layer = at.z % LAYERS;
    switch (at.z / LAYERS) {
        case 0: { return textureLoad(block_0, at.xy, layer, 0); }
        case 1: { return textureLoad(block_1, at.xy, layer, 0); }
        case 2: { return textureLoad(block_2, at.xy, layer, 0); }
        case 3: { return textureLoad(block_3, at.xy, layer, 0); }
        default: { return textureLoad(block_4, at.xy, layer, 0); }
    }
}

fn stored_art(at: vec3<i32>) -> vec4<f32> {
    if (at.z >= OWN) {
        return textureLoad(own_art, at.xy, 0, 0);
    }
    return stored(at);
}

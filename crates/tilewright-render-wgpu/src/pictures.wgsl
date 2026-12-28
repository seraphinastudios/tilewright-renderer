// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Many pictures, side by side on the layers of a texture: see pictures.rs. This comes
// before every shader that reads them. Texel loads implement the reference's staged
// RGBA8 interpolation without depending on a backend's filter precision or
// atlas-coordinate normalization.
@group(1) @binding(0) var pictures: texture_2d_array<f32>;
// Relief maps, mostly in the same texture.
@group(1) @binding(1) var maps: texture_2d_array<f32>;

// The column, row and layer of a texel. A sheet is a layer in its lowest 3 bits, and
// above them after how many rows, as a power of 2, a picture goes on at the top of the
// next one: a block's never do.
fn unfold(at: vec2<i32>, sheet: i32) -> vec3<i32> {
    let fold = u32(sheet) >> 3u;
    let layer = at.y >> fold;
    return vec3<i32>(at.x, at.y - (layer << fold), (sheet & 7) + layer);
}

// The same for a place with the sheet above the 16 bits of its column.
fn split(place: vec2<f32>) -> vec3<i32> {
    let at = vec2<i32>(place);
    return unfold(vec2<i32>(at.x & 0xffff, at.y), at.x >> 16u);
}

// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Quads on which something can lie: see "Cover" in docs/SCENE.md and `covered` in
// tilewright_render_resources, which is the rule. This follows shader.wgsl and
// relief.wgsl in a module of its own, which only batches with such a quad use, so
// that no other quad pays for it. Everything but the place on the tile is worked
// out in whole numbers.

// The rows of the art's frames, packed. A quad's vertices say where its own are.
@group(0) @binding(2) var cover_rows: texture_2d<u32>;
// For each tile four numbers: `second`, `place` and `open`, a byte for each corner,
// and the two areas.
@group(1) @binding(2) var cover_land: texture_2d_array<u32>;
// The patches and the grain.
@group(1) @binding(3) var cover_pattern: texture_2d<u32>;
struct Cover {
    // Two bytes for each area: the least and the most.
    amounts: vec4<u32>,
    // The corner, less whole repeats of the pattern, and the cell.
    view: vec4<u32>,
    // Where the land's first tile lies in its texture, and after how many tiles
    // that begins again.
    place: vec4<u32>,
    // For each kind: `holds` and the shares of patches, joints and grain, a byte
    // each; then the colours of rim, body and deep, a byte for each channel, with
    // `soft` and the way of its joints in the high bytes of the first two.
    kinds: array<vec4<u32>, 15>,
}
@group(1) @binding(4) var<uniform> cover: Cover;

// Must match tilewright_render_resources::COVER_TILE_STEPS and COVER_DEEP.
const COVER_TILE_STEPS: u32 = 64u;
const COVER_DEEP: u32 = 128u;
const COVER_JOINTS_DARK: u32 = 1u;
const COVER_JOINTS_ROWS: u32 = 2u;

struct CoverVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    // The texture coordinate and the corner's shade.
    @location(1) uv: vec3<f32>,
    // The effect amount and greyscale, and where the frame's rows lie.
    @location(2) @interpolate(flat) tone: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) @interpolate(flat) frame: vec4<f32>,
    @location(5) @interpolate(flat) screen_rect: vec4<f32>,
    @location(6) @interpolate(flat) uv_rect: vec4<f32>,
    @location(7) light_at: vec3<f32>,
    @location(8) @interpolate(flat) light_tiles: vec4<f32>,
    // As light_layer of a lit quad, with the quad's cover in the high bytes.
    @location(9) @interpolate(flat) layer: vec2<u32>,
};

@vertex
fn vertex_cover(
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tone: vec2<f32>,
    @location(4) flags: u32,
    @location(5) frame: vec4<u32>,
    @location(6) screen_rect: vec4<f32>,
    @location(7) uv_rect: vec4<f32>,
    @location(8) light_at: vec3<f32>,
    @location(9) light_tiles: vec4<u32>,
    @location(10) light_layer: vec2<u32>,
    @location(11) rows: vec2<f32>,
) -> CoverVertexOutput {
    var output: CoverVertexOutput;
    output.position = vec4<f32>(position, 1.0);
    output.color = color;
    output.uv = vec3<f32>(uv, f32(flags >> 16u) / SHADE_STEPS);
    output.tone = vec4<f32>(tone, rows);
    output.flags = flags;
    output.frame = vec4<f32>(frame);
    output.screen_rect = screen_rect;
    output.uv_rect = uv_rect;
    output.light_at = light_at;
    output.light_tiles = vec4<f32>(light_tiles);
    output.layer = light_layer;
    return output;
}

struct CoverReliefVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) uv: vec3<f32>,
    @location(2) @interpolate(flat) tone: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) @interpolate(flat) frame: vec4<f32>,
    @location(5) @interpolate(flat) screen_rect: vec4<f32>,
    @location(6) @interpolate(flat) uv_rect: vec4<f32>,
    @location(7) light_at: vec3<f32>,
    @location(8) @interpolate(flat) light_tiles: vec4<f32>,
    // The same, then the relief map's origin.
    @location(9) @interpolate(flat) layer: vec4<u32>,
    @location(10) red: vec4<f32>,
    @location(11) green: vec4<f32>,
    @location(12) blue: vec4<f32>,
};

@vertex
fn vertex_cover_relief(
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tone: vec2<f32>,
    @location(4) flags: u32,
    @location(5) frame: vec4<u32>,
    @location(6) screen_rect: vec4<f32>,
    @location(7) uv_rect: vec4<f32>,
    @location(8) light_at: vec3<f32>,
    @location(9) light_tiles: vec4<u32>,
    @location(10) light_layer: vec2<u32>,
    @location(11) red: vec4<i32>,
    @location(12) green: vec4<i32>,
    @location(13) blue: vec4<i32>,
    @location(14) origin: vec2<u32>,
    @location(15) rows: vec2<f32>,
) -> CoverReliefVertexOutput {
    var output: CoverReliefVertexOutput;
    output.position = vec4<f32>(position, 1.0);
    output.color = color;
    output.uv = vec3<f32>(uv, f32(flags >> 16u) / SHADE_STEPS);
    output.tone = vec4<f32>(tone, rows);
    output.flags = flags;
    output.frame = vec4<f32>(frame);
    output.screen_rect = screen_rect;
    output.uv_rect = uv_rect;
    output.light_at = light_at;
    output.light_tiles = vec4<f32>(light_tiles);
    output.layer = vec4<u32>(light_layer, origin);
    output.red = vec4<f32>(red) / WAY_STEPS;
    output.green = vec4<f32>(green) / WAY_STEPS;
    output.blue = vec4<f32>(blue) / WAY_STEPS;
    return output;
}

// The four bytes of a number, from the lowest.
fn parts(number: u32) -> vec4<u32> {
    return (vec4<u32>(number) >> vec4<u32>(0u, 8u, 16u, 24u)) & vec4<u32>(255u);
}

// A sum of parts of 255, rounded to whole steps.
fn cover_share(sum: u32) -> u32 {
    return (sum + 127u) / 255u;
}

// The least and the most that lies in an area.
fn cover_amount(area: u32) -> vec2<u32> {
    let pair = cover.amounts[area >> 1u] >> ((area & 1u) * 16u);
    return vec2<u32>(pair & 255u, (pair >> 8u) & 255u);
}

// Matches cover_here. `back` is how many tiles before its light the quad lies.
fn cover_here(at: vec2<f32>, tiles: vec4<f32>, back: vec2<f32>, layer: u32) -> u32 {
    let point = at + LIGHT_NUDGE;
    let tile = clamp(floor(point), tiles.xy - back, tiles.zw - back - vec2<f32>(1.0));
    let steps = f32(COVER_TILE_STEPS);
    let on = vec2<u32>(clamp(floor((point - tile) * steps), vec2<f32>(0.0), vec2<f32>(steps)));
    let along = vec2<i32>(tile) + vec2<i32>(cover.place.xy);
    let room = vec2<i32>(cover.place.zw);
    // WebGL2 has no `select` of whole numbers by a vector.
    let texel = along - room * vec2<i32>(along >= room);
    let land = textureLoad(cover_land, texel, i32(layer), 0);
    let away = vec2<u32>(COVER_TILE_STEPS) - on;
    let weights = vec4<u32>(away.x * away.y, on.x * away.y, on.x * on.y, away.x * on.y);
    let half = COVER_TILE_STEPS * COVER_TILE_STEPS / 2u;
    let second = (dot(parts(land.x), weights) + half) >> 12u;
    let place = (dot(parts(land.y), weights) + half) >> 12u;
    let open = (dot(parts(land.z), weights) + half) >> 12u;
    let ends = (cover_amount(land.w & 255u) * (255u - second) + cover_amount(land.w >> 8u) * second
                + vec2<u32>(127u)) / 255u;
    return cover_share(cover_share(ends.x * (255u - place) + ends.y * place) * open);
}

// Matches covered: the colour of what lies at a point, and 1 if anything does.
fn covered(position: vec2<f32>, texel: vec4<f32>, uv: vec2<f32>, frame: vec4<f32>,
           rows: vec2<f32>, packed: u32, here: u32) -> vec4<f32> {
    let kind = cover.kinds[(packed & 15u) - 1u];
    // Its shares of patches, joints and grain follow `holds`.
    let shares = parts(kind.x);
    let lies = cover_share(here * shares.x);
    if (lies == 0u) {
        return vec4<f32>(0.0);
    }
    let cell = (cover.view.xy + vec2<u32>(position)) * 256u / cover.view.z;
    let across = cell.x >> 1u;
    var down = cell.y;
    switch ((packed >> 4u) & 3u) {
        case 0u: { down = down >> 1u; }
        case 2u: { down = down + across; }
        case 3u: { down = down - across; }
        default: {}
    }
    let patches = textureLoad(cover_pattern, vec2<i32>(vec2<u32>(across, down) & vec2<u32>(255u)), 0).x;
    let grain = textureLoad(cover_pattern, vec2<i32>(cell & vec2<u32>(255u)), 0).y;
    var joint = 0u;
    let joints = kind.z >> 24u;
    if (joints == COVER_JOINTS_DARK) {
        let color = vec3<u32>(texel.rgb);
        joint = (color.r * 77u + color.g * 150u + color.b * 29u) >> 8u;
    } else if (joints == COVER_JOINTS_ROWS) {
        let last = frame.zw - vec2<f32>(1.0);
        let point = min(floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(BELOW_ONE)) * frame.zw), last);
        joint = textureLoad(cover_rows, vec2<i32>(rows + point), 0).x;
    }
    let threshold = cover_share(patches * shares.y + joint * shares.z + grain * shares.w);
    if (lies <= threshold) {
        return vec4<f32>(0.0);
    }
    let over = lies - threshold;
    var tone = kind.z;
    if (over <= kind.y >> 24u) {
        tone = kind.y;
    } else if (over > COVER_DEEP) {
        tone = kind.w;
    }
    return vec4<f32>(vec3<f32>(parts(tone).xyz), 1.0);
}

// As colored for art alone, with what lies on it. Matches cover_quad_rgba8.
fn cover_colored(input: VertexOutput, light: vec4<f32>, light_at: vec2<f32>,
                 light_tiles: vec4<f32>, layer: vec2<u32>, rows: vec2<f32>) -> vec4<f32> {
    let uv = pixel_uv(input);
    let texel = sample_inside(uv, input.frame);
    var output = texel * input.color;
    var shade = 1.0;
    if ((input.flags & FLAG_SHADED) != 0u) {
        shade = input.shade.x;
        if ((input.flags & FLAG_HELD) != 0u) {
            let bounds = select(input.screen_rect.xy, input.uv, (input.flags & FLAG_ALIGNED) != 0u);
            shade = clamp(shade, bounds.x, bounds.y);
        }
    }
    let packed = layer.y >> 8u;
    var lies = vec4<f32>(0.0);
    if ((packed & 15u) != 0u) {
        let back = vec2<f32>(vec2<u32>(packed >> 6u, packed >> 7u) & vec2<u32>(1u));
        let here = cover_here(light_at, light_tiles, back, layer.x >> 8u);
        lies = covered(input.position.xy, texel, uv, input.frame, rows, packed, here);
    }
    if (lies.a > 0.0) {
        let bright = shade * light.rgb;
        let most = max(max(bright.r, max(bright.g, bright.b)), 1.0);
        output = vec4<f32>(lies.rgb * (bright / most), output.a);
    } else {
        output = vec4<f32>(output.rgb * shade * light.rgb, output.a);
    }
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

@fragment
fn fragment_cover(input: CoverVertexOutput) -> @location(0) vec4<f32> {
    var plain: VertexOutput;
    plain.position = input.position;
    plain.color = input.color;
    plain.uv = input.uv.xy;
    plain.effect = input.tone.x;
    plain.grayscale = input.tone.y;
    plain.flags = input.flags;
    plain.frame = input.frame;
    plain.screen_rect = input.screen_rect;
    plain.uv_rect = input.uv_rect;
    plain.shade = vec3<f32>(input.uv.z, 0.0, 0.0);
    let light = light_at_point(input.light_at, input.light_tiles, input.layer & vec2<u32>(255u));
    return marked(cover_colored(plain, light, input.light_at.xy, input.light_tiles, input.layer, input.tone.zw));
}

@fragment
fn fragment_cover_relief(input: CoverReliefVertexOutput) -> @location(0) vec4<f32> {
    var plain: VertexOutput;
    plain.position = input.position;
    plain.color = input.color;
    plain.uv = input.uv.xy;
    plain.effect = input.tone.x;
    plain.grayscale = input.tone.y;
    plain.flags = input.flags;
    plain.frame = input.frame;
    plain.screen_rect = input.screen_rect;
    plain.uv_rect = input.uv_rect;
    plain.shade = vec3<f32>(input.uv.z, 0.0, 0.0);
    let light = light_at_point(input.light_at, input.light_tiles, input.layer.xy & vec2<u32>(255u));
    let lean = map_at(pixel_uv(plain), input.frame.zw, vec2<f32>(input.layer.zw)) / 127.0;
    let off = vec3<f32>(lean, sqrt(max(1.0 - (lean.x * lean.x + lean.y * lean.y), 0.0)) - 1.0);
    let bent = vec3<f32>(bend(off, input.red), bend(off, input.green), bend(off, input.blue));
    return marked(cover_colored(plain, vec4<f32>(light.rgb * bent, light.a), input.light_at.xy,
                                input.light_tiles, input.layer.xy, input.tone.zw));
}

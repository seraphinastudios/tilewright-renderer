// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Models and pictures in space. Corners are worked out in whole numbers, exactly as
// `SolidSteps::corner` in tilewright-render-resources does, and pictures are read as
// `SolidPicture::read` does.

struct Frame {
  size: vec2<f32>,
  // From 0, crisp, to 1.
  calm: f32,
  // In 256ths, as `SolidReading::softness`.
  softness: f32,
  // `CameraSteps`: the ways to the right, down and nearer, then the lower and the
  // upper halves of the middle. Only x, y and z count.
  right: vec4<i32>,
  down: vec4<i32>,
  nearer: vec4<i32>,
  middle_low: vec4<u32>,
  middle_high: vec4<u32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
// The points of models that hold a pose, 1,024 in a row: the place in steps of
// 1/65,536 tile side, then the direction, 10 bits for each part.
@group(0) @binding(1) var points: texture_2d<u32>;
@group(1) @binding(0) var picture: texture_2d<f32>;

// Whether the picture may have holes. Without them a card can skip hidden pixels early.
override CUT_OUT: bool = true;

const HAS_PICTURE: u32 = 1u;
const REPEATS: u32 = 2u;
// It faces the other way when it is seen from behind.
const TURNS: u32 = 4u;
// Bits 8 to 15 are how many sizes the picture has, 16 to 23 how often it repeats.

struct Out {
  @builtin(position) at: vec4<f32>,
  @location(0) place: vec2<f32>,
  @location(1) shade: f32,
  @location(2) facing: vec3<f32>,
  @location(3) @interpolate(flat, either) tint: vec3<f32>,
  @location(4) @interpolate(flat, either) id_flags: vec2<u32>,
}

// Whole numbers of 64 bits: the lower half, then the upper one.

fn times(a: i32, b: i32) -> vec2<u32> {
  let x = u32(a);
  let y = u32(b);
  let x_low = x & 0xffffu;
  let x_high = x >> 16u;
  let y_low = y & 0xffffu;
  let y_high = y >> 16u;
  let first = x_low * y_low;
  let second = x_high * y_low + (first >> 16u);
  let third = x_low * y_high + (second & 0xffffu);
  var high = x_high * y_high + (second >> 16u) + (third >> 16u);
  if a < 0 { high -= y; }
  if b < 0 { high -= x; }
  return vec2((third << 16u) | (first & 0xffffu), high);
}

fn plus(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
  let low = a.x + b.x;
  return vec2(low, a.y + b.y + select(0u, 1u, low < a.x));
}

fn minus(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
  return vec2(a.x - b.x, a.y - b.y - select(0u, 1u, a.x < b.x));
}

fn along(way: vec3<i32>, place: vec3<i32>) -> vec2<u32> {
  return plus(plus(times(way.x, place.x), times(way.y, place.y)), times(way.z, place.z));
}

// One way of a turned thing: `way` across the ground, held against its sine and cosine.
fn turned(one: i32, cosine: i32, other: i32, sine: i32) -> i32 {
  let sum = plus(plus(times(one, cosine), times(other, sine)), vec2(1u << 29u, 0u));
  return i32((sum.y << 2u) | (sum.x >> 30u));
}

struct Thing {
  // In steps of 1/4,096 tile side.
  stands: vec3<i32>,
  // Sine and cosine.
  turn: vec2<i32>,
}

// Where a point of a thing is along one way of the camera.
fn reached(way: vec3<i32>, middle: vec2<u32>, thing: Thing, own: vec3<i32>) -> vec2<u32> {
  let stands = along(way, thing.stands);
  // 16 steps of the world for each.
  let place = minus(vec2(stands.x << 4u, (stands.y << 4u) | (stands.x >> 28u)), middle);
  let ways = vec3(
    turned(way.x, thing.turn.y, way.z, thing.turn.x),
    way.y,
    turned(way.z, thing.turn.y, -way.x, thing.turn.x),
  );
  return plus(along(ways, own), place);
}

// A corner in 1/256 pixel, then its depth from the middle in whole steps, and the
// 256ths left over. These are all of its bits, so nothing far away looks near.
fn corner(thing: Thing, own: vec3<i32>) -> vec4<i32> {
  let x = reached(frame.right.xyz, vec2(frame.middle_low.x, frame.middle_high.x), thing, own);
  let y = reached(frame.down.xyz, vec2(frame.middle_low.y, frame.middle_high.y), thing, own);
  let z = reached(frame.nearer.xyz, vec2(frame.middle_low.z, frame.middle_high.z), thing, own);
  return vec4(
    i32((x.y << 4u) | (x.x >> 28u)),
    i32((y.y << 4u) | (y.x >> 28u)),
    i32(z.y),
    i32(z.x >> 24u),
  );
}

fn in_picture(corner: vec2<i32>, depth: f32) -> vec4<f32> {
  let half = frame.size * 128.0;
  let at = (vec2<f32>(corner) - half) / half;
  return vec4(at.x, -at.y, depth, 1.0);
}

fn point_of(number: u32) -> vec4<u32> {
  return textureLoad(points, vec2(i32(number & 1023u), i32(number >> 10u)), 0);
}

struct ModelIn {
  @location(0) texture: vec2<u32>,
  // Only the third counts: the others are of the point at rest.
  @location(1) shade: vec4<f32>,
  @location(2) stands: vec3<i32>,
  @location(3) turn: vec2<i32>,
  @location(4) tint: vec3<f32>,
  // Where the points of its pose begin, the thing's identity, flags.
  @location(5) base_id_flags: vec3<u32>,
}

@vertex
fn vertex_model(in: ModelIn, @builtin(vertex_index) number: u32) -> Out {
  let point = point_of(in.base_id_flags.x + number);
  let flags = in.base_id_flags.z;
  let own = vec3<f32>(vec3(
    i32(point.w << 22u) >> 22u,
    i32(point.w << 12u) >> 22u,
    i32(point.w << 2u) >> 22u,
  ));
  let facing = own / max(length(own), 1.0);
  let turn = vec2<f32>(in.turn) / 1073741824.0;
  let at = corner(Thing(in.stands, in.turn), vec3<i32>(point.xyz));
  let depth = f32(at.z + 8388608) / 16777216.0 + f32(at.w) / 4294967296.0;
  var out: Out;
  out.at = in_picture(at.xy, depth);
  out.place = vec2<f32>(in.texture * ((flags >> 16u) & 255u)) / 65536.0;
  out.shade = in.shade.z;
  out.facing = vec3(
    facing.x * turn.y - facing.z * turn.x,
    facing.y,
    facing.x * turn.x + facing.z * turn.y,
  );
  out.tint = in.tint;
  out.id_flags = vec2(in.base_id_flags.y, flags);
  return out;
}

struct BoardIn {
  // Its four corners in 1/256 pixel.
  @location(0) x: vec4<i32>,
  @location(1) y: vec4<i32>,
  // Those that are drawn go from 0 to 1.
  @location(2) depth: vec4<f32>,
  // Where its upper and lower edges are in the picture.
  @location(3) rows: vec2<f32>,
  @location(4) facing: vec4<f32>,
  // Which of its two triangles show, 1 and 2.
  @location(5) id_flags_shown: vec3<u32>,
}

@vertex
fn vertex_board(in: BoardIn, @builtin(vertex_index) number: u32) -> Out {
  // The triangles 0, 1, 2 and 0, 2, 3.
  let second = number >= 3u;
  let which = select(select(number, 0u, number == 3u), number - 2u, number > 3u);
  let right = which == 1u || which == 2u;
  let upper = which >= 2u;
  var out: Out;
  out.at = in_picture(vec2(in.x[which], in.y[which]), in.depth[which]);
  if (in.id_flags_shown.z & select(1u, 2u, second)) == 0u {
    out.at = vec4(2.0, 2.0, 0.0, 1.0);
  }
  out.place = vec2(select(0.0, 1.0, right), select(in.rows.y, in.rows.x, upper));
  out.shade = 1.0;
  out.facing = in.facing.xyz;
  out.tint = vec3(1.0);
  out.id_flags = in.id_flags_shown.xy;
  return out;
}

// Colours are stored as sRGB and multiplied as light.

fn light_of(value: vec3<f32>) -> vec3<f32> {
  let x = value / 255.0;
  return select(pow((x + 0.055) / 1.055, vec3(2.4)), x / 12.92, x <= vec3(0.04045));
}

fn stored(light: vec3<f32>) -> vec3<f32> {
  let x = clamp(light, vec3(0.0), vec3(1.0));
  return select(1.055 * pow(x, vec3(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3(0.0031308));
}

// Reading a picture. The constants are explained in solid_picture.rs.

const NEAREST: f32 = 1.45;
const BORDER: f32 = 1.0 / 1024.0;
const HALF: f32 = 127.7;

fn held(texel: f32, side: i32, repeats: bool) -> i32 {
  let at = i32(texel);
  if repeats { return (at % side + side) % side; }
  return clamp(at, 0, side - 1);
}

fn texel(x: i32, y: i32, size: i32) -> vec4<f32> {
  let found = textureLoad(picture, vec2(x, y), size) * 255.0;
  return vec4(found.rgb * found.a, found.a);
}

struct Sized { size: i32, rest: f32 }

fn size_for(texels: f32, sizes: i32) -> Sized {
  var size = 0;
  var left = texels;
  while left >= 2.0 && size < sizes {
    left = left / 2.0;
    size++;
  }
  return Sized(size, clamp(left - 1.0, 0.0, 1.0));
}

fn soft(at: vec2<f32>, size: i32, repeats: bool) -> vec4<f32> {
  let sides = vec2<i32>(textureDimensions(picture, size));
  let place = at * vec2<f32>(sides) - 0.5;
  let low = floor(place);
  let part = place - low;
  let left = held(low.x, sides.x, repeats);
  let right = held(low.x + 1.0, sides.x, repeats);
  let top = held(low.y, sides.y, repeats);
  let bottom = held(low.y + 1.0, sides.y, repeats);
  return mix(
    mix(texel(left, top, size), texel(right, top, size), part.x),
    mix(texel(left, bottom, size), texel(right, bottom, size), part.x),
    part.y,
  );
}

// `right` and `down` are how many texels further the next pixel and the next row are.
fn read(at: vec2<f32>, right: vec2<f32>, down: vec2<f32>, flags: u32) -> vec4<f32> {
  let repeats = (flags & REPEATS) != 0u;
  let sizes = i32((flags >> 8u) & 255u);
  let across = right.x * right.x + down.x * down.x;
  let along = right.y * right.y + down.y * down.y;
  let both = right.x * right.y + down.x * down.y;
  let half = (across - along) / 2.0;
  let apart = sqrt(half * half + both * both);
  let longer = sqrt((across + along) / 2.0 + apart);
  var sum = vec4(0.0);
  if frame.calm < 1.0 {
    let sized = size_for(longer, sizes);
    let size = min(sized.size + select(0, 1, 1.0 + sized.rest >= NEAREST), sizes - 1);
    let sides = vec2<i32>(textureDimensions(picture, size));
    let place = floor(at * vec2<f32>(sides) + BORDER);
    let found = texel(held(place.x, sides.x, repeats), held(place.y, sides.y, repeats), size);
    sum += (1.0 - frame.calm) * found;
  }
  if frame.calm > 0.0 {
    let way = select(vec2(both, apart - half), vec2(half + apart, both), half >= 0.0);
    let size_of_way = length(way);
    let long = way / max(size_of_way, 1e-20) * sqrt(2.0 * apart);
    let area = abs(right.x * down.y - right.y * down.x);
    let shorter = select(0.0, area / max(longer, 1e-20), longer > 0.0);
    let whole = floor(frame.softness / 256.0);
    let softer = exp2(min(whole, 8.0)) * (1.0 + (frame.softness - whole * 256.0) / 256.0);
    let wide = max(max(shorter, longer / 4.0), 1.0) * softer;
    let sized = size_for(wide, sizes);
    let sides = vec2<f32>(textureDimensions(picture, 0));
    for (var number = 0; number < 4; number++) {
      let place = at + long * (f32(number) * 0.25 - 0.375) / sides;
      let share = frame.calm / 4.0;
      sum += share * (1.0 - sized.rest) * soft(place, min(sized.size, sizes - 1), repeats);
      if sized.rest > 0.0 {
        sum += share * sized.rest * soft(place, min(sized.size + 1, sizes - 1), repeats);
      }
    }
  }
  if sum.a > 0.0 { return vec4(sum.rgb / sum.a, sum.a); }
  return vec4(0.0);
}

// The art of a pixel, which is left out where the art has a hole.
fn art_of(in: Out) -> vec3<f32> {
  let texels = in.place * vec2<f32>(textureDimensions(picture, 0));
  let right = dpdx(texels);
  let down = dpdy(texels);
  let flags = in.id_flags.y;
  if (flags & HAS_PICTURE) == 0u { return vec3(255.0); }
  let art = read(in.place, right, down, flags);
  if CUT_OUT {
    if art.a < HALF { discard; }
  }
  return art.rgb;
}

@fragment
fn fragment_color(in: Out) -> @location(0) vec4<f32> {
  let art = art_of(in);
  return vec4(stored(light_of(art) * in.shade * in.tint), 1.0);
}

// Which thing it is, its depth, and which way it faces, a byte for each part.
@fragment
fn fragment_planes(in: Out, @builtin(front_facing) front: bool) -> @location(0) vec4<u32> {
  if CUT_OUT { _ = art_of(in); }
  let behind = !front && (in.id_flags.y & TURNS) != 0u;
  let size = length(in.facing);
  let facing = in.facing / max(size, 1e-20) * select(127.0, -127.0, behind);
  let bytes = vec3<u32>(vec3<i32>(round(select(vec3(0.0), facing, size > 0.0))) & vec3(255));
  let depth = u32(round(in.at.z * 16777216.0));
  return vec4(in.id_flags.x, depth, bytes.x | (bytes.y << 8u) | (bytes.z << 16u), 0u);
}

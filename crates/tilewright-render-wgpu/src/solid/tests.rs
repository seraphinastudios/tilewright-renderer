// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Whole pictures are compared, and nobody wants to read one.
#![allow(clippy::manual_assert_eq)]

use super::{Frame, Instance, POINT_BYTES, SolidPasses, new_frame, shelf::Shelf};
use crate::{WgpuRenderer, smooth::tests::present, tests::open_renderer};
use bytemuck::bytes_of;
use std::{borrow::Cow, collections::HashSet, sync::Arc};
use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::{
    DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES, MAXIMUM_MODEL_BYTES, MIDDLE_DEPTH, Model,
    ModelParts, ResourceProvider, ResourceRequest, SolidView, turn_steps,
};
use tilewright_render_testkit::{
    CoverView, FakeResourceProvider, ReferenceRenderer, SolidCase, SolidCases, SolidDifference,
    SolidStreet, cover_provider, cover_world_scene, digest_of, graded_bloom_world_scene,
    offscreen_target, seen_from, solid_scene, solid_world, solid_world_provider, synthetic_scene,
    texture_envelope, world_provider,
};
use tilewright_scene::{
    Bloom, Grade, Layer, MAXIMUM_SCALE, MAXIMUM_TILT, Quad, ResourceId, SceneBundle, SceneLimits,
    SemanticId, SolidArt, SolidCamera, SolidMarks, SolidModel, SolidReading, SolidScene,
    SolidSprite, SolidThing, Stands, TextureRect, Vignette,
};

const SIZE: [u32; 2] = [240, 160];

/// The card and the reference side by side.
struct Beside {
    card: WgpuRenderer,
    reference: ReferenceRenderer,
}

impl Beside {
    /// `None` without a card.
    fn new() -> Option<Self> {
        let target = offscreen_target(SIZE[0], SIZE[1]);
        let Ok(card) = open_renderer(target) else {
            eprintln!("skipping solid worlds: no supported adapter");
            return None;
        };
        eprintln!("{:?}", card.adapter());
        Some(Self {
            card,
            reference: ReferenceRenderer::new(target).unwrap(),
        })
    }

    fn draw(
        &mut self,
        scene: &SceneBundle,
        resources: Arc<impl ResourceProvider + 'static>,
    ) -> [Result<FrameOutput, Error>; 2] {
        let request = RenderRequest { scene, resources };
        [
            self.reference.render(request.clone()),
            self.card.render(request),
        ]
    }

    fn compare(
        &mut self,
        scene: &SceneBundle,
        resources: Arc<impl ResourceProvider + 'static>,
    ) -> SolidDifference {
        let [truth, shown] = self.draw(scene, resources).map(Result::unwrap);
        let mut found = SolidDifference::default();
        found.add(&truth, &shown);
        found
    }
}

fn alone(solid: SolidScene) -> SceneBundle {
    solid_scene(solid, SIZE[0], SIZE[1]).unwrap()
}

/// Surfaces that cross do so in few pixels. Were the order at equal depth another one,
/// there would be thousands.
fn few_ties(found: &SolidDifference) -> bool {
    found.share(found.tied) <= 0.01
}

#[test]
fn a_solid_world_is_that_of_the_reference() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let resources = solid_world_provider().unwrap();
    for (name, calm, softness) in [("crisp", 0, 0), ("between", 128, 100), ("calm", 256, 0)] {
        let mut all = SolidDifference::default();
        for number in 0..200 {
            let mut solid = seen_from(solid_world().unwrap(), number);
            solid.reading = SolidReading { calm, softness };
            all.join(&beside.compare(&alone(solid), resources.clone()));
        }
        eprintln!("{name}: {all}");
        assert!(all.is_near() && few_ties(&all), "{name}: {all}");
    }
}

#[test]
fn scenes_made_by_chance_are_those_of_the_reference() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let street = SolidStreet::new().unwrap();
    let mut all = SolidDifference::default();
    for seed in 0..300 {
        let found = beside.compare(&alone(street.by_chance(seed)), street.provider());
        assert!(found.worst <= 2.0 && found.foreign == 0, "{seed}: {found}");
        all.join(&found);
    }
    eprintln!("by chance: {all}");
    // Nearly all of the ties are one picture that lies in the ground's own plane.
    assert!(all.is_near() && all.share(all.tied) < 1.0, "{all}");
}

#[test]
fn who_stands_before_whom_is_as_in_the_reference() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    for pictures in [true, false] {
        let mut cases = SolidCases::new();
        for case in SolidCase::all() {
            let solid = cases.scene(&case, pictures).unwrap();
            let mut all = SolidDifference::default();
            for number in 0..64 {
                let scene = alone(seen_from(solid.clone(), number));
                all.join(&beside.compare(&scene, cases.provider()));
            }
            let what = format!("{}, pictures {pictures}: {all}", case.name);
            eprintln!("{what}");
            assert!(all.is_near() && few_ties(&all), "{what}");
        }
    }
}

#[test]
fn sprites_of_one_frame_keep_their_own_sides() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let mut cases = SolidCases::new();
    let all = SolidCase::all();
    let painting = all.iter().find(|case| case.name == "painting").unwrap();
    let mut solid = cases.scene(painting, true).unwrap();
    let hung = |sprite: &&SolidSprite| matches!(sprite.stands, Stands::OnWall { .. });
    let sprite = *solid.sprites.iter().find(hung).unwrap();
    let Stands::OnWall { side } = sprite.stands else {
        unreachable!()
    };
    // Nothing else, so that the back of the painting is in sight.
    solid.things.clear();
    solid.sprites = (1..)
        .zip([Stands::Along { side, back: 0 }, sprite.stands, Stands::Flat])
        .map(|(id, stands)| SolidSprite {
            semantic_id: SemanticId(id),
            place: [
                sprite.place[0] + 4_096 * i32::try_from(id).unwrap(),
                sprite.place[1],
                sprite.place[2],
            ],
            stands,
            ..sprite
        })
        .collect();
    let mut found = SolidDifference::default();
    for number in 0..64 {
        let scene = alone(seen_from(solid.clone(), number));
        found.join(&beside.compare(&scene, cases.provider()));
    }
    assert!(found.is_near() && found.pixels > 1_000, "{found}");
}

#[test]
fn a_sprite_with_a_corner_too_far_away_is_left_out() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let (width, height) = (8_192, 4);
    let texels = vec![[200, 100, 50, 255]; (width * height) as usize];
    let (bytes, digest) = texture_envelope(width, height, &texels);
    let resources = Arc::new(FakeResourceProvider::default());
    resources.insert(ResourceId(1), 1, bytes).unwrap();
    let camera = SolidCamera {
        middle: [0; 3],
        scale: MAXIMUM_SCALE,
        ..SolidStreet::camera(SolidArt::ISOMETRIC.turn)
    };
    let mut shown = |width, foot| {
        let solid = SolidScene {
            camera,
            things: Vec::new(),
            models: Vec::new(),
            // One texel for a tile side.
            art: SolidArt {
                scale: 1 << 22,
                ..SolidArt::ISOMETRIC
            },
            sprites: vec![SolidSprite {
                semantic_id: SemanticId(1),
                part: 0,
                texture: (ResourceId(1), 1, digest),
                frame: TextureRect::whole(width, height),
                foot: [foot, 2],
                place: [0; 3],
                stands: Stands::Free { back: 0 },
                rank: 0,
                marks: SolidMarks::default(),
            }],
            ..solid_world().unwrap()
        };
        beside
            .draw(&alone(solid), resources.clone())
            .map(|frame| frame.unwrap().semantic_ids.contains(&1))
    };
    // Seen from each of its ends, where one half or the other is thinner than a pixel.
    for end in [0, 1] {
        assert_eq!(shown(1_024, end * 1_024), [true; 2]);
        assert_eq!(shown(8_192, end * 8_192), [false; 2]);
    }
}

/// Seen almost level, the part of a tall sprite that lies on the ground reaches many
/// thousands of tile sides away. Where it shows, it must still lie in its own plane.
#[test]
fn tall_sprites_are_right_when_seen_almost_level() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let (width, height) = (96, 1_024);
    let texels = vec![[200, 100, 50, 255]; (width * height) as usize];
    let (bytes, digest) = texture_envelope(width, height, &texels);
    let resources = Arc::new(FakeResourceProvider::default());
    resources.insert(ResourceId(1), 1, bytes).unwrap();
    let side = SolidArt::ISOMETRIC.turn.wrapping_add(1 << 15);
    for tilt in [1, 2, 5] {
        let mut all = SolidDifference::default();
        for number in 0..24_u16 {
            // Each on a ground of its own, so that no two lie in one plane.
            let sprites = (0..4_u8).map(|at| {
                let turn = f64::from(number) * 0.7 + f64::from(at) * 1.9;
                #[allow(clippy::cast_possible_truncation)]
                let [east, south] = [turn.sin(), turn.cos()].map(|part| (part * 5_000.0) as i32);
                SolidSprite {
                    semantic_id: SemanticId(u32::from(at) + 1),
                    part: 0,
                    texture: (ResourceId(1), 1, digest),
                    frame: TextureRect::whole(width, height),
                    foot: [48, 1_004],
                    place: [east, i32::from(at) * 300 - 1_500, south],
                    stands: Stands::Along { side, back: 500 },
                    rank: at,
                    marks: SolidMarks::default(),
                }
            });
            let solid = SolidScene {
                camera: SolidCamera {
                    middle: [0; 3],
                    tilt,
                    ..SolidStreet::camera(number.wrapping_mul(40_503))
                },
                things: Vec::new(),
                models: Vec::new(),
                sprites: sprites.collect(),
                ..solid_world().unwrap()
            };
            all.join(&beside.compare(&alone(solid), resources.clone()));
        }
        eprintln!("tilt {tilt}: {all}");
        assert!(all.worst <= 2.0 && all.foreign == 0, "{tilt}: {all}");
    }
}

#[test]
fn the_interface_gets_what_a_solid_world_leaves_of_the_memory() {
    let Ok(mut card) = open_renderer(offscreen_target(SIZE[0], SIZE[1])) else {
        eprintln!("skipping memory: no supported adapter");
        return;
    };
    let scene = with_sign(alone(solid_world().unwrap()));
    let resources = solid_world_provider().unwrap();
    let (_, first) = card.load_solid(&scene, resources.as_ref()).unwrap();
    // It costs the same when all of it is there already.
    let (_, mut charged) = card.load_solid(&scene, resources.as_ref()).unwrap();
    assert!(first.requests > 0 && charged.requests == 0);
    assert_eq!(
        (first.bytes, &first.textures),
        (charged.bytes, &charged.textures)
    );
    // Models as their files, and each texture once, however many surfaces show it.
    let solid = scene.solid().unwrap();
    let textures: HashSet<_> = solid.textures().collect();
    let size = |(id, revision, digest)| {
        let request = ResourceRequest {
            id,
            revision,
            digest,
            maximum_bytes: 1 << 24,
        };
        resources.load(request).unwrap().bytes().len() as u64
    };
    let models: HashSet<_> = solid.models.iter().map(|named| named.model).collect();
    let files: u64 = models.into_iter().map(size).sum();
    let pixels: u64 = textures.iter().map(|key| size(*key) - 12).sum();
    assert_eq!(charged.bytes, files + pixels);
    assert_eq!(charged.textures, textures);
    // The sign shows a texture that is paid for.
    let most = DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES;
    charged.bytes = most;
    assert!(
        card.prepare_sprites(&scene, resources.as_ref(), &charged)
            .is_ok()
    );
    // Were it not, there would be no room, or just enough.
    let sign = scene.quads()[0].texture();
    charged.textures.remove(&sign);
    for (room, fits) in [(size(sign) - 13, false), (size(sign) - 12, true)] {
        charged.bytes = most - room;
        let prepared = card.prepare_sprites(&scene, resources.as_ref(), &charged);
        assert_eq!(prepared.is_ok(), fits);
    }
}

#[test]
fn a_frame_shown_or_read_back_counts_its_solid_world_with_its_interface() {
    let Ok(mut card) = open_renderer(offscreen_target(SIZE[0], SIZE[1])) else {
        eprintln!("skipping memory of frames: no supported adapter");
        return;
    };
    // Thirty-two of these are all the memory a scene may take.
    let (bytes, digest) = texture_envelope(2_048, 1_024, &vec![[255; 4]; 2_048 * 1_024]);
    let resources = solid_world_provider().unwrap();
    resources.insert(ResourceId(1_000), 1, bytes).unwrap();
    let quad = synthetic_scene(SIZE[0], SIZE[1]).unwrap().quads()[0];
    let signs = |count| {
        (0..count).map(move |number| Quad {
            layer: Layer::Interface,
            semantic_id: SemanticId(900 + number),
            painter_order: number,
            resource_id: ResourceId(1_000 + u64::from(number)),
            resource_revision: 1,
            resource_digest: digest,
            ..quad
        })
    };
    let mut draw = |count| {
        let world = alone(solid_world().unwrap());
        let scene = world.with_overlay(signs(count), SceneLimits::default());
        let request = RenderRequest {
            scene: &scene.unwrap(),
            resources: resources.clone(),
        };
        // It has no picture to show, which it finds out after all is loaded.
        let shown = card.encode_presented(&request, crate::OUTPUT_FORMAT, |_| {
            Err::<((), wgpu::TextureView), _>(Error::SurfaceUnavailable)
        });
        let results = [shown.err(), card.render(request).err()];
        if count == 1 {
            // The card has the others too: one picture under many names.
            let sign = card.textures.values().next().unwrap().again();
            let others = signs(32).skip(1);
            card.textures
                .extend(others.map(|other| (other.texture(), sign.again())));
            card.texture_bytes *= 32;
        }
        results
    };
    assert_eq!(draw(1), [Some(Error::SurfaceUnavailable), None]);
    assert_eq!(draw(31), [Some(Error::SurfaceUnavailable), None]);
    assert_eq!(
        draw(32),
        [Some(Error::LimitExceeded), Some(Error::LimitExceeded)]
    );
}

/// Draws a dot for each point of each thing, whose value is what `corner` gives.
const CORNERS: &str = "
struct Dot {
  @builtin(position) at: vec4<f32>,
  @location(0) @interpolate(flat, either) corner: vec4<i32>,
}

@vertex
fn vertex_dot(
  @location(2) stands: vec3<i32>,
  @location(3) turn: vec2<i32>,
  @builtin(vertex_index) number: u32,
  @builtin(instance_index) row: u32,
) -> Dot {
  let at = (vec2(f32(number), f32(row)) + 0.5) / 128.0 - 1.0;
  let own = vec3<i32>(point_of(number).xyz);
  return Dot(vec4(at.x, -at.y, 0.5, 1.0), corner(Thing(stands, turn), own));
}

@fragment
fn fragment_dot(in: Dot) -> @location(0) vec4<i32> {
  return in.corner;
}
";

/// Points in one row and things in one picture.
const DOTS: u32 = 256;

#[allow(clippy::too_many_lines)] // One pipeline, from its shader to its picture.
fn corners_of(
    card: &WgpuRenderer,
    passes: &SolidPasses,
    frame: &Frame,
    instances: &[Instance],
) -> Vec<[i32; 4]> {
    let source = include_str!("../solid.wgsl").to_owned() + CORNERS;
    let shader = card
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(Cow::Owned(source)),
        });
    let format = wgpu::TextureFormat::Rgba32Sint;
    let pipeline = card
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&passes.layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_dot"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &Instance::ATTRIBUTES,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::PointList,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_dot"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
    card.queue.write_buffer(&passes.view, 0, bytes_of(frame));
    let buffer = |size, usage| {
        card.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let sent = bytemuck::cast_slice(instances);
    let vertices = buffer(
        sent.len() as u64,
        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    );
    card.queue.write_buffer(&vertices, 0, sent);
    let size = wgpu::Extent3d {
        width: DOTS,
        height: DOTS,
        depth_or_array_layers: 1,
    };
    let target = super::create_target(&card.device, size, format, wgpu::TextureUsages::COPY_SRC);
    let row = DOTS * 16;
    let found = buffer(
        u64::from(row * DOTS),
        wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
    );
    let mut encoder = card
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..wgpu::RenderPassDescriptor::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &passes.binding, &[]);
        pass.set_bind_group(1, &passes.blank, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.draw(0..DOTS, 0..u32::try_from(instances.len()).unwrap());
    }
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &found,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        size,
    );
    card.queue.submit([encoder.finish()]);
    found
        .slice(..)
        .map_async(wgpu::MapMode::Read, Result::unwrap);
    card.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let mapped = found.slice(..).get_mapped_range().unwrap();
    let corners = bytemuck::pod_collect_to_vec::<u8, [i32; 4]>(&mapped);
    drop(mapped);
    corners
}

#[test]
fn corners_are_those_of_the_reference_bit_by_bit() {
    let Ok(card) = open_renderer(offscreen_target(16, 16)) else {
        eprintln!("skipping corners: no supported adapter");
        return;
    };
    eprintln!("{:?}", card.adapter());
    let passes = SolidPasses::new(&card.device);
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut any = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        #[allow(clippy::cast_possible_truncation)]
        let low = (state >> 16) as u32;
        low
    };
    // From near to as far as a number can be, on both sides.
    let mut spread = |most: u32| {
        let value = any() >> (any() % 31).max(32 - most);
        let value = i32::try_from(value).unwrap_or(i32::MAX);
        if any() % 2 == 0 { value } else { -value }
    };
    let mut points: Vec<[i32; 3]> = (0..DOTS - 4)
        .map(|_| [0; 3].map(|_: i32| spread(22)))
        .collect();
    // The largest that a posed point can be, and the smallest.
    let most = 1 << 22;
    points.extend([[most; 3], [-most; 3], [most, -most, most], [0; 3]]);
    let packed: Vec<_> = points
        .iter()
        .map(|own| super::packed_point((*own, [0.0, 127.0, 0.0])))
        .collect();
    passes.write_points(&card.queue, 0, &packed);
    let (mut same, mut left_out) = (0_u64, 0);
    for round in 0..24_i32 {
        let camera = SolidCamera {
            middle: [0; 3].map(|_: i32| spread(31)),
            turn: u16::try_from(spread(16).unsigned_abs()).unwrap(),
            tilt: match round % 4 {
                0 => 0,
                1 => MAXIMUM_TILT,
                _ => u16::try_from(spread(16).unsigned_abs()).unwrap() % MAXIMUM_TILT,
            },
            scale: match round % 3 {
                0 => MAXIMUM_SCALE,
                _ => (spread(31).unsigned_abs() % MAXIMUM_SCALE).max(1),
            },
        };
        let size = [[1, 1], [1_920, 1_080], [8_191, 4_097]][usize::try_from(round % 3).unwrap()];
        let view = SolidView::new(&camera, size[0], size[1]);
        let solid = SolidScene {
            camera,
            ..solid_world().unwrap()
        };
        let things: Vec<_> = (0..DOTS)
            .map(|number| {
                let around = |axis: usize| camera.middle[axis];
                let place = [0, 1, 2].map(|axis| {
                    // Near the camera or anywhere.
                    let far = if number % 4 == 0 { 31 } else { 18 };
                    around(axis).saturating_add(spread(far))
                });
                (place, u16::try_from(spread(16).unsigned_abs()).unwrap())
            })
            .collect();
        let instances: Vec<_> = things
            .iter()
            .map(|(place, turn)| Instance {
                place: *place,
                turn: turn_steps(*turn),
                tint: [1.0; 3],
                base: 0,
                id: 0,
                flags: 0,
            })
            .collect();
        let found = corners_of(&card, &passes, &new_frame(&solid, &view, size), &instances);
        for ((place, turn), found) in things.iter().zip(found.chunks(DOTS as usize)) {
            let steps = view.steps(*place, *turn);
            assert_eq!(steps.is_ok(), view.shows(*place));
            let Ok(steps) = steps else {
                left_out += 1;
                continue;
            };
            for (own, found) in points.iter().zip(found) {
                let truth = steps.corner(*own);
                let depth = truth.depth.div_euclid(256) - MIDDLE_DEPTH;
                assert_eq!(
                    [truth.x, truth.y, depth, truth.depth.rem_euclid(256)],
                    found.map(i64::from),
                    "{place:?} {own:?} {camera:?}"
                );
                same += 1;
            }
        }
    }
    eprintln!("{same} corners are the same, {left_out} things are too far away");
    assert!(same > 1_000_000 && left_out > 10, "{same} {left_out}");
}

#[test]
fn things_far_away_are_left_out() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let mut solid = solid_world().unwrap();
    solid.camera.middle = [0; 3];
    let near = alone(solid.clone());
    let [truth, shown] = beside
        .draw(&near, solid_world_provider().unwrap())
        .map(Result::unwrap);
    // What is worked out with too few bits comes out near the middle of the world.
    let ends = [i32::MIN, 0, i32::MAX];
    for (part, at) in (0_u16..).zip(1..27) {
        let place = [at / 9, at / 3 % 3, at % 3].map(|end| ends[end]);
        if place != [0; 3] {
            solid.things.push(SolidThing {
                semantic_id: SemanticId(900),
                part,
                place,
                ..solid.things[2]
            });
        }
    }
    // Seen from the south at 64 pixels for a tile side, this one is 2^60 steps to the
    // right, and the lower bits of that are those of the middle of the picture.
    solid.camera = SolidCamera {
        middle: [0; 3],
        turn: 0,
        tilt: 0,
        scale: 64 << 22,
    };
    let whole = SolidScene {
        things: vec![SolidThing {
            place: [1 << 30, 0, 0],
            ..solid.things[2]
        }],
        ..solid.clone()
    };
    let [truth_whole, shown_whole] = beside
        .draw(&alone(whole), solid_world_provider().unwrap())
        .map(Result::unwrap);
    assert!(truth_whole.semantic_ids.iter().all(|id| *id == 0));
    assert!(shown_whole.semantic_ids.iter().all(|id| *id == 0));
    solid.camera = near.solid().unwrap().camera;
    let far = alone(solid);
    let [truth_far, shown_far] = beside
        .draw(&far, solid_world_provider().unwrap())
        .map(Result::unwrap);
    assert!(truth_far.semantic_ids == truth.semantic_ids);
    assert!(shown_far.semantic_ids == shown.semantic_ids);
    assert!(shown_far.rgba8 == shown.rgba8);
}

type Change<'a> = &'a dyn Fn(&mut SolidScene);

/// What both say, which is the same.
fn refused(
    beside: &mut Beside,
    solid: SolidScene,
    resources: Arc<impl ResourceProvider + 'static>,
) -> String {
    let [truth, shown] = beside.draw(&alone(solid), resources);
    let (Err(truth), Err(shown)) = (truth, shown) else {
        panic!("drawn");
    };
    assert_eq!(truth, shown);
    truth.to_string()
}

#[test]
fn what_the_reference_refuses_the_card_refuses_too() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let cases: [(Change<'_>, &str); 10] = [
        (&|solid| solid.things[0].pose = 1, "no poses"),
        (&|solid| solid.things[0].body = Some(3), "only a piece"),
        (&|solid| solid.things[4].body = Some(3), "only a piece"),
        (&|solid| solid.things[4].pose = 13, "no such pose"),
        (&|solid| solid.things[5].body = None, "needs a body"),
        (&|solid| solid.things[5].body = Some(2), "wrong-skeleton"),
        (&|solid| solid.models[2].textures.clear(), "one texture"),
        (&|solid| solid.models[0].textures[0] = None, "no texture"),
        (&|solid| solid.models[2].model.1 = 2, "NotFound"),
        // The first thing that is wrong is the one that is told.
        (
            &|solid| {
                solid.things[4].pose = 13;
                solid.models[2].model.1 = 2;
            },
            "NotFound",
        ),
    ];
    // What is on the card already makes no difference.
    for _ in 0..2 {
        for (change, expected) in cases {
            let mut solid = solid_world().unwrap();
            change(&mut solid);
            let text = refused(&mut beside, solid, solid_world_provider().unwrap());
            assert!(text.contains(expected), "{text}");
        }
        let scene = alone(solid_world().unwrap());
        let drawn = beside.compare(&scene, solid_world_provider().unwrap());
        assert!(drawn.is_near(), "{drawn}");
    }
    let mut cases = SolidCases::new();
    let mut solid = cases.scene(&SolidCase::all()[0], true).unwrap();
    solid.sprites[0].frame.x = 1;
    refused(&mut beside, solid, cases.provider());
    // More triangles than a scene may have: 3,024 each.
    let street = SolidStreet::new().unwrap();
    let camera = SolidStreet::camera(0);
    let mut solid = street.scene(1, 0, camera);
    let person = *solid.things.last().unwrap();
    solid.things = (0..1_400)
        .map(|part| SolidThing { part, ..person })
        .collect();
    let error = refused(&mut beside, solid.clone(), street.provider());
    assert_eq!(error, Error::LimitExceeded.to_string());
    // Room for 16 more, and a sprite counts as six. The pose is refused later.
    solid.things.truncate(1_387);
    solid.things[0].pose = u16::MAX;
    let sprite = SolidCases::new()
        .scene(&SolidCase::all()[0], true)
        .unwrap()
        .sprites[0];
    for (count, expected) in [(2, "no such pose"), (3, "LimitExceeded")] {
        solid.sprites = (0..count)
            .map(|part| SolidSprite { part, ..sprite })
            .collect();
        let error = refused(&mut beside, solid.clone(), street.provider());
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn only_what_changes_is_sent() {
    let Ok(mut card) = open_renderer(offscreen_target(SIZE[0], SIZE[1])) else {
        eprintln!("skipping what is sent: no supported adapter");
        return;
    };
    let street = SolidStreet::new().unwrap();
    let mut draw = |step, turn| {
        let scene = alone(street.scene(20, step, SolidStreet::camera(turn)));
        let request = RenderRequest {
            scene: &scene,
            resources: street.provider(),
        };
        let metrics = card.render(request).unwrap().metrics;
        (metrics.uploaded_bytes, metrics.poses_made)
    };
    let view = size_of::<Frame>() as u64;
    // The 60 stairs have two surfaces each.
    let list = 340 * size_of::<Instance>() as u64;
    // 64 rings of 24 points for each person, all in different poses.
    let poses = 20 * 1_536 * u64::from(POINT_BYTES);
    let (all, made) = draw(0, 0);
    assert!(all > view + list + poses, "{all}");
    assert_eq!(made, 24);
    assert_eq!(draw(0, 0), (0, 0));
    // Only the camera turns.
    assert_eq!(draw(0, 9_000), (view, 0));
    // Only people move. Poses that somebody had before are there.
    let (sent, made) = draw(1, 9_000);
    assert!(made > 0 && made <= 20, "{made}");
    assert_eq!(sent, list + made * 1_536 * u64::from(POINT_BYTES));
    for step in 2..64 {
        draw(step, 9_000);
    }
    assert_eq!(draw(64, 9_000), (list, 0));
}

/// wgpu keeps what is sent until the next frame that draws, so poses that change while a
/// window is hidden would pile up.
#[test]
fn a_frame_that_is_not_drawn_works_out_no_poses() {
    let Ok(mut card) = open_renderer(offscreen_target(SIZE[0], SIZE[1])) else {
        eprintln!("skipping frames that are not drawn: no supported adapter");
        return;
    };
    let street = SolidStreet::new().unwrap();
    let scene = alone(street.scene(20, 0, SolidStreet::camera(0)));
    let request = RenderRequest {
        scene: &scene,
        resources: street.provider(),
    };
    let hidden = card.encode_presented(&request, crate::OUTPUT_FORMAT, |_| {
        Err::<((), wgpu::TextureView), _>(Error::SurfaceUnavailable)
    });
    assert!(matches!(hidden, Err(Error::SurfaceUnavailable)));
    assert_eq!(card.render(request).unwrap().metrics.poses_made, 24);
}

/// Another model than that of the test world, under a name of its own.
fn changed_model(
    resources: &FakeResourceProvider,
    named: &SolidModel,
    change: impl FnOnce(&mut ModelParts),
) -> SolidModel {
    let (id, revision, digest) = named.model;
    let request = ResourceRequest {
        id,
        revision,
        digest,
        maximum_bytes: MAXIMUM_MODEL_BYTES,
    };
    let mut parts = Model::read(resources.load(request).unwrap().bytes())
        .unwrap()
        .parts();
    change(&mut parts);
    let bytes = Model::make(&parts).unwrap().bytes().to_vec();
    let model = (ResourceId(990), 1, digest_of(&bytes));
    resources.insert(model.0, model.1, bytes).unwrap();
    SolidModel {
        model,
        textures: vec![None; parts.surfaces.len()],
    }
}

#[test]
fn a_piece_takes_the_pose_of_its_own_body() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let resources = solid_world_provider().unwrap();
    let mut solid = solid_world().unwrap();
    // The same bones in other poses, so that the sleeve fits both.
    let other = changed_model(&resources, &solid.models[3], |parts| parts.poses.reverse());
    solid.models.push(other);
    let [arm, sleeve] = [solid.things[4], solid.things[5]];
    let place = [arm.place[0] + 6_144, arm.place[1], arm.place[2]];
    let semantic_id = SemanticId(8);
    solid.things.extend([
        SolidThing {
            semantic_id,
            place,
            model: 6,
            ..arm
        },
        SolidThing {
            semantic_id,
            place,
            body: Some(6),
            ..sleeve
        },
    ]);
    let found = beside.compare(&alone(solid), resources);
    assert!(found.is_near(), "{found}");
}

#[test]
fn a_body_without_shapes_shows_nothing_but_its_pieces() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let resources = solid_world_provider().unwrap();
    let mut solid = solid_world().unwrap();
    solid.models[3] = changed_model(&resources, &solid.models[3], |parts| {
        parts.levels.clear();
        parts.surfaces.clear();
        parts.points.clear();
        parts.weights.clear();
        parts.corners.clear();
    });
    // The arm and its sleeve have one identity.
    solid.things[4].semantic_id = SemanticId(8);
    let [truth, shown] = beside.draw(&alone(solid), resources).map(Result::unwrap);
    let mut found = SolidDifference::default();
    found.add(&truth, &shown);
    assert!(found.is_near(), "{found}");
    assert!(truth.semantic_ids.contains(&4) && !truth.semantic_ids.contains(&8));
}

#[test]
fn a_world_with_too_many_points_is_refused_before_anything_is_drawn() {
    let Ok(mut card) = open_renderer(offscreen_target(SIZE[0], SIZE[1])) else {
        eprintln!("skipping too many points: no supported adapter");
        return;
    };
    let street = SolidStreet::new().unwrap();
    let draw = |card: &mut WgpuRenderer, people| {
        let scene = alone(street.scene(people, 0, SolidStreet::camera(0)));
        card.render(RenderRequest {
            scene: &scene,
            resources: street.provider(),
        })
    };
    let wide = draw(&mut card, 20).unwrap();
    // Room for the street and four people.
    card.solid.as_mut().unwrap().shelf = Shelf::new(7 * 1_024);
    let Err(Error::Resource(text)) = draw(&mut card, 20) else {
        panic!("drawn");
    };
    assert!(
        text.contains("more points than the graphics card keeps"),
        "{text}"
    );
    let few = draw(&mut card, 2).unwrap();
    card.solid.as_mut().unwrap().shelf = Shelf::new(super::ROW * super::ROWS);
    assert!(draw(&mut card, 2).unwrap().rgba8 == few.rgba8);
    assert!(draw(&mut card, 20).unwrap().rgba8 == wide.rgba8);
}

/// A sign over a quarter of the picture.
fn with_sign(scene: SceneBundle) -> SceneBundle {
    let picture = scene.solid().unwrap().textures().next().unwrap();
    let sign = Quad {
        layer: Layer::Interface,
        semantic_id: SemanticId(900),
        depth: 7,
        resource_id: picture.0,
        resource_revision: picture.1,
        resource_digest: picture.2,
        ..synthetic_scene(SIZE[0], SIZE[1]).unwrap().quads()[0]
    };
    scene.with_overlay([sign], SceneLimits::default()).unwrap()
}

#[test]
fn a_solid_world_is_finished_under_the_interface() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let bare = || alone(solid_world().unwrap());
    let grade = Grade {
        tint: [1.0, 0.6, 0.2],
        contrast: 1.2,
        saturation: 0.5,
    };
    let bloom = Bloom {
        threshold: 0.4,
        strength: 0.8,
        radius: 12.0,
    };
    let vignette = Vignette {
        center: [120.0, 80.0],
        radius: [90.0, 60.0],
        clear: 0.4,
        tint: [0.2, 0.3, 0.6],
        grayscale: 0.5,
    };
    let finished = || {
        bare()
            .with_grade(Some(grade))
            .and_then(|scene| scene.with_bloom(Some(bloom)))
            .and_then(|scene| scene.with_vignette(Some(vignette)))
            .unwrap()
    };
    let scenes = [bare(), finished(), with_sign(bare()), with_sign(finished())];
    for (number, scene) in scenes.iter().enumerate() {
        let [truth, shown] = beside
            .draw(scene, solid_world_provider().unwrap())
            .map(Result::unwrap);
        let mut found = SolidDifference::default();
        found.add(&truth, &shown);
        assert!(found.is_near() && few_ties(&found), "{number}: {found}");
        assert_eq!(truth.depth, shown.depth, "{number}");
        assert_eq!(truth.coverage, shown.coverage, "{number}");
        assert_eq!(shown.semantic_ids.contains(&900), number > 1);
    }
}

#[test]
fn painted_and_solid_worlds_take_turns() {
    let Ok(mut card) = open_renderer(offscreen_target(SIZE[0], SIZE[1])) else {
        eprintln!("skipping turns: no supported adapter");
        return;
    };
    let draw = |card: &mut WgpuRenderer, solid: bool, [width, height]: [u32; 2]| {
        if solid {
            let scene = solid_scene(solid_world().unwrap(), width, height).unwrap();
            let resources = solid_world_provider().unwrap();
            card.render(RenderRequest {
                scene: &scene,
                resources,
            })
        } else {
            let scene = graded_bloom_world_scene(width, height).unwrap();
            let resources = world_provider().unwrap();
            card.render(RenderRequest {
                scene: &scene,
                resources,
            })
        }
        .unwrap()
    };
    let targets = |card: &WgpuRenderer| card.metrics().target_allocation_bytes;
    let [other_width, other_height] = [97, 211];
    let mut allocated = Vec::new();
    let painted = draw(&mut card, false, SIZE);
    // Painted worlds pay for nothing of this.
    assert!(card.solid.is_none());
    let solid = draw(&mut card, true, SIZE);
    assert!(painted.solid.is_none() && solid.solid.is_some());
    for smooth in [true, false] {
        // Quads take more samples then, a solid world does not.
        card.set_smooth_edges(smooth);
        assert!(draw(&mut card, true, SIZE).rgba8 == solid.rgba8);
        card.resize(other_width, other_height).unwrap();
        draw(&mut card, true, [other_width, other_height]);
        allocated.push(targets(&card));
        draw(&mut card, false, [other_width, other_height]);
        let passes = card.solid.as_ref().unwrap();
        assert!(passes.depth.is_none() && passes.planes.is_none());
        card.resize(SIZE[0], SIZE[1]).unwrap();
        assert!(draw(&mut card, true, SIZE).rgba8 == solid.rgba8);
        let again = draw(&mut card, false, SIZE);
        assert!(smooth || again.rgba8 == painted.rgba8);
        assert!(again.solid.is_none() && again.semantic_ids == painted.semantic_ids);
    }
    assert_eq!(allocated[0], allocated[1]);
}

/// Snow, a solid world under a sign, a painted one and snow again on one card. Each is
/// what a new card shows, read back or presented, and leaves nothing to the next.
#[test]
fn snow_solid_and_painted_worlds_take_turns() {
    let new = || open_renderer(offscreen_target(SIZE[0], SIZE[1]));
    let Ok(mut card) = new() else {
        eprintln!("skipping snow in turns: no supported adapter");
        return;
    };
    let [width, height] = SIZE;
    let amounts = Some([CoverView::THIN, CoverView::CLOSED]);
    let snow = cover_world_scene(&CoverView::new(width, height, amounts)).unwrap();
    let bare = cover_world_scene(&CoverView::new(width, height, None)).unwrap();
    let of_snow = cover_provider().unwrap();
    let worlds = [
        ("snow", snow, of_snow.clone()),
        (
            "solid",
            with_sign(alone(solid_world().unwrap())),
            solid_world_provider().unwrap(),
        ),
        (
            "painted",
            graded_bloom_world_scene(width, height).unwrap(),
            world_provider().unwrap(),
        ),
        ("bare", bare, of_snow),
    ];
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let read = |card: &mut WgpuRenderer, (_, scene, resources): &(_, SceneBundle, Arc<_>)| {
        let resources: Arc<FakeResourceProvider> = Arc::clone(resources);
        card.render(RenderRequest { scene, resources }).unwrap()
    };
    let alone = worlds.each_ref().map(|world| {
        let shown = present(&mut new().unwrap(), &world.1, &world.2, format);
        (read(&mut new().unwrap(), world), shown)
    });
    assert!(alone[0].0.rgba8 != alone[3].0.rgba8);
    // Each after each other one, and snow again and again.
    let turns = [0, 1, 2, 0, 2, 1, 0, 3, 1, 3, 0, 1, 0];
    let has_land = |card: &WgpuRenderer| {
        let cover = card.cover.as_ref();
        cover.is_some_and(crate::CoverPasses::has_land)
    };
    for presented_first in [true, false] {
        for turn in turns {
            let world = &worlds[turn];
            let (name, scene, resources) = world;
            let (whole, shown) = &alone[turn];
            // A frame without a picture to show sends nothing and lets go of nothing.
            let before = has_land(&card);
            let hidden = card.encode_presented(
                &RenderRequest {
                    scene,
                    resources: resources.clone(),
                },
                format,
                |_| Err::<((), wgpu::TextureView), _>(Error::SurfaceUnavailable),
            );
            assert_eq!(hidden.err(), Some(Error::SurfaceUnavailable), "{name}");
            assert_eq!(has_land(&card), before, "{name}");
            if presented_first {
                assert!(present(&mut card, scene, resources, format) == *shown);
            }
            let again = read(&mut card, world);
            assert!(again.rgba8 == whole.rgba8, "{name}");
            assert!(again.semantic_ids == whole.semantic_ids && again.depth == whole.depth);
            assert!(again.coverage == whole.coverage && again.solid == whole.solid);
            if !presented_first {
                assert!(present(&mut card, scene, resources, format) == *shown);
            }
            assert_eq!(has_land(&card), turn == 0, "{name}");
            let binds = *card.records.as_ref().unwrap().cover() != card.no_cover;
            assert_eq!(binds, turn == 0, "{name}");
            let passes = card.solid.as_ref();
            let targets = passes.is_some_and(|passes| passes.depth.is_some());
            assert_eq!(targets, turn == 1, "{name}");
        }
    }
}

#[test]
fn a_look_or_a_mark_is_refused() {
    let Some(mut beside) = Beside::new() else {
        return;
    };
    let resources = solid_world_provider().unwrap();
    let plain = alone(solid_world().unwrap());
    let before = beside.card.render(RenderRequest {
        scene: &plain,
        resources: resources.clone(),
    });
    let changes: [&dyn Fn(&mut SolidScene); 2] = [&|solid| solid.look.step = 2, &|solid| {
        solid.things[0].marks.takes_spots = true;
    }];
    for change in changes {
        let mut solid = solid_world().unwrap();
        change(&mut solid);
        let scene = alone(solid);
        let [truth, shown] = beside.draw(&scene, resources.clone());
        assert!(truth.is_ok() && matches!(shown, Err(Error::Resource(_))));
        let request = RenderRequest {
            scene: &scene,
            resources: resources.clone(),
        };
        let presented = beside
            .card
            .encode_presented::<()>(&request, crate::OUTPUT_FORMAT, |_| {
                unreachable!("no frame is taken")
            });
        assert!(matches!(presented.err(), Some(Error::Resource(_))));
        let after = beside.card.render(RenderRequest {
            scene: &plain,
            resources: resources.clone(),
        });
        assert!(after.unwrap().solid == before.as_ref().unwrap().solid);
    }
}

#[test]
fn a_solid_world_comes_back_after_a_lost_card() {
    let Ok(mut card) = open_renderer(offscreen_target(SIZE[0], SIZE[1])) else {
        eprintln!("skipping a lost card: no supported adapter");
        return;
    };
    let scene = alone(solid_world().unwrap());
    let request = RenderRequest {
        scene: &scene,
        resources: solid_world_provider().unwrap(),
    };
    let before = card.render(request.clone()).unwrap();
    card.device.destroy();
    assert_eq!(card.render(request.clone()), Err(Error::DeviceLost));
    let mut card = open_renderer(offscreen_target(SIZE[0], SIZE[1])).unwrap();
    assert!(card.render(request).unwrap().solid == before.solid);
}

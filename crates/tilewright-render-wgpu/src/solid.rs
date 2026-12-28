// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draws the solid world of a scene by depth: models and pictures in space.
//!
//! Corners are the CPU reference's, bit by bit. Models hold their poses on the
//! processor, once for each pose, and the finished points stay on the card. The card
//! works out where they stand, so a frame in which only the camera moves sends nothing
//! but the camera.

mod load;
mod shelf;

use crate::{
    Completion, OUTPUT_FORMAT, PendingMap, VertexCache, WgpuRenderer, clear_color,
    fill_vertex_buffer, has_finish, target_extent,
};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
pub(crate) use load::Charged;
use load::{CardModel, CardPicture, Kept, Loaded, Loader, bind_picture};
use shelf::{PoseKey, Shelf};
use std::{borrow::Cow, collections::HashMap, ops::Range, sync::Arc};
use tilewright_render_api::{Error, SolidPlanes};
use tilewright_render_resources::{
    BoneMatrix, MIDDLE_DEPTH, SUBPIXEL_STEPS, SolidBoard, SolidPart, SolidTriangle, SolidView,
    level_points, level_triangles, posed_point, shown_level, solid_parts, surface_tint, thing_pose,
    turn_steps,
};
use tilewright_scene::{MAXIMUM_SOLID_TRIANGLES, READING_STEPS, SceneBundle, SolidScene};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const PLANES: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
const PLANES_BYTES: u32 = 16;
/// Points in a row of the texture that keeps them, as `solid.wgsl` has it.
const ROW: u32 = 1_024;
/// Its rows. At 16 bytes a point it takes 32 MiB: some 1,300 poses of a person of 3,000
/// triangles.
const ROWS: u32 = 2_048;
const POINT_BYTES: u32 = 16;

/// What `solid.wgsl` calls `Frame`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct Frame {
    size: [f32; 2],
    calm: f32,
    softness: f32,
    ways: [[i32; 4]; 3],
    middle_low: [u32; 4],
    middle_high: [u32; 4],
}

/// One surface of one thing.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    place: [i32; 3],
    /// Sine and cosine.
    turn: [i32; 2],
    tint: [f32; 3],
    /// Where the points of its pose begin, less the number of the level's first.
    base: u32,
    id: u32,
    flags: u32,
}

impl Instance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        2 => Sint32x3, 3 => Sint32x2, 4 => Float32x3, 5 => Uint32x3
    ];
}

/// One piece of a sprite.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Board {
    x: [i32; 4],
    y: [i32; 4],
    /// Those that are drawn go from 0 to 1. The others may be far outside: the plane of
    /// the board would tilt if they were held near it.
    depth: [f32; 4],
    rows: [f32; 2],
    facing: [i8; 4],
    id: u32,
    flags: u32,
    shown: u32,
}

impl Board {
    const ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        0 => Sint32x4, 1 => Sint32x4, 2 => Float32x4, 3 => Float32x2, 4 => Snorm8x4,
        5 => Uint32x3
    ];
}

/// Flags of `solid.wgsl`.
const HAS_PICTURE: u32 = 1;
const REPEATS: u32 = 2;
const TURNS: u32 = 4;

/// The points of a model as [`tilewright_render_resources::Model::point_block`] has them.
const MODEL_POINT_BYTES: u64 = 16;
const MODEL_ATTRIBUTES: [wgpu::VertexAttribute; 2] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint16x2,
        offset: 12,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Unorm8x4,
        // The shade is the third byte of these.
        offset: 4,
        shader_location: 1,
    },
];

/// What tells pipelines apart besides their target.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Look {
    board: bool,
    /// Whether its picture may have holes.
    cut_out: bool,
    both_sides: bool,
}

/// What a pass writes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Target {
    /// The picture: format, channels, and samples a pixel.
    Color(wgpu::TextureFormat, wgpu::ColorWrites, u32),
    /// Which thing, its depth and its direction, always for the middles of pixels.
    Planes,
}

/// What solid worlds draw with, kept between frames.
pub(crate) struct SolidPasses {
    shader: wgpu::ShaderModule,
    picture_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    pipelines: HashMap<(Look, Target), wgpu::RenderPipeline>,
    view: wgpu::Buffer,
    points: wgpu::Texture,
    binding: wgpu::BindGroup,
    /// Stands in for the picture of a surface without one.
    blank: wgpu::BindGroup,
    kept: Kept,
    shelf: Shelf,
    /// What the card has of the last frame.
    sent: Sent,
    instances: Option<VertexCache>,
    boards: Option<VertexCache>,
    depth: Option<(wgpu::Extent3d, wgpu::TextureView)>,
    planes: Option<PlanesTarget>,
}

#[derive(Default)]
struct Sent {
    view: Option<Frame>,
    instances: Vec<u8>,
    boards: Vec<u8>,
}

struct PlanesTarget {
    size: wgpu::Extent3d,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    padded_row: u32,
}

/// The body that holds a thing, and its pose, as [`thing_pose`] gives them.
type Pose = Option<(u32, u16)>;

/// A solid world that is loaded and fits on the card. Its poses are worked out and sent
/// only for a frame that draws.
pub(crate) struct SolidFrame {
    view: SolidView,
    models: Vec<Loaded>,
    /// For each sprite.
    pictures: Vec<CardPicture>,
    /// For each thing, the second `None` for one that no picture can show.
    poses: Vec<Pose>,
    stands: Vec<Option<Stands>>,
    /// Each pose once, with its number of points, and a thing that takes it.
    needed: Vec<(PoseKey, u32)>,
    thing_of: HashMap<PoseKey, usize>,
}

/// What is to be sent for a frame, and drawn.
#[derive(Default)]
struct Lists {
    instances: Vec<Instance>,
    boards: Vec<Board>,
    calls: Vec<Call>,
    vertices: u64,
}

struct Call {
    look: Look,
    picture: wgpu::BindGroup,
    /// The model and its corners, or none for boards.
    model: Option<(Arc<CardModel>, Range<u32>)>,
    /// Its instances.
    all: Range<usize>,
}

/// One frame's solid world, ready to be drawn.
pub(crate) struct SolidDraws {
    calls: Vec<Call>,
    /// For each call.
    pipelines: Vec<wgpu::RenderPipeline>,
    binding: wgpu::BindGroup,
    instances: wgpu::Buffer,
    boards: wgpu::Buffer,
    depth: wgpu::TextureView,
    pub(crate) uploaded: u64,
    pub(crate) posed: u64,
    pub(crate) vertices: u64,
    pub(crate) allocated: u64,
    pub(crate) target_allocated: u64,
}

fn texture_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl SolidPasses {
    #[allow(clippy::too_many_lines)] // One descriptor after the other.
    fn new(device: &wgpu::Device) -> Self {
        let layout = |label, entries: &[_]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let frame_layout = layout(
            "Tilewright solid frame layout",
            &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1, wgpu::ShaderStages::VERTEX, wgpu::TextureSampleType::Uint),
            ],
        );
        // Read texel by texel, never filtered.
        let picture_layout = layout(
            "Tilewright solid picture layout",
            &[texture_entry(
                0,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: false },
            )],
        );
        let texture = |label, width, height, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let points = texture(
            "Tilewright posed points",
            ROW,
            ROWS,
            wgpu::TextureFormat::Rgba32Uint,
        );
        let blank = texture(
            "Tilewright blank picture",
            1,
            1,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Tilewright solid view"),
            size: size_of::<Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Tilewright solid frame binding"),
            layout: &frame_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: view.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &points.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
            ],
        });
        Self {
            shader: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Tilewright solid shader"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("solid.wgsl"))),
            }),
            layout: device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Tilewright solid pipeline layout"),
                // What changes most comes last.
                bind_group_layouts: &[Some(&frame_layout), Some(&picture_layout)],
                immediate_size: 0,
            }),
            blank: bind_picture(device, &picture_layout, &blank),
            picture_layout,
            pipelines: HashMap::new(),
            view,
            points,
            binding,
            kept: Kept::default(),
            shelf: Shelf::new(ROW * ROWS),
            sent: Sent::default(),
            instances: None,
            boards: None,
            depth: None,
            planes: None,
        }
    }

    /// Frees the targets, which grow with the picture.
    pub(crate) fn release(&mut self) {
        self.depth = None;
        self.planes = None;
    }

    fn pipeline(
        &mut self,
        device: &wgpu::Device,
        look: Look,
        target: Target,
    ) -> wgpu::RenderPipeline {
        self.pipelines
            .entry((look, target))
            .or_insert_with(|| create_pipeline(device, &self.shader, &self.layout, look, target))
            .clone()
    }

    fn depth(&mut self, device: &wgpu::Device, size: wgpu::Extent3d) -> (wgpu::TextureView, u64) {
        if let Some((_, view)) = self.depth.as_ref().filter(|(kept, _)| *kept == size) {
            return (view.clone(), 0);
        }
        let view = create_target(device, size, DEPTH, wgpu::TextureUsages::empty())
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.depth = Some((size, view.clone()));
        (view, u64::from(size.width) * u64::from(size.height) * 4)
    }
}

fn create_target(
    device: &wgpu::Device,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
    more: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Tilewright solid target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | more,
        view_formats: &[],
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    look: Look,
    target: Target,
) -> wgpu::RenderPipeline {
    let constants = [("CUT_OUT", f64::from(u8::from(look.cut_out)))];
    let compilation_options = wgpu::PipelineCompilationOptions {
        constants: &constants,
        ..wgpu::PipelineCompilationOptions::default()
    };
    let instances = |array_stride: usize, attributes| wgpu::VertexBufferLayout {
        array_stride: array_stride as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes,
    };
    let of_boards = [Some(instances(size_of::<Board>(), &Board::ATTRIBUTES))];
    let of_models = [
        Some(wgpu::VertexBufferLayout {
            array_stride: MODEL_POINT_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &MODEL_ATTRIBUTES,
        }),
        Some(instances(size_of::<Instance>(), &Instance::ATTRIBUTES)),
    ];
    let (entry_point, buffers): (_, &[_]) = if look.board {
        ("vertex_board", &of_boards)
    } else {
        ("vertex_model", &of_models)
    };
    let (fragment, format, write_mask, samples) = match target {
        Target::Color(format, writes, samples) => ("fragment_color", format, writes, samples),
        Target::Planes => ("fragment_planes", PLANES, wgpu::ColorWrites::ALL, 1),
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Tilewright solid pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(entry_point),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            compilation_options,
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: (!look.both_sides).then_some(wgpu::Face::Back),
            ..wgpu::PrimitiveState::default()
        },
        // Larger is nearer, and at equal depth the later one shows.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..wgpu::MultisampleState::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn new_frame(scene: &SolidScene, view: &SolidView, size: [u32; 2]) -> Frame {
    let steps = view.camera_steps();
    let half = |part: fn(u64) -> u64| -> [u32; 4] {
        let [x, y, z] = steps
            .middle
            .map(|middle| u32::try_from(part(middle.cast_unsigned())).unwrap_or(0));
        [x, y, z, 0]
    };
    #[allow(clippy::cast_precision_loss)]
    let size = size.map(|side| side as f32);
    Frame {
        size,
        calm: f32::from(scene.reading.calm) / f32::from(READING_STEPS),
        softness: f32::from(scene.reading.softness),
        ways: steps.ways.map(|[east, up, south]| [east, up, south, 0]),
        middle_low: half(|middle| middle & u64::from(u32::MAX)),
        middle_high: half(|middle| middle >> 32),
    }
}

/// A posed point as the shader reads it: the place, then 10 bits for each part of the
/// direction.
fn packed_point((place, facing): ([i32; 3], [f64; 3])) -> [u32; 4] {
    #[allow(clippy::cast_possible_truncation)]
    let [east, up, south] =
        facing.map(|part| ((part * 511.0).round() as i32).cast_unsigned() & 1_023);
    let [x, y, z] = place.map(i32::cast_unsigned);
    [x, y, z, east | up << 10 | south << 20]
}

/// How a thing stands, for all of its surfaces.
struct Stands {
    pose: PoseKey,
    turn: [i32; 2],
}

fn whole(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

/// The surfaces of all things that a picture can show, in the order of the reference.
/// Those in a row that share a model, a level of detail and a surface go into one call.
fn list_things(
    lists: &mut Lists,
    scene: &SolidScene,
    SolidFrame { models, stands, .. }: &SolidFrame,
    shelf: &Shelf,
    blank: &wgpu::BindGroup,
) {
    let alike = |one: &SolidPart, other: &SolidPart| {
        let [first, second] = [one, other].map(|part| scene.things[part.thing].model as usize);
        (one.level, one.surface) == (other.level, other.surface)
            && (first == second || scene.models[first] == scene.models[second])
    };
    let mut parts = solid_parts(scene, |at| &models[at].model.model);
    parts.retain(|part| stands[part.thing].is_some());
    for parts in parts.chunk_by(alike) {
        let part = parts[0];
        let loaded = &models[scene.things[part.thing].model as usize];
        let model = &loaded.model.model;
        let surface = &model.surfaces()[part.surface];
        let picture = loaded.pictures[part.surface].as_ref();
        let mut flags = u32::from(surface.repeat) << 16;
        if let Some(picture) = picture {
            flags |= HAS_PICTURE | picture.sizes << 8;
        }
        if surface.repeat > 1 {
            flags |= REPEATS;
        }
        if !surface.keeps_facing {
            flags |= TURNS;
        }
        let skipped = whole(level_points(model, part.level).start);
        let first = lists.instances.len();
        for part in parts {
            let thing = &scene.things[part.thing];
            let Some(stands) = &stands[part.thing] else {
                continue;
            };
            let base = shelf.first(&stands.pose).unwrap_or(0);
            #[allow(clippy::cast_possible_truncation)]
            lists.instances.push(Instance {
                place: thing.place,
                turn: stands.turn,
                tint: surface_tint(surface, &thing.dyes).map(|part| part as f32),
                base: base.wrapping_sub(skipped),
                id: thing.semantic_id.0,
                flags,
            });
        }
        let corners = part.corners(model);
        lists.vertices += corners.len() as u64 * parts.len() as u64;
        lists.calls.push(Call {
            look: Look {
                board: false,
                cut_out: surface.cut_out && picture.is_some(),
                both_sides: surface.both_sides,
            },
            picture: picture.map_or(blank, |picture| &picture.binding).clone(),
            model: Some((
                loaded.model.clone(),
                whole(corners.start)..whole(corners.end),
            )),
            all: first..lists.instances.len(),
        });
    }
}

/// A piece of a sprite for the card, or `None` if no picture of this size shows any of
/// it.
fn board_of(board: &SolidBoard, id: u32, sizes: u32, size: [u32; 2]) -> Option<Board> {
    let corners = &board.corners;
    let all = |test: &dyn Fn(i64, i64, i64) -> bool| {
        corners
            .iter()
            .all(|corner| test(corner.x, corner.y, corner.depth))
    };
    let [right, bottom] = size.map(|side| i64::from(side) * SUBPIXEL_STEPS);
    let farthest = 2 * MIDDLE_DEPTH * 256;
    if all(&|x, _, _| x < 0)
        || all(&|x, _, _| x > right)
        || all(&|_, y, _| y < 0)
        || all(&|_, y, _| y > bottom)
        || all(&|_, _, depth| depth < 0)
        || all(&|_, _, depth| depth > farthest)
    {
        return None;
    }
    let shows = |picked: [usize; 3]| SolidTriangle::new(picked.map(|at| corners[at])).is_some();
    let halves = u32::from(shows([0, 1, 2])) | u32::from(shows([0, 2, 3])) << 1;
    // A corner that does not fit in 32 bits is of no triangle that shows.
    let near = |value: i64| i32::try_from(value).unwrap_or(0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let depth = corners.map(|corner| (corner.depth as f64 / farthest as f64) as f32);
    #[allow(clippy::cast_possible_truncation)]
    let facing = {
        let length = board.facing.iter().map(|part| part * part).sum::<f64>();
        let [east, up, south] = board
            .facing
            .map(|part| (part / length.sqrt().max(f64::MIN_POSITIVE) * 127.0).round() as i8);
        [east, up, south, 0]
    };
    #[allow(clippy::cast_possible_truncation)]
    let rows = [board.texture[2], board.texture[0]].map(|[_, row]| row as f32);
    (halves != 0).then(|| Board {
        x: corners.map(|corner| near(corner.x)),
        y: corners.map(|corner| near(corner.y)),
        depth,
        rows,
        facing,
        id,
        flags: HAS_PICTURE | sizes << 8,
        shown: halves,
    })
}

/// The pieces of all sprites, which come after the things. Those in a row that show the
/// same frame go into one call.
fn list_sprites(
    lists: &mut Lists,
    scene: &SolidScene,
    SolidFrame { view, pictures, .. }: &SolidFrame,
    size: [u32; 2],
) {
    let mut last = None;
    for (sprite, picture) in scene.sprites.iter().zip(pictures) {
        for board in view.boards(sprite, scene.art) {
            let id = sprite.semantic_id.0;
            let Some(own) = board_of(&board, id, picture.sizes, size) else {
                continue;
            };
            let at = lists.boards.len();
            lists.boards.push(own);
            lists.vertices += 6;
            let key = (sprite.texture, sprite.frame, board.both_sides);
            match lists.calls.last_mut() {
                Some(call) if last == Some(key) => call.all.end = at + 1,
                _ => lists.calls.push(Call {
                    look: Look {
                        board: true,
                        cut_out: true,
                        both_sides: board.both_sides,
                    },
                    picture: picture.binding.clone(),
                    model: None,
                    all: at..at + 1,
                }),
            }
            last = Some(key);
        }
    }
}

/// How each thing stands. `None` for one that no picture can show.
fn stands_of(
    scene: &SolidScene,
    models: &[Loaded],
    poses: &[Pose],
    view: &SolidView,
) -> Vec<Option<Stands>> {
    let stands = scene.things.iter().zip(poses).map(|(thing, pose)| {
        let model = &models[thing.model as usize].model;
        let shows = view.shows(thing.place) && !model.model.levels().is_empty();
        shows.then(|| Stands {
            pose: PoseKey {
                model: model.number,
                // A model has three levels at most.
                level: u8::try_from(shown_level(&model.model, thing.level)).unwrap_or(0),
                pose: pose.map(|(body, pose)| (models[body as usize].model.number, pose)),
            },
            turn: turn_steps(thing.turn),
        })
    });
    stands.collect()
}

/// The poses that things take, each once, with its number of points, and for each a thing
/// that takes it.
fn needed_poses(
    scene: &SolidScene,
    models: &[Loaded],
    stands: &[Option<Stands>],
) -> (Vec<(PoseKey, u32)>, HashMap<PoseKey, usize>) {
    let mut needed = Vec::new();
    let mut thing_of = HashMap::new();
    for (thing, stands) in stands.iter().enumerate() {
        let Some(stands) = stands else { continue };
        thing_of.entry(stands.pose).or_insert_with(|| {
            let model = &models[scene.things[thing].model as usize].model.model;
            let points = level_points(model, usize::from(stands.pose.level));
            needed.push((stands.pose, whole(points.len())));
            thing
        });
    }
    (needed, thing_of)
}

impl WgpuRenderer {
    /// Loads a scene's solid world, before anything else of the scene. Nothing is drawn
    /// if something is wrong.
    pub(crate) fn load_solid(
        &mut self,
        scene: &SceneBundle,
        resources: &dyn tilewright_render_resources::ResourceProvider,
    ) -> Result<(Option<SolidFrame>, Charged), Error> {
        let Some(solid) = scene.solid() else {
            if let Some(passes) = &mut self.solid {
                passes.release();
            }
            return Ok((None, Charged::default()));
        };
        if !solid.is_plain() {
            let what = "solid scene: the graphics card draws no look or marks yet";
            return Err(Error::Resource(what.to_owned()));
        }
        let passes = self
            .solid
            .get_or_insert_with(|| SolidPasses::new(&self.device));
        // Here too, as a scene that is refused leaves behind what it had loaded.
        passes.kept.tidy();
        let mut loader = Loader::new(
            &self.device,
            &self.queue,
            &passes.picture_layout,
            resources,
            self.limits,
            &mut passes.kept,
        );
        let models = solid
            .models
            .iter()
            .map(|named| loader.load(named))
            .collect::<Result<Vec<_>, _>>()?;
        let triangles: u64 = solid
            .things
            .iter()
            .map(|thing| {
                let model = &models[thing.model as usize].model.model;
                level_triangles(model, thing.level).len() as u64
            })
            .sum();
        // Of each sprite there are three boards at most.
        if triangles + 6 * solid.sprites.len() as u64 > MAXIMUM_SOLID_TRIANGLES {
            return Err(Error::LimitExceeded);
        }
        let poses = solid
            .things
            .iter()
            .map(|thing| thing_pose(thing, |at| &models[at].model.model))
            .collect::<Result<Vec<_>, _>>()
            .map_err(Error::Resource)?;
        let pictures = solid
            .sprites
            .iter()
            .map(|sprite| loader.frame(sprite.texture, sprite.frame))
            .collect::<Result<Vec<_>, _>>()?;
        let charged = loader.charged;
        let view = SolidView::new(&solid.camera, self.target.width, self.target.height);
        let stands = stands_of(solid, &models, &poses, &view);
        let (needed, thing_of) = needed_poses(solid, &models, &stands);
        passes.shelf.check(&needed)?;
        passes.kept.tidy();
        let frame = SolidFrame {
            view,
            models,
            pictures,
            poses,
            stands,
            needed,
            thing_of,
        };
        Ok((Some(frame), charged))
    }

    /// Works out new poses and sends what of a solid world has changed, for a frame that
    /// ends in a target of `format`.
    pub(crate) fn ensure_solid(
        &mut self,
        scene: &SceneBundle,
        frame: Option<SolidFrame>,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
    ) -> Result<Option<SolidDraws>, Error> {
        let (Some(solid), Some(frame), Some(passes)) = (scene.solid(), frame, &mut self.solid)
        else {
            return Ok(None);
        };
        let size = [self.target.width, self.target.height];
        let (posed, mut uploaded) = passes.pose(&self.queue, solid, &frame)?;
        let mut lists = Lists::default();
        list_things(&mut lists, solid, &frame, &passes.shelf, &passes.blank);
        list_sprites(&mut lists, solid, &frame, size);
        // It has a target of its own when something changes the finished world.
        let (format, writes) = if has_finish(scene) {
            (OUTPUT_FORMAT, wgpu::ColorWrites::ALL)
        } else {
            (format, writes)
        };
        let limit = self.device.limits().max_buffer_size;
        let view = new_frame(solid, &frame.view, size);
        if passes.sent.view != Some(view) {
            let bytes = bytes_of(&view);
            self.queue.write_buffer(&passes.view, 0, bytes);
            uploaded += bytes.len() as u64;
            passes.sent.view = Some(view);
        }
        let mut allocated = 0;
        let mut send = |cache: &mut Option<VertexCache>, sent: &mut Vec<u8>, bytes: &[u8]| {
            if let Some(cache) = cache.as_ref().filter(|_| sent == bytes) {
                return Ok(cache.buffer.clone());
            }
            let (buffer, more) =
                fill_vertex_buffer(&self.device, &self.queue, cache, bytes, limit)?;
            sent.clear();
            sent.extend_from_slice(bytes);
            uploaded += bytes.len() as u64;
            allocated += more;
            Ok::<_, Error>(buffer)
        };
        let instances = send(
            &mut passes.instances,
            &mut passes.sent.instances,
            cast_slice(&lists.instances),
        )?;
        let boards = send(
            &mut passes.boards,
            &mut passes.sent.boards,
            cast_slice(&lists.boards),
        )?;
        let (depth, target_allocated) = passes.depth(&self.device, target_extent(self.target));
        let target = Target::Color(format, writes, 1);
        let pipelines = lists
            .calls
            .iter()
            .map(|call| passes.pipeline(&self.device, call.look, target))
            .collect();
        Ok(Some(SolidDraws {
            calls: lists.calls,
            pipelines,
            binding: passes.binding.clone(),
            instances,
            boards,
            depth,
            uploaded,
            posed,
            vertices: lists.vertices,
            allocated,
            target_allocated,
        }))
    }

    /// Draws which thing each pixel shows, its depth and its direction into a target of
    /// their own, and copies them where [`WgpuRenderer::read_planes`] finds them.
    /// Returns the bytes allocated for that.
    pub(crate) fn encode_planes(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        draws: &SolidDraws,
    ) -> Result<u64, Error> {
        let Some(passes) = &mut self.solid else {
            return Ok(0);
        };
        let size = target_extent(self.target);
        let kept = passes.planes.take().filter(|planes| planes.size == size);
        let (planes, allocated) = match kept {
            Some(planes) => (planes, 0),
            None => create_planes(&self.device, size)?,
        };
        let pipelines: Vec<_> = draws
            .calls
            .iter()
            .map(|call| passes.pipeline(&self.device, call.look, Target::Planes))
            .collect();
        draws.pass(encoder, &pipelines, &planes.view, wgpu::Color::TRANSPARENT);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &planes.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &planes.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(planes.padded_row),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        passes.planes = Some(planes);
        Ok(allocated)
    }

    /// Which thing each pixel of the submitted frame shows, 0 for none, and the rest.
    pub(crate) async fn read_planes(&self) -> Result<(Vec<u32>, SolidPlanes), Error> {
        let planes = self
            .solid
            .as_ref()
            .and_then(|passes| passes.planes.as_ref())
            .ok_or_else(|| Error::Internal("solid planes missing".to_owned()))?;
        let slice = planes.readback.slice(..);
        let mut pending = PendingMap {
            buffer: &planes.readback,
            armed: true,
        };
        let mapped = self.wait_for(Completion::mapping(&slice)).await;
        pending.armed = false;
        mapped?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|error| Error::Internal(error.to_string()))?;
        let pixels = planes.size.width as usize * planes.size.height as usize;
        let mut ids = Vec::with_capacity(pixels);
        let mut found = SolidPlanes {
            depth: Vec::with_capacity(pixels),
            facing: Vec::with_capacity(pixels),
        };
        let row_bytes = (planes.size.width * PLANES_BYTES) as usize;
        for row in mapped.chunks_exact(planes.padded_row as usize) {
            for pixel in row[..row_bytes].chunks_exact(16) {
                let word = |at: usize| {
                    u32::from_le_bytes([pixel[at], pixel[at + 1], pixel[at + 2], pixel[at + 3]])
                };
                ids.push(word(0));
                found.depth.push(word(4));
                found
                    .facing
                    .push([pixel[8], pixel[9], pixel[10]].map(u8::cast_signed));
            }
        }
        drop(mapped);
        planes.readback.unmap();
        Ok((ids, found))
    }
}

fn create_planes(
    device: &wgpu::Device,
    size: wgpu::Extent3d,
) -> Result<(PlanesTarget, u64), Error> {
    let padded_row =
        (size.width * PLANES_BYTES).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let bytes = u64::from(padded_row) * u64::from(size.height);
    if bytes > device.limits().max_buffer_size {
        return Err(Error::LimitExceeded);
    }
    let texture = create_target(device, size, PLANES, wgpu::TextureUsages::COPY_SRC);
    let planes = PlanesTarget {
        size,
        view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
        texture,
        readback: device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Tilewright solid readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        }),
        padded_row,
    };
    Ok((
        planes,
        u64::from(size.width) * u64::from(size.height) * u64::from(PLANES_BYTES),
    ))
}

impl SolidPasses {
    /// Works out the poses that are not on the card yet and sends them. Returns how many
    /// those were, and their bytes.
    fn pose(
        &mut self,
        queue: &wgpu::Queue,
        scene: &SolidScene,
        frame: &SolidFrame,
    ) -> Result<(u64, u64), Error> {
        let SolidFrame { models, poses, .. } = frame;
        let new = self.shelf.frame(&frame.needed)?;
        let mut matrices: HashMap<Pose, Vec<BoneMatrix>> = HashMap::new();
        let mut bytes = 0;
        for (key, first) in &new {
            let thing = frame.thing_of[key];
            let model = &models[scene.things[thing].model as usize].model.model;
            let matrices = matrices.entry(poses[thing]).or_insert_with(|| {
                let of_body = poses[thing].and_then(|(body, pose)| {
                    let body = &models[body as usize].model.model;
                    body.matrices(pose.into())
                });
                of_body.unwrap_or_default()
            });
            let points: Vec<_> = level_points(model, usize::from(key.level))
                .map(|number| posed_point(model, matrices, number).map_or([0; 4], packed_point))
                .collect();
            self.write_points(queue, *first, &points);
            bytes += points.len() as u64 * u64::from(POINT_BYTES);
        }
        Ok((new.len() as u64, bytes))
    }

    /// Points in a row may begin and end within rows of the texture.
    fn write_points(&self, queue: &wgpu::Queue, mut first: u32, mut points: &[[u32; 4]]) {
        while !points.is_empty() {
            let column = first % ROW;
            let rows = if column == 0 {
                whole(points.len()) / ROW
            } else {
                0
            };
            let (width, height) = if rows > 0 {
                (ROW, rows)
            } else {
                (whole(points.len()).min(ROW - column), 1)
            };
            let (now, rest) = points.split_at((width * height) as usize);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.points,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: column,
                        y: first / ROW,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                cast_slice(now),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * POINT_BYTES),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            first += width * height;
            points = rest;
        }
    }
}

impl SolidDraws {
    /// Draws the world over `clear`.
    pub(crate) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        clear: [f32; 4],
    ) {
        self.pass(encoder, &self.pipelines, color, clear_color(clear));
    }

    fn pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipelines: &[wgpu::RenderPipeline],
        color: &wgpu::TextureView,
        clear: wgpu::Color,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Tilewright solid pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.binding, &[]);
        for (call, pipeline) in self.calls.iter().zip(pipelines) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, &call.picture, &[]);
            let count = 0..whole(call.all.len());
            // Its own part of the buffer instead of a first instance, which WebGL2 does
            // not have.
            let from = |bytes: usize| (call.all.start * bytes) as u64..;
            if let Some((model, corners)) = &call.model {
                pass.set_vertex_buffer(0, model.points.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(from(size_of::<Instance>())));
                pass.set_index_buffer(model.corners.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(corners.clone(), 0, count);
            } else {
                pass.set_vertex_buffer(0, self.boards.slice(from(size_of::<Board>())));
                pass.draw(0..6, count);
            }
        }
    }
}

#[cfg(test)]
mod tests;

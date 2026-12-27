// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Lines along the edge of hidden art, in worlds of the corpus and in small
//! ones of people behind walls.

use crate::{
    FakeResourceProvider,
    large_art::large_art_world_view,
    storey_cut::storey_cut_world_view,
    texture_envelope, with_quads,
    world::{PILLAR, compiled, levels_world_view, lit_world_view, pivot_world_view},
    world_provider, world_texture,
};
use std::sync::Arc;
use tilewright_render_resources::{
    Figure, FigureLayer, FigurePart, Outline, Rgba8Image, Texels, compose_figure,
};
use tilewright_render_world::{
    Anchor, AnimationFrame, Camera, HiddenLine, Projection, RetainedWorld, TextureRef, WorldObject,
    WorldView,
};
use tilewright_scene::{
    Quad, ResourceId, Reveal, Sampling, SceneBundle, SceneLimits, SemanticId, TextureRect,
};

/// Pale, with a dark line inside.
const PALE: HiddenLine = HiddenLine {
    color: [1.0, 0.9375, 0.75, 1.0],
    inner: [0.0625, 0.0625, 0.125, 0.75],
    width: 1.0,
    light: 0.0,
};
/// Green and thicker, dark where its owner stands in the dark.
const GREEN: HiddenLine = HiddenLine {
    color: [0.5, 1.0, 0.5, 1.0],
    inner: [0.0; 4],
    width: 2.0,
    light: 0.75,
};

/// [`crate::levels_world_scene`] with lines along the pillars under its floors
/// where something covers them, and a tall one in front that hides nobody.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn hidden_line_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&hidden_line_world_view(width, height))
}

pub(crate) fn hidden_line_world_view(width: u32, height: u32) -> WorldView {
    let mut view = levels_world_view(width, height);
    for object in &mut view.objects {
        match object.semantic_id.0 {
            50 | 52 => object.hidden_line = Some(PALE),
            // Faded, and with texels of other sizes.
            54 => {
                object.hidden_line = Some(PALE);
                object.alpha = 0.5;
            }
            56 => {
                object.hidden_line = Some(PALE);
                object.scale = [0.5, 1.25];
            }
            59 | 61 | 63 | 65 => object.hidden_line = Some(GREEN),
            68 => object.hides = false,
            _ => {}
        }
    }
    view
}

/// Gives all standing art that can have one a hidden line.
fn line_all(view: &mut WorldView) {
    for (index, object) in view.objects.iter_mut().enumerate() {
        if object.anchor == Anchor::Standing && object.faces.is_empty() {
            object.hidden_line = Some(if index % 2 == 0 { PALE } else { GREEN });
        }
    }
}

const PERSON_SHEET: u64 = 201;
const WALL: u64 = 202;
const FIGURE: u64 = 203;
const LARGE_FIGURE: u64 = 204;

/// A person of 12 × 22 texels who fills the frame from side to side, with a
/// flaw in the middle and a narrow gap between the legs.
#[rustfmt::skip]
const PERSON: [&[u8; 12]; 22] = [
    b"....####....",
    b"...######...",
    b"...######...",
    b"...######...",
    b"...######...",
    b"....####....",
    b"..########..",
    b"############",
    b"############",
    b"############",
    b"#####.######",
    b"############",
    b"############",
    b"############",
    b"..########..",
    b"..########..",
    b"..###..###..",
    b"..###..###..",
    b"..###..###..",
    b"..###..###..",
    b"..###..###..",
    b"..###..###..",
];

fn person(x: u32, y: u32) -> [u8; 4] {
    let there = PERSON
        .get(y as usize)
        .and_then(|row| row.get(x as usize))
        .is_some_and(|texel| *texel == b'#');
    if there { [150, 110, 60, 255] } else { [0; 4] }
}

fn put(
    provider: &FakeResourceProvider,
    id: u64,
    [width, height]: [u32; 2],
    texels: &[[u8; 4]],
) -> TextureRef {
    let (bytes, digest) = texture_envelope(width, height, texels);
    let id = ResourceId(id);
    // Only a poisoned lock refuses it, and then the scene finds no texture.
    let _ = provider.insert(id, 1, bytes);
    TextureRef {
        id,
        revision: 1,
        digest,
        width,
        height,
    }
}

fn texels(size: [u32; 2], texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<[u8; 4]> {
    let places = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y)));
    places.map(|(x, y)| texel(x, y)).collect()
}

/// The person as the figure library makes one, with an outline, `detail` texels
/// to a pixel.
fn figure(provider: &FakeResourceProvider, id: u64, detail: u32) -> Option<TextureRef> {
    let size = [16 * detail, 26 * detail];
    let place = |x: u32, y: u32| {
        let at = |value: u32| (value / detail).wrapping_sub(2);
        person(at(x), at(y))
    };
    let (bytes, _) = texture_envelope(size[0], size[1], &texels(size, place));
    let request = tilewright_render_resources::ResourceRequest {
        id: ResourceId(id),
        revision: 1,
        digest: crate::digest_of(&bytes),
        maximum_bytes: bytes.len(),
    };
    let blob = tilewright_render_resources::ResourceBlob::for_request(request, bytes).ok()?;
    let color = Rgba8Image::decode(&blob, 1_024, 1 << 20).ok()?;
    let part = FigurePart {
        source: [0, 0],
        size,
        at: [0, 0],
    };
    let composed = compose_figure(&Figure {
        frame: size,
        frames: 1,
        layers: &[FigureLayer {
            color: &color,
            guide: None,
            lift: 0,
            dyes: [None; 4],
            parts: &[Some(part)],
        }],
        outline: Some(Outline::Color([16, 12, 20, 255])),
    })
    .ok()?;
    let texels = composed.pixels().as_chunks().0;
    Some(put(
        provider,
        id,
        [composed.width(), composed.height()],
        texels,
    ))
}

/// People behind walls, and the textures they are made of.
struct Street {
    resources: Arc<FakeResourceProvider>,
    person: AnimationFrame,
    wall: TextureRef,
    figures: [TextureRef; 2],
}

impl Street {
    fn new() -> Option<Self> {
        let resources = world_provider().ok()?;
        // The person's frame lies between two that are full of art.
        let sheet = texels([36, 22], |x, y| {
            if (12..24).contains(&x) {
                person(x - 12, y)
            } else {
                [255, 0, 255, 255]
            }
        });
        let sheet = put(&resources, PERSON_SHEET, [36, 22], &sheet);
        let frame = TextureRect {
            x: 12,
            y: 0,
            width: 12,
            height: 22,
        };
        let wall = put(&resources, WALL, [2, 2], &[[90, 90, 100, 255]; 4]);
        let figures = [
            figure(&resources, FIGURE, 1)?,
            figure(&resources, LARGE_FIGURE, 2)?,
        ];
        Some(Self {
            person: AnimationFrame::part(sheet, frame, 0),
            wall,
            figures,
            resources,
        })
    }

    /// Rows of tiles seen from above: lower rows cover upper ones.
    fn view(zoom: f32, sampling: Sampling, objects: Vec<WorldObject>) -> WorldView {
        let camera = Camera {
            projection: Projection::TopDown { tile_size: 16 },
            center: [2.0, 2.0],
            zoom,
            width: 64,
            height: 64,
            sampling,
        };
        WorldView {
            revision: 1,
            clear_color: [0.0, 0.0, 0.0, 1.0],
            objects,
            ..RetainedWorld::new(camera, SceneLimits::default()).view()
        }
    }

    /// Somebody with a line whose feet are in the middle of the view.
    fn somebody(&self, id: u32) -> WorldObject {
        let mut object = WorldObject::new(
            SemanticId(id),
            [2, 1],
            3,
            Anchor::Standing,
            self.person.texture,
        );
        object.animation.frames[0] = self.person;
        WorldObject {
            offset_px: [-8.0, 6.0],
            hidden_line: Some(PALE),
            ..object
        }
    }

    /// The same from the figure library, with one or two texels to a pixel.
    fn figure(&self, id: u32, detail: u16) -> WorldObject {
        let texture = self.figures[usize::from(detail) - 1];
        let animation = tilewright_render_world::Animation::still(texture);
        WorldObject {
            animation,
            scale: [1.0 / f32::from(detail); 2],
            ..self.somebody(id)
        }
    }

    /// A wall in front, `width` × `height` pixels, whose left edge lies `left`
    /// of the middle of the view, and whose foot lies below the person's.
    fn wall(&self, id: u32, left: f32, [width, height]: [f32; 2]) -> WorldObject {
        WorldObject {
            offset_px: [left + width / 2.0 - 8.0, -8.0],
            scale: [width / 2.0, height / 2.0],
            ..WorldObject::new(SemanticId(id), [2, 2], 3, Anchor::Standing, self.wall)
        }
    }
}

/// The scene with every line mirrored: its quads read their art from right to
/// left.
fn mirrored(scene: &SceneBundle) -> Result<SceneBundle, tilewright_scene::Error> {
    with_quads(scene, |quad| {
        let [a, b, c, d] = quad.uvs;
        let uvs = if quad.reveal == Reveal::None {
            quad.uvs
        } else {
            [b, a, d, c]
        };
        Quad { uvs, ..quad }
    })
}

/// Scenes with what each shows.
pub type NamedScenes = Vec<(String, SceneBundle)>;

/// Every kind of hidden line, for renderers to be compared with the reference,
/// and the textures of all of them.
///
/// # Errors
/// Returns a scene validation error if one of them is not valid.
pub fn hidden_line_scenes()
-> Result<(Arc<FakeResourceProvider>, NamedScenes), tilewright_scene::Error> {
    let street = Street::new().ok_or(tilewright_scene::Error::InvalidValue)?;
    let mut scenes = vec![("levels".to_owned(), hidden_line_world_scene(224, 160)?)];
    let mut put = |name: String, scene| scenes.push((name, scene));
    for (name, mut view) in [
        ("lit", lit_world_view(256, 192)),
        ("cut at floors", storey_cut_world_view(256, 192)),
        ("large art", large_art_world_view(320, 224)),
    ] {
        line_all(&mut view);
        if name == "large art" {
            // Pillars cover blocks, but not with lines of their own.
            for object in &mut view.objects {
                object.hidden_line = object.hidden_line.filter(|_| object.footprint != [1, 1]);
            }
            let front = (401..).zip([[2, 2], [1, 4], [6, 3]]);
            view.objects.extend(front.map(|(id, tile)| WorldObject {
                scale: [2.0, 1.0],
                ..WorldObject::new(
                    SemanticId(id),
                    tile,
                    4,
                    Anchor::Standing,
                    world_texture(PILLAR),
                )
            }));
        }
        for zoom in [1.0, 2.0, 0.75] {
            view.camera.zoom = zoom;
            put(format!("{name} at zoom {zoom}"), compiled(&view)?);
        }
    }
    for clock in [0, 100, 200] {
        let mut view = pivot_world_view(256, 192);
        line_all(&mut view);
        view.clock_millis = clock;
        put(
            format!("frame of another size at {clock} ms"),
            compiled(&view)?,
        );
    }
    let people = |change: fn(&mut WorldObject)| {
        let mut person = street.somebody(1);
        change(&mut person);
        vec![person, street.wall(2, -3.0, [16.0, 16.0])]
    };
    let mut blade = street.wall(3, 4.0, [2.0, 12.0]);
    blade.hides = false;
    let mut before = street.somebody(4);
    before.tile = [2, 2];
    before.offset_px = [-5.0, -12.0];
    before.hidden_line = Some(GREEN);
    let mut last = street.wall(5, -8.0, [16.0, 16.0]);
    last.tile = [2, 3];
    last.offset_px[1] = -24.0;
    let cases = [
        ("person", people(|_| {})),
        ("turned", people(|person| person.rotation_degrees = 27.0)),
        ("large", people(|person| person.scale = [2.0, 0.8])),
        ("fading in", people(|person| person.alpha = 0.375)),
        (
            "library figure",
            vec![street.figure(1, 1), street.wall(2, -3.0, [16.0, 16.0])],
        ),
        (
            "library figure of twice the texels",
            vec![street.figure(1, 2), street.wall(2, -3.0, [16.0, 16.0])],
        ),
        ("behind a blade", vec![street.somebody(1), blade.clone()]),
        (
            "blade behind a wall",
            vec![
                street.somebody(1),
                WorldObject {
                    tile: [2, 1],
                    offset_px: [-4.0, 2.0],
                    ..blade
                },
                street.wall(2, -3.0, [16.0, 16.0]),
            ],
        ),
        ("two people", vec![street.somebody(1), before, last]),
    ];
    for (name, objects) in cases {
        // At 0.75 the edges of texels run through the middle of pixels, where
        // art of any kind takes the one or the other.
        for zoom in [1.0, 2.0, 3.0, 0.5, 0.8] {
            for sampling in [Sampling::Nearest, Sampling::Linear] {
                let view = Street::view(zoom, sampling, objects.clone());
                let scene = compiled(&view)?;
                put(format!("{name} at zoom {zoom}, {sampling:?}"), scene);
            }
        }
        let view = Street::view(2.0, Sampling::Nearest, objects);
        put(format!("{name}, mirrored"), mirrored(&compiled(&view)?)?);
    }
    Ok((street.resources, scenes))
}

#[cfg(test)]
mod tests {
    use super::{PALE, Street, hidden_line_scenes, line_all, person};
    use crate::{
        FakeResourceProvider, ReferenceRenderer, large_art::large_art_world_view, offscreen_target,
        storey_cut::storey_cut_world_view, texture_envelope, world_provider,
    };
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_resources::SMOOTH_SAMPLES;
    use tilewright_render_world::{Anchor, Animation, HiddenLine, WorldObject, WorldView, compile};
    use tilewright_scene::{
        Quad, Reveal, Sampling, SceneBundle, SceneLimits, SceneTables, SemanticId,
    };

    const SIDE: usize = 64;
    /// Red, with blue inside.
    const TOLD: HiddenLine = HiddenLine {
        color: [1.0, 0.0, 0.0, 1.0],
        inner: [0.0, 0.0, 1.0, 1.0],
        width: 1.0,
        light: 0.0,
    };

    /// The person behind a wall that covers all of them.
    #[rustfmt::skip]
    const COVERED: [&str; 22] = [
        "    LLLL    ",
        "   LiiiiL   ",
        "   Li  iL   ",
        "   Li  iL   ",
        "   Li  iL   ",
        "    LiiL    ",
        "  Lii  iiL  ",
        "LLi      iLL",
        "Li        iL",
        "Li        iL",
        "Li        iL",
        "Li        iL",
        "Li        iL",
        "LLi      iLL",
        "  Li ii iL  ",
        "  Li LL iL  ",
        "  Li    iL  ",
        "  Li    iL  ",
        "  Li    iL  ",
        "  Lii  iiL  ",
        "  Lii  iiL  ",
        "  LLL  LLL  ",
    ];

    fn draw(scene: &SceneBundle, resources: &Arc<FakeResourceProvider>) -> FrameOutput {
        let viewport = scene.viewport();
        ReferenceRenderer::new(offscreen_target(viewport.width, viewport.height))
            .unwrap()
            .render(RenderRequest {
                scene,
                resources: resources.clone(),
            })
            .unwrap()
    }

    fn drawn(view: &WorldView, resources: &Arc<FakeResourceProvider>) -> FrameOutput {
        draw(&compile(view, SceneLimits::default()).unwrap(), resources)
    }

    fn pixels(frame: &FrameOutput) -> Vec<[u8; 4]> {
        frame.rgba8.as_chunks().0.to_vec()
    }

    /// The view as text: `L` and `i` where a line of [`TOLD`] is, `p` for a
    /// person, `w` for a wall, else a point.
    fn told(street: &Street, zoom: f32, objects: &[WorldObject]) -> Vec<Vec<u8>> {
        let view = Street::view(zoom, Sampling::Nearest, objects.to_vec());
        let letters = pixels(&drawn(&view, &street.resources)).into_iter();
        let letters = letters.map(|pixel| match pixel {
            [255, 0, 0, _] => b'L',
            [0, 0, 255, _] => b'i',
            [150, 110, 60, _] => b'p',
            [90, 90, 100, _] => b'w',
            _ => b'.',
        });
        let letters: Vec<u8> = letters.collect();
        letters.chunks_exact(SIDE).map(<[u8]>::to_vec).collect()
    }

    fn somebody(street: &Street) -> WorldObject {
        WorldObject {
            hidden_line: Some(TOLD),
            ..street.somebody(1)
        }
    }

    /// Covers all of somebody.
    fn wide_wall(street: &Street) -> WorldObject {
        street.wall(2, -8.0, [16.0, 32.0])
    }

    /// Where lines show, with everything else blank, trimmed to them.
    fn lines(rows: &[Vec<u8>]) -> Vec<String> {
        let is_line = |letter: &u8| matches!(letter, b'L' | b'i');
        let columns = || {
            rows.iter().filter_map(|row| {
                Some((
                    row.iter().position(is_line)?,
                    row.iter().rposition(is_line)?,
                ))
            })
        };
        let (Some(left), Some(right)) = (
            columns().map(|at| at.0).min(),
            columns().map(|at| at.1).max(),
        ) else {
            return Vec::new();
        };
        let rows = rows.iter().filter(|row| row.iter().any(is_line));
        let letter = |at: &u8| if is_line(at) { char::from(*at) } else { ' ' };
        rows.map(|row| row[left..=right].iter().map(letter).collect())
            .collect()
    }

    fn enlarged(rows: &[&str], times: usize) -> Vec<String> {
        let wide = |row: &&str| {
            row.chars()
                .flat_map(|at| vec![at; times])
                .collect::<String>()
        };
        rows.iter().flat_map(|row| vec![wide(row); times]).collect()
    }

    /// The flaw in the middle and the gap between the legs get no line, and
    /// neither do the neighbours in the sheet.
    #[test]
    fn lines_follow_the_edge_of_covered_art() {
        let street = Street::new().unwrap();
        let mut objects = [somebody(&street), wide_wall(&street)];
        for (zoom, times) in [(1.0, 1), (2.0, 2)] {
            assert_eq!(
                lines(&told(&street, zoom, &objects)),
                enlarged(&COVERED, times)
            );
        }
        // Art of its own instead of a part of a sheet.
        let texels = super::texels([12, 22], person);
        let (bytes, digest) = texture_envelope(12, 22, &texels);
        let mut texture = street.person.texture;
        (texture.id.0, texture.digest) = (299, digest);
        (texture.width, texture.height) = (12, 22);
        street.resources.insert(texture.id, 1, bytes).unwrap();
        objects[0].animation = Animation::still(texture);
        assert_eq!(lines(&told(&street, 1.0, &objects)), COVERED);
        // One line, and no more, without the inner one.
        objects[0].hidden_line = Some(HiddenLine {
            inner: [0.0; 4],
            ..TOLD
        });
        let one = lines(&told(&street, 1.0, &objects));
        assert_eq!(one, COVERED.map(|row| row.replace('i', " ")));
    }

    /// A wall over a part shows that part of the lines, and no edge along the
    /// wall's own; what is in sight stays as it is.
    #[test]
    fn only_covered_parts_show() {
        let street = Street::new().unwrap();
        let person = somebody(&street);
        let whole = told(&street, 1.0, &[person.clone(), wide_wall(&street)]);
        let wall = street.wall(2, -3.0, [16.0, 16.0]);
        let part = told(&street, 1.0, &[person.clone(), wall.clone()]);
        let plain = WorldObject {
            hidden_line: None,
            ..person.clone()
        };
        let plain = told(&street, 1.0, &[plain, wall]);
        let mut shown = 0;
        for (at, letter) in part.concat().into_iter().enumerate() {
            let (whole, plain) = (whole.concat()[at], plain.concat()[at]);
            let line = matches!(whole, b'L' | b'i') && plain == b'w';
            assert_eq!(letter, if line { whole } else { plain });
            shown += usize::from(line);
        }
        assert!(shown > 30, "{shown}");
        // In plain sight there is none.
        assert!(lines(&told(&street, 1.0, &[person])).is_empty());
    }

    /// Lines are as thick on art of any size, and never thinner than a pixel.
    #[test]
    fn lines_are_as_thick_on_large_and_small_art() {
        let street = Street::new().unwrap();
        for zoom in [1.0, 2.0, 3.0] {
            let [one, two] = [1, 2].map(|detail| {
                let figure = WorldObject {
                    hidden_line: Some(TOLD),
                    ..street.figure(1, detail)
                };
                lines(&told(&street, zoom, &[figure, wide_wall(&street)]))
            });
            assert!(!one.is_empty());
            // The library's outline is as thick as a texel, so twice the
            // texels give a smaller figure.
            let thick = |rows: &[String]| {
                let middle = &rows[rows.len() / 2];
                let pale = middle.chars().take_while(|at| *at == 'L').count();
                let dark = middle
                    .chars()
                    .skip(pale)
                    .take_while(|at| *at == 'i')
                    .count();
                [pale, dark]
            };
            assert_eq!(thick(&one), thick(&two), "at zoom {zoom}");
        }
        let thick = |width: f32, zoom: f32| {
            let mut person = somebody(&street);
            person.hidden_line = Some(HiddenLine { width, ..TOLD });
            let rows = lines(&told(&street, zoom, &[person, wide_wall(&street)]));
            // From the outside of an arm.
            let rows = rows.iter().filter(|row| row.starts_with('L'));
            let pale = rows.map(|row| row.chars().take_while(|at| *at == 'L').count());
            pale.min().unwrap()
        };
        for (width, zoom, pixels) in [
            (0.0, 1.0, 1),
            (1.0, 0.5, 1),
            (1.0, 0.75, 1),
            (0.5, 2.0, 1),
            (0.5, 3.0, 2),
            (1.0, 3.0, 3),
            (2.0, 1.0, 2),
        ] {
            assert_eq!(thick(width, zoom), pixels, "{width} at zoom {zoom}");
        }
    }

    #[test]
    fn lines_fade_with_their_object() {
        let street = Street::new().unwrap();
        let mut objects = vec![somebody(&street), wide_wall(&street)];
        let whole = told(&street, 1.0, &objects).concat();
        for (alpha, expected) in [(0.5, [173, 45, 50]), (0.0, [90, 90, 100])] {
            objects[0].alpha = alpha;
            let view = Street::view(1.0, Sampling::Nearest, objects.clone());
            let faded = pixels(&drawn(&view, &street.resources));
            for (letter, pixel) in whole.iter().zip(faded) {
                if *letter == b'L' {
                    assert_eq!(pixel[..3], expected, "{alpha}");
                }
            }
        }
    }

    /// The one in front shows whole, and the one behind beside it, not across.
    #[test]
    fn of_two_hidden_people_the_front_one_is_whole() {
        let street = Street::new().unwrap();
        let behind = somebody(&street);
        let front = WorldObject {
            tile: [2, 2],
            offset_px: [-5.0, -12.0],
            semantic_id: SemanticId(4),
            ..somebody(&street)
        };
        let mut wall = street.wall(5, -8.0, [20.0, 32.0]);
        wall.tile = [2, 3];
        wall.offset_px[1] = -24.0;
        let only = |objects: &[&WorldObject]| {
            let objects: Vec<_> = objects.iter().map(|object| (*object).clone()).collect();
            told(&street, 1.0, &objects).concat()
        };
        let both = only(&[&behind, &front, &wall]);
        let (first, second) = (only(&[&front, &wall]), only(&[&behind, &wall]));
        let body = only(&[&front]);
        let mut beside = 0;
        for (at, letter) in both.into_iter().enumerate() {
            let expected = if body[at] == b'p' { &first } else { &second };
            assert_eq!(letter, expected[at]);
            beside += usize::from(body[at] != b'p' && matches!(letter, b'L' | b'i'));
        }
        assert!(beside > 20, "{beside}");
        // Somebody faded out hides no part of the one behind.
        let faded = WorldObject {
            alpha: 0.0,
            ..front.clone()
        };
        assert_eq!(only(&[&behind, &faded, &wall]), second);
        // Neither covers the other, as both have lines.
        assert!(lines(&told(&street, 1.0, &[behind, front])).is_empty());
    }

    #[test]
    fn what_hides_nobody_is_no_cover() {
        let street = Street::new().unwrap();
        let person = somebody(&street);
        let mut blade = street.wall(3, 1.0, [2.0, 12.0]);
        let seen = |objects: &[WorldObject]| told(&street, 1.0, objects);
        assert!(!lines(&seen(&[person.clone(), blade.clone()])).is_empty());
        blade.hides = false;
        let mut plain = person.clone();
        plain.hidden_line = None;
        assert_eq!(
            seen(&[person.clone(), blade.clone()]),
            seen(&[plain.clone(), blade.clone()])
        );
        // The same for art that shows through as a whole.
        plain.show_through = 1.0;
        let through = seen(&[plain.clone(), blade.clone()]);
        plain.show_through = 0.0;
        assert_eq!(through, seen(&[plain, blade.clone()]));
        // Between a person and a wall, and before the wall, it changes nothing.
        let wall = wide_wall(&street);
        blade.tile = [2, 1];
        blade.offset_px[1] += 8.0;
        let behind = seen(&[person.clone(), blade.clone(), wall.clone()]);
        assert_eq!(lines(&behind), COVERED);
        blade.tile = [2, 3];
        blade.offset_px[1] -= 24.0;
        let before = seen(&[person, wall, blade]);
        assert_eq!(lines(&before), COVERED);
    }

    /// A line has its object's light in the share it takes, the rest is its own.
    #[test]
    fn lines_take_their_share_of_the_light() {
        let street = Street::new().unwrap();
        let mut objects = vec![somebody(&street), wide_wall(&street)];
        let mut color = |light: f32| {
            objects[0].hidden_line = Some(HiddenLine {
                color: [1.0; 4],
                light,
                ..TOLD
            });
            let mut view = Street::view(1.0, Sampling::Nearest, objects.clone());
            view.lighting = Some(tilewright_render_world::Lighting {
                ambient: [0.25, 0.5, 0.75],
                ..tilewright_render_world::Lighting::default()
            });
            let frame = pixels(&drawn(&view, &street.resources));
            // The top of the head.
            frame[SIDE * 16 + SIDE / 2]
        };
        assert_eq!(color(0.0), [255; 4]);
        assert_eq!(color(1.0), [64, 128, 191, 255]);
        assert_eq!(color(0.5), [159, 191, 223, 255]);
    }

    /// What the scene's quads use.
    fn tables(scene: &SceneBundle) -> SceneTables {
        SceneTables {
            light: scene.light().cloned(),
            lines: scene.lines().to_vec(),
            ..SceneTables::default()
        }
    }

    /// Only the copies, on nothing.
    fn copies(view: &WorldView, resources: &Arc<FakeResourceProvider>) -> Vec<[u8; 4]> {
        let scene = compile(view, SceneLimits::default()).unwrap();
        let quads = scene.quads().iter().copied();
        let quads = quads.filter(|quad| quad.reveal == Reveal::Copy);
        let only = SceneBundle::from_tables(
            1,
            0,
            scene.viewport(),
            [0.0; 4],
            tables(&scene),
            quads,
            SceneLimits::default(),
        );
        pixels(&draw(&only.unwrap(), resources))
    }

    /// Cut art has lines where the whole has them, and none along the cut.
    #[test]
    fn cut_art_has_the_lines_of_the_whole() {
        let resources = world_provider().unwrap();
        for zoom in [1.0, 2.0, 0.75] {
            let mut view = storey_cut_world_view(256, 192);
            line_all(&mut view);
            view.camera.zoom = zoom;
            view.cutaway = None;
            view.lighting = None;
            view.sky = None;
            let people: Vec<_> = view
                .objects
                .iter()
                .filter(|object| object.hidden_line.is_some())
                .map(|object| object.semantic_id)
                .collect();
            let mut shown = 0;
            for id in people {
                let mut view = view.clone();
                for object in &mut view.objects {
                    if object.semantic_id != id {
                        object.hidden_line = None;
                    }
                }
                let cut = copies(&view, &resources);
                view.cut_at_floors = false;
                let whole = copies(&view, &resources);
                let cut = cut.into_iter().zip(whole).filter(|(cut, _)| cut[3] > 0);
                let other = cut.clone().filter(|(cut, whole)| cut != whole).count();
                // Pieces of the turned one take their texels from other corners.
                let allowed = if id.0 == 302 {
                    cut.clone().count() / 50
                } else {
                    0
                };
                assert!(other <= allowed, "{other} of {id:?} at zoom {zoom}");
                shown += cut.count();
            }
            assert!(shown > 100, "{shown}");
        }
        // Drawn in strips.
        let mut view = large_art_world_view(320, 224);
        view.objects
            .retain(|object| object.anchor == Anchor::Standing);
        for index in 0..view.objects.len() {
            let mut one = view.clone();
            one.objects = vec![WorldObject {
                hidden_line: Some(PALE),
                glow: None,
                contact: None,
                ..view.objects[index].clone()
            }];
            let strips = copies(&one, &resources);
            let object = &mut one.objects[0];
            let front = |axis: usize| object.tile[axis] + i64::from(object.footprint[axis]) - 1;
            (object.tile, object.footprint) = ([front(0), front(1)], [1, 1]);
            assert!(strips == copies(&one, &resources), "{index}");
        }
    }

    /// Each scene has lines to compare, which change colours only.
    #[test]
    fn lines_change_nothing_but_colours() {
        let (resources, scenes) = hidden_line_scenes().unwrap();
        assert!(scenes.len() > 100);
        let mut none = Vec::new();
        for (name, scene) in &scenes {
            let is_line = |quad: &&Quad| quad.line.is_some();
            assert!(scene.quads().iter().any(|quad| is_line(&quad)), "{name}");
            let quads = scene.quads().iter().copied();
            let without = SceneBundle::from_tables(
                1,
                scene.clock_millis(),
                scene.viewport(),
                scene.clear_color(),
                tables(scene),
                quads.filter(|quad| quad.line.is_none()),
                SceneLimits::default(),
            );
            let without = without.unwrap();
            let plain = scene.clone().with_bloom(None).unwrap();
            let (with, without) = (draw(&plain, &resources), draw(&without, &resources));
            assert_eq!(with.semantic_ids, without.semantic_ids, "{name}");
            assert_eq!(with.coverage, without.coverage, "{name}");
            if with.rgba8 == without.rgba8 {
                none.push(name.as_str());
            }
        }
        none.retain(|name| !name.starts_with("behind a blade"));
        assert!(none.is_empty(), "{none:?}");
    }

    /// With several samples a pixel, lines on whole pixels are as without.
    #[test]
    fn smooth_edges_keep_upright_lines() {
        let street = Street::new().unwrap();
        for zoom in [1.0, 2.0, 3.0] {
            let objects = vec![somebody(&street), street.wall(2, -3.0, [16.0, 16.0])];
            let view = Street::view(zoom, Sampling::Nearest, objects);
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let mut renderer = ReferenceRenderer::new(offscreen_target(64, 64)).unwrap();
            renderer.set_samples(&SMOOTH_SAMPLES);
            let resources = street.resources.clone();
            let smooth = renderer.render(RenderRequest {
                scene: &scene,
                resources,
            });
            let hard = draw(&scene, &street.resources);
            assert!(smooth.unwrap().rgba8 == hard.rgba8, "at zoom {zoom}");
        }
    }
}

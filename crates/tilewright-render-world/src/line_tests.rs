// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::{
    Anchor, Animation, Error, HeightField, HiddenLine, Lighting, MAXIMUM_LINE_WIDTH, ObjectFace,
    WorldObject, WorldView, compile,
    tests::{iso_view, texture},
};
use tilewright_scene::{EdgeLine, Quad, Reveal, SceneBundle, SceneLimits, SemanticId};

const LINE: HiddenLine = HiddenLine {
    color: [1.0, 0.5, 0.25, 1.0],
    inner: [0.0, 0.0, 0.5, 0.5],
    width: 1.0,
    light: 0.0,
};

fn art(id: u32, width: u32, height: u32) -> WorldObject {
    let texture = texture(2, width, height);
    WorldObject::new(SemanticId(id), [0, 0], 3, Anchor::Standing, texture)
}

fn person() -> WorldObject {
    WorldObject {
        hidden_line: Some(LINE),
        ..art(1, 20, 40)
    }
}

fn view(objects: Vec<WorldObject>) -> WorldView {
    iso_view(objects, HeightField::empty())
}

fn scene(view: &WorldView) -> SceneBundle {
    compile(view, SceneLimits::default()).unwrap()
}

/// The one copy in the view and its lines.
fn copy(view: &WorldView) -> (Quad, EdgeLine) {
    let scene = scene(view);
    let copies = scene.quads().iter();
    let copies: Vec<_> = copies
        .filter(|quad| quad.reveal == Reveal::Copy)
        .copied()
        .collect();
    assert_eq!(copies.len(), 1);
    (copies[0], copies[0].line.unwrap())
}

#[test]
fn only_the_copy_has_lines_and_draws_last() {
    let grass = WorldObject {
        hides: false,
        ..art(3, 10, 10)
    };
    let scene = scene(&view(vec![person(), art(2, 20, 40), grass]));
    let quads: Vec<_> = scene.quads().iter().collect();
    let kinds: Vec<_> = quads
        .iter()
        .map(|quad| (quad.semantic_id.0, quad.reveal, quad.line.is_some()))
        .collect();
    assert_eq!(
        kinds,
        [
            (1, Reveal::Seen, false),
            (2, Reveal::None, false),
            (3, Reveal::Aside, false),
            (1, Reveal::Copy, true),
        ]
    );
    assert!(quads[0].pickable && !quads[3].pickable);
    assert!(quads[2].leaves_marks());
}

#[test]
fn lines_are_whole_pixels_thick_whatever_the_scale() {
    for (width, zoom, scale, pixels) in [
        (1.0, 1.0, [1.0, 1.0], 1.0),
        (1.0, 1.0, [0.5, 2.0], 1.0),
        (0.0, 1.0, [1.0, 1.0], 1.0),
        (0.5, 3.0, [1.0, 1.0], 2.0),
        (2.0, 1.5, [1.0, 1.0], 3.0),
        (1.0, 0.5, [1.0, 1.0], 1.0),
    ] {
        let mut view = view(vec![WorldObject {
            hidden_line: Some(HiddenLine { width, ..LINE }),
            scale,
            ..person()
        }]);
        view.camera.zoom = zoom;
        let (_, line) = copy(&view);
        // Screen pixels per art pixel, and art pixels per frame.
        let pixels_of = |axis: usize, side: f64| {
            f64::from(line.step_uv[axis]) * side * f64::from(scale[axis] * zoom)
        };
        let across = [pixels_of(0, 20.0), pixels_of(1, 40.0)];
        assert!(
            across.iter().all(|across| (across - pixels).abs() < 1e-4),
            "{width} at zoom {zoom}: {across:?}"
        );
    }
    // Lines as thick as the art itself.
    let mut object = person();
    object.hidden_line = Some(HiddenLine {
        width: MAXIMUM_LINE_WIDTH,
        ..LINE
    });
    object.animation = Animation::still(texture(2, 4, 4));
    assert_eq!(copy(&view(vec![object])).1.step_uv, [1.0, 1.0]);
}

#[test]
fn lines_fade_with_the_object_and_keep_their_colours() {
    let mut object = WorldObject {
        alpha: 0.5,
        tint: [0.5, 1.0, 1.0],
        grayscale: 1.0,
        ..person()
    };
    let (quad, line) = copy(&view(vec![object.clone()]));
    assert_eq!(line.color, [1.0, 0.5, 0.25, 0.5]);
    assert_eq!(line.inner, [0.0, 0.0, 0.5, 0.25]);
    assert_eq!((quad.color, quad.grayscale), ([1.0; 4], 0.0));
    // Light reaches the copy only where its lines take a share.
    for (light, lit) in [(0.0, false), (0.5, true)] {
        object.hidden_line = Some(HiddenLine { light, ..LINE });
        let mut view = view(vec![object.clone()]);
        view.lighting = Some(Lighting::default());
        let (quad, line) = copy(&view);
        assert_eq!((line.light, quad.light.is_some()), (light, lit));
    }
}

#[test]
fn wrong_lines_are_refused() {
    let refused = |object: WorldObject| {
        assert_eq!(
            compile(&view(vec![object]), SceneLimits::default()),
            Err(Error::InvalidValue)
        );
    };
    for bad in [-0.1, 1.1, f32::NAN] {
        for line in [
            HiddenLine {
                color: [1.0, bad, 1.0, 1.0],
                ..LINE
            },
            HiddenLine {
                inner: [1.0, 1.0, 1.0, bad],
                ..LINE
            },
            HiddenLine { light: bad, ..LINE },
            HiddenLine {
                width: bad * 15.0,
                ..LINE
            },
        ] {
            refused(WorldObject {
                hidden_line: Some(line),
                ..person()
            });
        }
    }
    refused(WorldObject {
        show_through: 0.5,
        ..person()
    });
    refused(WorldObject {
        faces: vec![ObjectFace {
            ..super::face_tests::south(20.0)
        }],
        ..person()
    });
    let ground = WorldObject::new(SemanticId(1), [0, 0], 1, Anchor::Ground, texture(1, 48, 24));
    refused(WorldObject {
        hidden_line: Some(LINE),
        ..ground.clone()
    });
    refused(WorldObject {
        hides: false,
        ..ground
    });
}

/// The least number of samples that a view fits into.
fn charge(view: &WorldView) -> u64 {
    let fits = |maximum_raster_samples| {
        let limits = SceneLimits {
            maximum_raster_samples,
            ..SceneLimits::default()
        };
        compile(view, limits).is_ok()
    };
    let (mut below, mut fitting) = (0, SceneLimits::default().maximum_raster_samples);
    while below + 1 < fitting {
        let middle = u64::midpoint(below, fitting);
        if fits(middle) {
            fitting = middle;
        } else {
            below = middle;
        }
    }
    fitting
}

/// The art takes one sample a pixel, and the copy 25, or 9 without an inner
/// line; in view or not.
#[test]
fn every_sample_of_a_line_is_charged_ahead() {
    let box_of_art = 21 * 41;
    for (inner, samples) in [(LINE.inner, 26), ([0.0; 4], 10)] {
        let mut view = view(vec![WorldObject {
            hidden_line: Some(HiddenLine { inner, ..LINE }),
            ..person()
        }]);
        assert_eq!(charge(&view), box_of_art * samples);
        assert!(scene(&view).raster_samples() <= box_of_art * samples);
        assert!(scene(&view).raster_samples() >= 20 * 40 * samples);
        view.objects[0].tile = [900, 0];
        assert!(scene(&view).quads().is_empty());
        assert_eq!(charge(&view), box_of_art * samples);
    }
    let plain = view(vec![art(1, 20, 40)]);
    assert_eq!(charge(&plain), box_of_art);
    let limits = |maximum_quads| SceneLimits {
        maximum_quads,
        ..SceneLimits::default()
    };
    assert!(compile(&view(vec![person()]), limits(2)).is_ok());
    assert!(compile(&view(vec![person()]), limits(1)).is_err());
}

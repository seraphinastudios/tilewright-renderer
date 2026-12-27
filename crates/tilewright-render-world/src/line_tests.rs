// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::{
    Anchor, Animation, Error, FogField, HeightField, HiddenLine, Lighting, MAXIMUM_LINE_WIDTH,
    ObjectFace, RetainedWorld, UpdateError, Visibility, WorldObject, WorldUpdate, WorldView,
    compile,
    tests::{iso_view, texture},
};
use std::sync::Arc;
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
    (copies[0], *scene.line_of(&copies[0]).unwrap())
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
    // Of the frame that shows, which another size of art follows.
    let mut object = person();
    object.animation = Animation::uniform([texture(2, 20, 40), texture(3, 10, 80)], 100, 0);
    let mut view = view(vec![object]);
    for (clock, step) in [
        (0, [1.0 / 20.0, 1.0 / 40.0]),
        (100, [1.0 / 10.0, 1.0 / 80.0]),
    ] {
        view.clock_millis = clock;
        assert_eq!(copy(&view).1.step_uv, step, "at {clock} ms");
    }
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

/// The lines take the fog's tint themselves where no light brings it, but not its
/// greyscale.
#[test]
fn lines_take_their_share_of_the_fog() {
    for (lit, emissive, light, red) in [
        (false, false, 0.0, 1.0),
        (false, false, 0.5, 0.75),
        (false, false, 1.0, 0.5),
        (true, true, 1.0, 0.5),
        (true, false, 1.0, 1.0),
    ] {
        let mut view = view(vec![WorldObject {
            hidden_line: Some(HiddenLine { light, ..LINE }),
            emissive,
            ..person()
        }]);
        view.lighting = lit.then(Lighting::default);
        view.fog_style.tint = [0.5, 1.0, 1.0];
        view.fog_style.grayscale = 1.0;
        let fog = FogField {
            origin: [0, 0],
            width: 1,
            height: 1,
            tiles: vec![Visibility::Remembered],
        };
        view.fog.insert(0, Arc::new(fog));
        let (quad, line) = copy(&view);
        assert_eq!(
            line.color,
            [red, 0.5, 0.25, 1.0],
            "{lit} {emissive} {light}"
        );
        assert_eq!(quad.light.is_some(), lit && !emissive);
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
/// line; in view or not. Art drawn twice has one copy.
#[test]
fn every_sample_of_a_line_is_charged_ahead() {
    let box_of_art = 21 * 41;
    for (inner, double_draw, samples) in [
        (LINE.inner, false, 26),
        ([0.0; 4], false, 10),
        (LINE.inner, true, 27),
        ([0.0; 4], true, 11),
    ] {
        let mut view = view(vec![WorldObject {
            hidden_line: Some(HiddenLine { inner, ..LINE }),
            double_draw,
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
    // The same for art in strips.
    let mut long = view(vec![WorldObject {
        footprint: [5, 1],
        ..art(1, 200, 60)
    }]);
    let strips = charge(&long);
    long.objects[0].hidden_line = Some(LINE);
    assert_eq!(charge(&long), strips * 26);
    let limits = |maximum_quads| SceneLimits {
        maximum_quads,
        ..SceneLimits::default()
    };
    assert!(compile(&view(vec![person()]), limits(2)).is_ok());
    assert!(compile(&view(vec![person()]), limits(1)).is_err());
}

/// However many quads draw an object, its lines are in the scene once.
#[test]
fn each_object_has_its_lines_once() {
    let long = WorldObject {
        footprint: [5, 1],
        tile: [1, 1],
        hidden_line: Some(HiddenLine { width: 2.0, ..LINE }),
        ..art(1, 200, 60)
    };
    let mut view = view(vec![long, person_at(2, [0, 0]), art(3, 20, 40)]);
    view.lighting = Some(Lighting::default());
    let scene = scene(&view);
    let copies: Vec<_> = scene
        .quads()
        .iter()
        .filter(|quad| quad.reveal == Reveal::Copy)
        .collect();
    let of = |id: u32| copies.iter().filter(move |quad| quad.semantic_id.0 == id);
    assert!(of(1).count() > 1);
    assert_eq!((of(2).count(), of(3).count()), (1, 0));
    assert_eq!(scene.lines().len(), 2);
    for (id, width, height, thick) in [(1, 200.0, 60.0, 2.0), (2, 20.0, 40.0, 1.0)] {
        for quad in of(id) {
            let step = [thick / width, thick / height];
            assert_eq!(scene.line_of(quad).unwrap().step_uv, step, "{id}");
        }
    }
}

fn person_at(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject {
        semantic_id: SemanticId(id),
        tile,
        ..person()
    }
}

/// Lines change, come and go while nobody moves, in a world that keeps its
/// quads.
#[test]
fn a_kept_world_follows_its_lines() {
    let base = view(Vec::new());
    let camera = base.camera;
    let mut world = RetainedWorld::new(camera, SceneLimits::default());
    let blue = HiddenLine {
        color: [0.0, 0.0, 1.0, 1.0],
        ..LINE
    };
    let shining = HiddenLine { light: 1.0, ..LINE };
    let thick = HiddenLine { width: 3.0, ..LINE };
    let mut update = WorldUpdate {
        lighting: Some(Some(Lighting::default())),
        ..WorldUpdate::default()
    };
    let at_home = |id: u32| person_at(id, [i64::from(id % 2), i64::from(id / 2)]);
    for id in 1..=3 {
        update.put(at_home(id));
    }
    world.frame(update, camera, 0).unwrap();
    // Of the second and the first one: what is before them in the list moves.
    let steps = [
        (2, Some(blue)),
        (1, None),
        (2, Some(shining)),
        (2, None),
        (1, Some(thick)),
        (2, Some(LINE)),
        (3, None),
    ];
    let mut lines = [Some(LINE); 3];
    let mut last = None;
    for (id, line) in steps {
        lines[id as usize - 1] = line;
        let mut update = WorldUpdate::default();
        update.put(WorldObject {
            hidden_line: line,
            ..at_home(id)
        });
        let changed = world.frame(update, camera, 0).unwrap();
        let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
        assert!(changed == fresh, "{id}: {line:?}");
        let again = world.frame(WorldUpdate::default(), camera, 0).unwrap();
        let later = compile(&world.view(), SceneLimits::default()).unwrap();
        assert!(again == later, "{id}: {line:?}, once more");
        let shown = lines.iter().flatten().count();
        assert_eq!(fresh.lines().len(), shown);
        assert_ne!(
            last.replace(fresh.lines().to_vec()),
            Some(fresh.lines().to_vec())
        );
        for quad in fresh.quads() {
            let own = lines[quad.semantic_id.0 as usize - 1];
            let own = own.filter(|_| quad.reveal == Reveal::Copy);
            let drawn = fresh.line_of(quad);
            assert_eq!(drawn.map(|line| line.color), own.map(|line| line.color));
        }
    }
}

/// Whether they are in view or not, and in a new world or a changed one.
#[test]
fn a_view_has_room_for_so_many_lines() {
    let limits = SceneLimits {
        maximum_quads: 1 << 18,
        maximum_raster_samples: u64::MAX,
        ..SceneLimits::default()
    };
    let far = |id: u32| person_at(id, [500 + i64::from(id % 256), i64::from(id / 256)]);
    let too_many = Error::Scene(tilewright_scene::Error::TooManyLines);
    let mut update = WorldUpdate::default();
    for id in 1..=65_535 {
        update.put(far(id));
    }
    update.put(art(65_536, 20, 40));
    let camera = view(Vec::new()).camera;
    let mut world = RetainedWorld::new(camera, limits);
    assert!(world.frame(update, camera, 0).is_ok());
    let mut update = WorldUpdate::default();
    update.put(person_at(65_536, [0, 0]));
    assert_eq!(
        world.frame(update, camera, 0),
        Err(UpdateError::World(too_many))
    );
    let mut fresh = world.view();
    fresh.objects.push(far(65_537));
    assert_eq!(compile(&fresh, limits), Err(too_many));
}

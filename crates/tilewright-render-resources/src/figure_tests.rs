// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::figure_art::{
    BODY, BOOTS, CLOAK, FRAME, HAIR, HELMET, SHIELD, SWORD, Sheet, TUNIC, draw,
};
use crate::{
    ComposedFigure, Dye, DyeMaterial, Figure, FigureError, FigureLayer, FigurePart, NO_LAYER,
    OUTLINE_LAYER, Texels, compose_figure,
};
use sha2::{Digest, Sha256};

const RED: Dye = Dye {
    color: [170, 32, 36],
    material: DyeMaterial::Cloth,
};
const BLUE: Dye = Dye {
    color: [38, 62, 150],
    material: DyeMaterial::Metal,
};

fn sheet(width: u32, texels: &[[u8; 4]]) -> Sheet {
    Sheet {
        width,
        height: u32::try_from(texels.len()).unwrap() / width,
        rgba: texels.concat(),
    }
}

#[allow(clippy::unnecessary_wraps)]
fn part(source: [u32; 2], size: [u32; 2], at: [u32; 2]) -> Option<FigurePart> {
    Some(FigurePart { source, size, at })
}

/// A layer that fills one frame of its sheet's size.
fn plain<'a>(color: &'a Sheet, parts: &'a [Option<FigurePart>]) -> FigureLayer<'a> {
    FigureLayer {
        color,
        guide: None,
        lift: 0,
        dyes: [None; 4],
        parts,
    }
}

fn row(layers: &[FigureLayer<'_>], width: u32) -> Result<ComposedFigure, FigureError> {
    compose_figure(&Figure {
        frame: [width, 1],
        frames: 1,
        layers,
        outline: None,
    })
}

/// Puts whole layers together, facing all eight ways.
fn turnaround(layers: &[&[Sheet; 2]]) -> ComposedFigure {
    let parts: Vec<_> = (0..8)
        .map(|facing| part([facing * FRAME[0], 0], FRAME, [0, 0]))
        .collect();
    let layers: Vec<_> = (0..)
        .zip(layers)
        .map(|(lift, [color, guide])| FigureLayer {
            guide: Some(guide),
            lift,
            dyes: [Some(RED), Some(BLUE), None, None],
            ..plain(color, &parts)
        })
        .collect();
    compose_figure(&Figure {
        frame: FRAME,
        frames: 8,
        layers: &layers,
        outline: Some([0, 0, 0, 255]),
    })
    .unwrap()
}

/// How many pixels of a facing (1 to 8) show a layer.
fn shown(figure: &ComposedFigure, facing: usize, layer: u8) -> usize {
    let width = FRAME[0] as usize;
    figure
        .winners()
        .chunks_exact(width * 8)
        .flat_map(|row| &row[(facing - 1) * width..facing * width])
        .filter(|winner| **winner == layer)
        .count()
}

#[test]
fn depth_orders_layers_by_facing() {
    let [body, tunic, cloak, shield, sword] = [BODY, TUNIC, CLOAK, SHIELD, SWORD].map(draw);
    let figure = turnaround(&[&body, &tunic, &cloak, &shield, &sword]);
    let [tunic, cloak, shield, sword] = [1, 2, 3, 4];
    // The cloak covers the back and hangs behind a figure facing the viewer,
    // yet closes in front of its neck in the same picture.
    assert!(shown(&figure, 8, cloak) > 3 * shown(&figure, 8, tunic));
    assert!(shown(&figure, 4, tunic) > shown(&figure, 4, cloak));
    let middle = |facing: usize, up: usize| {
        figure.winners()[(54 - up) * FRAME[0] as usize * 8 + (facing - 1) * 56 + 28]
    };
    assert_eq!([middle(4, 17), middle(4, 22)], [tunic, cloak]);
    assert_eq!(middle(8, 17), cloak);
    // The shield is in front to the left and behind to the right; the sword
    // the other way round.
    assert!(shown(&figure, 6, shield) > 2 * shown(&figure, 2, shield));
    assert!(shown(&figure, 2, sword) > shown(&figure, 6, sword));
}

#[test]
fn a_helmet_replaces_hair_that_would_stick_out() {
    let [body, hair, helmet, boots] = [BODY, HAIR, HELMET, BOOTS].map(draw);
    // Depth alone hides the hair under the helmet, not the hair below it, so
    // the caller leaves the layer out.
    let both = turnaround(&[&body, &hair, &helmet, &boots]);
    assert!((1..=8).any(|facing| shown(&both, facing, 1) > 0));
    let helmet_only = turnaround(&[&body, &helmet, &boots]);
    let hair_only = turnaround(&[&body, &hair, &boots]);
    for facing in 1..=8 {
        assert!(shown(&helmet_only, facing, 1) > 50);
        assert!(shown(&hair_only, facing, 1) > 50);
    }
}

#[test]
fn each_area_takes_its_own_dye_and_the_rest_keeps_its_color() {
    let color = sheet(4, &[[128, 128, 128, 255]; 4]);
    let guide = sheet(4, &[0, 1, 2, 3].map(|area| [area, 128, 0, 255]));
    let parts = [part([0, 0], [4, 1], [0, 0])];
    let layer = FigureLayer {
        guide: Some(&guide),
        dyes: [Some(RED), Some(BLUE), None, None],
        ..plain(&color, &parts)
    };
    let figure = row(&[layer], 4).unwrap();
    assert_eq!(
        figure.pixels(),
        [
            [128, 128, 128, 255],
            [170, 32, 36, 255],
            [38, 62, 150, 255],
            // An area without a dye stays as drawn.
            [128, 128, 128, 255],
        ]
        .concat()
    );
    // Without a guide nothing is marked, so nothing is dyed.
    let unmarked = FigureLayer {
        guide: None,
        ..layer
    };
    assert_eq!(row(&[unmarked], 4).unwrap().pixels(), color.rgba);
}

#[test]
fn ramps_keep_light_and_dark() {
    for material in [DyeMaterial::Cloth, DyeMaterial::Leather, DyeMaterial::Metal] {
        for color in [[170, 32, 36], [0; 3], [255; 3], [255, 0, 0]] {
            let ramp = Dye { color, material }.ramp();
            for pair in ramp.windows(2) {
                assert!((0..3).all(|channel| pair[0][channel] <= pair[1][channel]));
            }
            // Even black and white show shadows and lights.
            let [dark, plain, light] = [0, 128, 255].map(|at| {
                ramp[at]
                    .iter()
                    .map(|channel| u32::from(*channel))
                    .sum::<u32>()
            });
            assert!(dark + 40 < plain && plain + 15 < light, "{color:?}");
        }
        assert_eq!(Dye { material, ..RED }.ramp()[128], RED.color);
    }
    let light = |material| Dye { material, ..RED }.ramp()[255][1];
    assert!(light(DyeMaterial::Leather) < light(DyeMaterial::Cloth));
    assert!(light(DyeMaterial::Cloth) < light(DyeMaterial::Metal));
}

#[test]
fn lift_alone_orders_art_without_depth() {
    let [one, two] = [[10, 0, 0, 255], [20, 0, 0, 255]].map(|texel| sheet(1, &[texel]));
    let parts = [part([0, 0], [1, 1], [0, 0])];
    let [one, two] = [&one, &two].map(|color| plain(color, &parts));
    // Equally near: the last listed shows.
    assert_eq!(row(&[one, two], 1).unwrap().winners(), [1]);
    let lifted = FigureLayer { lift: 1, ..one };
    assert_eq!(row(&[lifted, two], 1).unwrap().winners(), [0]);
    // Real depth counts together with the lift.
    let guide = sheet(1, &[[0, 131, 0, 255]]);
    let nearer = FigureLayer {
        guide: Some(&guide),
        ..two
    };
    let lifted = |lift| FigureLayer { lift, ..one };
    assert_eq!(row(&[nearer, lifted(2)], 1).unwrap().winners(), [0]);
    assert_eq!(row(&[nearer, lifted(3)], 1).unwrap().winners(), [1]);
}

#[test]
fn soft_edges_leave_no_holes() {
    let solid = sheet(3, &[[10, 0, 0, 255], [10, 0, 0, 255], [0; 4]]);
    let soft = sheet(3, &[[20, 0, 0, 200], [20, 0, 0, 100], [20, 0, 0, 100]]);
    let parts = [part([0, 0], [3, 1], [0, 0])];
    let layers = [&solid, &soft].map(|color| plain(color, &parts));
    let expected = [[20, 0, 0, 255], [10, 0, 0, 255], [20, 0, 0, 100]].concat();
    assert_eq!(row(&layers, 3).unwrap().pixels(), expected);
    // The order the layers arrive in changes nothing but ties.
    let lifted = FigureLayer {
        lift: 1,
        ..layers[1]
    };
    assert_eq!(row(&[lifted, layers[0]], 3).unwrap().pixels(), expected);
}

#[test]
fn the_most_solid_of_faint_texels_gives_the_color() {
    let behind = sheet(3, &[[10, 0, 0, 120], [10, 0, 0, 90], [10, 0, 0, 127]]);
    let front = sheet(3, &[[20, 0, 0, 2], [20, 0, 0, 90], [20, 0, 0, 128]]);
    let parts = [part([0, 0], [3, 1], [0, 0])];
    let front = FigureLayer {
        lift: 255,
        ..plain(&front, &parts)
    };
    let behind = plain(&behind, &parts);
    for layers in [[behind, front], [front, behind]] {
        assert_eq!(
            row(&layers, 3).unwrap().pixels(),
            [[10, 0, 0, 120], [20, 0, 0, 90], [20, 0, 0, 128]].concat()
        );
    }
}

#[test]
fn clear_pixels_keep_their_color() {
    // Clear texels in an area, outside, in an unknown area, and with no color.
    let color = sheet(4, &[[128, 128, 128, 0], [9, 8, 7, 0], [9, 8, 7, 0], [0; 4]]);
    let guide = sheet(4, &[1, 0, 9, 1].map(|area| [area, 128, 0, 255]));
    let parts = [part([0, 0], [4, 1], [0, 0])];
    let layer = FigureLayer {
        guide: Some(&guide),
        dyes: [Some(RED), None, None, None],
        ..plain(&color, &parts)
    };
    let expected = [[170, 32, 36, 0], [9, 8, 7, 0], [9, 8, 7, 0], [0; 4]].concat();
    // A nearer layer without a color there changes nothing.
    let empty = sheet(4, &[[0; 4]; 4]);
    let nearer = FigureLayer {
        lift: 9,
        ..plain(&empty, &parts)
    };
    let figure = row(&[layer, nearer], 4).unwrap();
    assert_eq!(figure.pixels(), expected);
    assert_eq!(figure.winners(), [NO_LAYER; 4]);
    // Whatever shows, however faint, gives its own color.
    let faint = sheet(4, &[[50, 60, 70, 1]; 4]);
    let farther = FigureLayer {
        lift: -255,
        ..plain(&faint, &parts)
    };
    assert_eq!(row(&[layer, farther], 4).unwrap().pixels(), faint.rgba);
}

#[test]
fn a_soft_edge_lies_over_the_outline() {
    let soft = sheet(
        6,
        &[
            [200, 0, 0, 1],
            [0; 4],
            [200, 100, 0, 100],
            [200, 100, 0, 128],
            [200, 100, 0, 127],
            [200, 100, 0, 40],
        ],
    );
    let parts = [part([0, 0], [6, 1], [0, 0])];
    let outlined = |line| {
        compose_figure(&Figure {
            frame: [6, 1],
            frames: 1,
            layers: &[plain(&soft, &parts)],
            outline: Some(line),
        })
        .unwrap()
    };
    let figure = outlined([0, 0, 0, 255]);
    // The line touches the solid part, and a stray faint texel gets none.
    assert_eq!(
        figure.pixels(),
        [
            [200, 0, 0, 1],
            [0; 4],
            [78, 39, 0, 255],
            [200, 100, 0, 128],
            [100, 50, 0, 255],
            [200, 100, 0, 40],
        ]
        .concat()
    );
    let line = OUTLINE_LAYER;
    assert_eq!(figure.winners(), [0, NO_LAYER, line, 0, line, 0]);
    // Over a line that is half clear, the edge counts for more.
    assert_eq!(outlined([0, 0, 0, 128]).pixels()[8..12], [112, 56, 0, 178]);
}

#[test]
fn the_outline_surrounds_the_figure_within_its_frame() {
    let dot = sheet(1, &[[10, 20, 30, 255]]);
    let parts = [
        part([0, 0], [1, 1], [2, 1]),
        None,
        part([0, 0], [1, 1], [1, 1]),
    ];
    let figure = compose_figure(&Figure {
        frame: [3, 3],
        frames: 3,
        layers: &[plain(&dot, &parts)],
        outline: Some([1, 2, 3, 200]),
    })
    .unwrap();
    let [clear, line] = [NO_LAYER, OUTLINE_LAYER];
    // The dot at the first frame's edge draws nothing into the second.
    assert_eq!(
        figure.winners(),
        [
            [clear, clear, line, clear, clear, clear, clear, line, clear],
            [clear, line, 0, clear, clear, clear, line, 0, line],
            [clear, clear, line, clear, clear, clear, clear, line, clear],
        ]
        .concat()
    );
    assert_eq!(figure.pixels()[8..12], [1, 2, 3, 200]);
    // Every clear pixel of those two touches a line, and takes its colour.
    for (index, winner) in figure.winners().iter().enumerate() {
        if *winner == clear {
            let empty = (3..6).contains(&(index % 9));
            let expected = if empty { [0; 4] } else { [1, 2, 3, 0] };
            assert_eq!(figure.pixels()[index * 4..][..4], expected, "{index}");
        }
    }
    assert_eq!([figure.width(), figure.height()], [9, 3]);
}

#[test]
fn a_light_outline_has_no_dark_rim() {
    // A white dot with dark clear texels around it.
    let mut texels = [[9, 9, 9, 0]; 49];
    texels[24] = [255; 4];
    let dot = sheet(7, &texels);
    let parts = [part([0, 0], [7, 7], [0, 0])];
    let figure = compose_figure(&Figure {
        frame: [7, 7],
        frames: 1,
        layers: &[plain(&dot, &parts)],
        outline: Some([255; 4]),
    })
    .unwrap();
    for (index, pixel) in figure.pixels().chunks_exact(4).enumerate() {
        let [x, y] = [index % 7, index / 7].map(|side| side.abs_diff(3));
        // The line is a cross, and what touches it lies within two pixels.
        let expected = match (x + y, x.max(y)) {
            (0 | 1, _) => [255; 4],
            (2 | 3, 1 | 2) => [255, 255, 255, 0],
            _ => [9, 9, 9, 0],
        };
        assert_eq!(pixel, expected, "{index}");
    }
}

#[test]
fn invalid_figures_are_refused() {
    let color = sheet(2, &[[1, 2, 3, 255]; 4]);
    let parts = [part([0, 0], [2, 1], [0, 0])];
    let layer = plain(&color, &parts);
    assert!(row(&[layer], 2).is_ok());
    assert!(row(&[], 2).is_ok());
    assert_eq!(row(&[layer], 0), Err(FigureError::Empty));
    assert_eq!(row(&[layer; 25], 2), Err(FigureError::TooManyLayers));
    assert_eq!(row(&[layer], u32::MAX), Err(FigureError::TooLarge));
    let refused = Err(FigureError::InvalidLayer(1));
    // Wider than the frame.
    assert_eq!(row(&[plain(&color, &[None]), layer], 1), refused);
    let check = |changed| assert_eq!(row(&[layer, changed], 2), refused);
    check(FigureLayer { lift: 256, ..layer });
    check(FigureLayer {
        lift: i16::MIN,
        ..layer
    });
    let short = Sheet {
        rgba: vec![0; 15],
        ..color.clone()
    };
    check(plain(&short, &parts));
    let other = sheet(1, &[[0; 4]; 4]);
    check(FigureLayer {
        guide: Some(&other),
        ..layer
    });
    for wrong in [
        &[][..],
        &[None, None],
        &[part([1, 0], [2, 1], [0, 0])],
        &[part([0, 2], [2, 1], [0, 0])],
        &[part([0, 0], [2, 2], [0, 0])],
        &[part([0, 0], [1, 1], [2, 0])],
        &[part([u32::MAX, 0], [1, 1], [0, 0])],
    ] {
        check(plain(&color, wrong));
    }
    let guide = sheet(2, &[[5, 128, 0, 255]; 4]);
    let marked = FigureLayer {
        guide: Some(&guide),
        ..layer
    };
    assert_eq!(
        row(&[layer, marked], 2),
        Err(FigureError::UnknownArea { layer: 1, area: 5 })
    );
}

/// Four layers of noise in two frames. The browser package's tests make the
/// same figure and expect the same digest.
#[test]
fn every_machine_makes_the_same_bytes() {
    let mut seed = 1_u32;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let sheets = [(); 4].map(|()| {
        let texels: Vec<_> = (0..24 * 20)
            .map(|_| {
                let [red, green, blue, _] = noise().to_le_bytes();
                let more = noise();
                let [area, depth, alpha, _] = more.to_le_bytes();
                let alpha = [0, 90, 255, 255][usize::from(alpha & 3)];
                ([red, green, blue, alpha], [area % 5, depth, 0, 255])
            })
            .collect();
        let (color, guide): (Vec<_>, Vec<_>) = texels.into_iter().unzip();
        [sheet(24, &color), sheet(24, &guide)]
    });
    let parts = [
        part([0, 0], [16, 14], [2, 1]),
        part([8, 6], [16, 14], [0, 2]),
    ];
    let materials = [DyeMaterial::Cloth, DyeMaterial::Leather, DyeMaterial::Metal];
    let layers: Vec<_> = (0_u8..)
        .zip(&sheets)
        .map(|(index, [color, guide])| FigureLayer {
            guide: (index != 3).then_some(guide as &dyn Texels),
            lift: i16::from(index) * 20 - 30,
            dyes: [0, 1, 2, 3].map(|area: u8| {
                (area != index).then(|| Dye {
                    color: [area * 80, index * 60, 200],
                    material: materials[usize::from(area + index) % 3],
                })
            }),
            ..plain(color, &parts)
        })
        .collect();
    let figure = compose_figure(&Figure {
        frame: [20, 18],
        frames: 2,
        layers: &layers,
        outline: Some([9, 8, 7, 255]),
    })
    .unwrap();
    // As a texture store keeps it.
    let sides = [figure.width(), figure.height()].map(u32::to_le_bytes);
    let envelope = [b"ATX1", &sides[0][..], &sides[1], figure.pixels()].concat();
    let digest = Sha256::digest(envelope);
    assert_eq!(
        digest[..],
        [
            0x53, 0xe3, 0x6d, 0xc0, 0x77, 0x40, 0xa2, 0xca, 0xf7, 0x29, 0x7a, 0xba, 0x78, 0x16,
            0xbf, 0xdc, 0x53, 0x2a, 0xfc, 0x90, 0xe5, 0x6c, 0x0c, 0x22, 0x41, 0xc9, 0x8d, 0x42,
            0x1a, 0xd2, 0xa1, 0xb9
        ]
    );
}

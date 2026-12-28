// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::figure_art::{
    BODY, BOOTS, CLOAK, DETAIL, FRAME, HAIR, HELMET, SHIELD, SWORD, Sheet, TUNIC, draw, draw_large,
    draw_soft, soften,
};
use crate::{
    ComposedFigure, Dye, DyeMaterial, Figure, FigureError, FigureLayer, FigurePart, NO_LAYER,
    OUTLINE_LAYER, Outline, Texels, compose_figure,
};
use sha2::{Digest, Sha256};

const RED: Dye = Dye {
    color: [170, 32, 36],
    material: DyeMaterial::Cloth,
    level: Dye::LEVEL,
};
const BLUE: Dye = Dye {
    color: [38, 62, 150],
    material: DyeMaterial::Metal,
    level: Dye::LEVEL,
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
        outline: Some(Outline::Color([0, 0, 0, 255])),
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
            let ramp = Dye {
                color,
                material,
                ..RED
            }
            .ramp();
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
fn soft_layers_lie_over_each_other_from_far_to_near() {
    let [far, middle, near] = [
        [[200, 0, 0, 255], [200, 0, 0, 255], [0; 4], [200, 0, 0, 51]],
        [[0, 200, 0, 255], [0, 200, 0, 51], [0, 200, 0, 51], [0; 4]],
        [[0, 0, 200, 51], [0, 0, 200, 51], [0, 0, 200, 51], [0; 4]],
    ]
    .map(|texels| sheet(4, &texels));
    let parts = [part([0, 0], [4, 1], [0, 0])];
    let [far, middle, near] = [(&far, 0), (&middle, 1), (&near, 2)].map(|(color, lift)| {
        let layer = plain(color, &parts);
        FigureLayer { lift, ..layer }
    });
    // Whatever the order they are listed in.
    for layers in [
        [far, middle, near],
        [near, middle, far],
        [middle, near, far],
    ] {
        let figure = row(&layers, 4).unwrap();
        assert_eq!(
            figure.pixels(),
            [
                [0, 160, 40, 255],
                [128, 32, 40, 255],
                [0, 89, 111, 92],
                [200, 0, 0, 51]
            ]
            .concat()
        );
        // The one that gives most.
        let winner = |lift| layers.iter().position(|layer| layer.lift == lift);
        let expected = [1, 0, 2, 0].map(|lift| u8::try_from(winner(lift).unwrap()).unwrap());
        assert_eq!(figure.winners(), expected);
    }
}

#[test]
fn one_layer_alone_keeps_its_soft_texels() {
    let texels: Vec<_> = (0..=255).map(|alpha| [255, 131, alpha, alpha]).collect();
    let soft = sheet(256, &texels);
    let parts = [part([0, 0], [256, 1], [0, 0])];
    // Clear ones take the colour beside them.
    assert_eq!(
        row(&[plain(&soft, &parts)], 256).unwrap().pixels()[4..],
        soft.rgba[4..]
    );
    // Also below an opaque layer that is farther away, but for what it covers.
    let floor = sheet(256, &[[9, 9, 9, 255]; 256]);
    let farther = FigureLayer {
        lift: -1,
        ..plain(&floor, &parts)
    };
    let both = row(&[plain(&soft, &parts), farther], 256).unwrap();
    assert!(both.pixels().chunks_exact(4).all(|pixel| pixel[3] == 255));
    // Thirty-two faint layers lose nothing to rounding on the way.
    let faint = sheet(1, &[[200, 100, 50, 10]]);
    let parts = [part([0, 0], [1, 1], [0, 0])];
    let share = 1.0 - (1.0 - 10.0 / 255.0_f64).powi(32);
    let pixel = row(&[plain(&faint, &parts); 32], 1).unwrap();
    assert_eq!(pixel.pixels()[..3], [200, 100, 50]);
    assert!((f64::from(pixel.pixels()[3]) - share * 255.0).abs() < 0.6);
}

#[test]
fn a_soft_hem_is_dyed_before_it_is_blended() {
    let grey = [128, 128, 128, 255];
    let legs = sheet(1, &[grey]);
    let hem = sheet(1, &[[128, 128, 128, 153]]);
    let guides = [(1, 128), (2, 130)].map(|(area, depth)| sheet(1, &[[area, depth, 0, 255]]));
    let parts = [part([0, 0], [1, 1], [0, 0])];
    let layers = [&legs, &hem].map(|color| plain(color, &parts));
    let layers = [
        FigureLayer {
            guide: Some(&guides[0]),
            dyes: [Some(BLUE), None, None, None],
            ..layers[0]
        },
        FigureLayer {
            guide: Some(&guides[1]),
            dyes: [None, Some(RED), None, None],
            ..layers[1]
        },
    ];
    // 0.6 of the red and 0.4 of the blue.
    assert_eq!(row(&layers, 1).unwrap().pixels(), [117, 44, 82, 255]);
}

/// Every layer drawn soft and put together, against the whole figure drawn at
/// once in fine detail and shrunk: the body with hair and boots, a tunic over
/// it, a cloak over both, a sword arm and a shield in front.
#[test]
fn soft_layers_make_the_figure_that_was_drawn_at_once() {
    let blobs = [BODY, HAIR, BOOTS, TUNIC, CLOAK, SHIELD, SWORD];
    let compose = |layers: &[[Sheet; 2]], detail: u32| {
        let frame = FRAME.map(|side| side * detail);
        let parts: Vec<_> = (0..8)
            .map(|facing| part([facing * frame[0], 0], frame, [0, 0]))
            .collect();
        let layers: Vec<_> = layers
            .iter()
            .map(|[color, guide]| FigureLayer {
                guide: Some(guide),
                dyes: [Some(RED), Some(BLUE), None, None],
                ..plain(color, &parts)
            })
            .collect();
        compose_figure(&Figure {
            frame,
            frames: 8,
            layers: &layers,
            outline: None,
        })
        .unwrap()
    };
    let soft = compose(&blobs.map(draw_soft), 1);
    let large = compose(&blobs.map(|blobs| draw_large(blobs, DETAIL)), DETAIL);
    let expected = soften(&Sheet {
        width: large.width(),
        height: large.height(),
        rgba: large.pixels().to_vec(),
    });
    let mut worst = 0;
    let mut inside = [0_u32; 2];
    let mut sum = 0;
    for (made, drawn) in soft
        .pixels()
        .chunks_exact(4)
        .zip(expected.rgba.chunks_exact(4))
    {
        worst = worst.max(made[3].abs_diff(drawn[3]));
        if drawn[3] == 255 {
            inside[usize::from(made[3] < 255)] += 1;
            sum += (0..3)
                .map(|channel| u32::from(made[channel].abs_diff(drawn[channel])))
                .sum::<u32>();
        }
    }
    // Where the rims of two layers meet over nothing, a little shines through:
    // here in a dozen pixels, in which no layer runs on under another.
    let [full, thin] = inside;
    assert!(
        full > 4_000 && thin <= 12 && worst <= 64,
        "{inside:?} {worst}"
    );
    assert!(sum < full * 3 * 3, "{sum} for {full} pixels");
}

#[test]
fn clear_pixels_take_the_color_beside_them() {
    // The sheet lost the colors of its clear texels, but for one.
    let texels = [[200, 100, 40, 255], [0, 200, 80, 1], [0; 4], [0; 4]];
    let art = sheet(2, &texels);
    let parts = [part([0, 0], [2, 1], [1, 1]), part([0, 0], [1, 1], [0, 0])];
    let own = [[7, 7, 7, 0]; 15];
    let own = sheet(5, &own);
    let wide = [part([0, 0], [5, 3], [0, 0]), None];
    let figure = compose_figure(&Figure {
        frame: [5, 3],
        frames: 2,
        layers: &[plain(&own, &wide), plain(&art, &parts)],
        outline: None,
    })
    .unwrap();
    let one = [200, 100, 40, 0];
    let faint = [0, 200, 80, 0];
    // The faint pixel counts for one part in 256.
    let both = [199, 100, 40, 0];
    let far = [7, 7, 7, 0];
    let shown = [texels[0], texels[1]];
    // Nothing crosses to the next frame.
    let rows = [
        [
            one, both, both, faint, far, texels[0], one, [0; 4], [0; 4], [0; 4],
        ],
        [
            one, shown[0], shown[1], faint, far, one, one, [0; 4], [0; 4], [0; 4],
        ],
        [
            one, both, both, faint, far, [0; 4], [0; 4], [0; 4], [0; 4], [0; 4],
        ],
    ];
    assert_eq!(figure.pixels(), rows.as_flattened().as_flattened());
    // Both show at the right edge of their frame, so the left one of the second
    // lies between them.
    let art = sheet(2, &[[200, 0, 0, 255], [0, 0, 200, 255]]);
    let parts = [part([0, 0], [1, 1], [1, 0]), part([1, 0], [1, 1], [1, 0])];
    let figure = compose_figure(&Figure {
        frame: [2, 1],
        frames: 2,
        layers: &[plain(&art, &parts)],
        outline: None,
    })
    .unwrap();
    assert_eq!(figure.pixels()[8..12], [0, 0, 200, 0]);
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

/// Sheets may be saved without the colours of their clear texels, and guides
/// without what lies below them: docs/FIGURES.md says so.
#[test]
fn what_clear_texels_hold_never_shows() {
    let mut state = 7_u32;
    let mut byte = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state.to_be_bytes()[0]
    };
    let [width, height] = [24_u32, 18];
    let mut clear = 0;
    for outline in [
        None,
        Some(Outline::Color([1, 2, 3, 255])),
        Some(Outline::Shade(165)),
    ] {
        // Mostly clear, so that much of the figure is an edge.
        let sheets: [[Sheet; 2]; 3] = std::array::from_fn(|_| {
            let texels = |of: &mut dyn FnMut() -> [u8; 4]| {
                let texels: Vec<_> = (0..width * height).map(|_| of()).collect();
                sheet(width, &texels)
            };
            let color = texels(&mut || {
                let alpha = [0, 0, 0, 0, 0, 3, 130, 255][usize::from(byte() >> 5)];
                [byte(), byte(), byte(), alpha]
            });
            let guide = texels(&mut || [byte() % 5, byte(), byte(), 255]);
            [color, guide]
        });
        let cleared = sheets.each_ref().map(|[color, guide]| {
            let [mut color, mut guide] = [color, guide].map(|sheet| sheet.rgba.clone());
            for (color, guide) in color.chunks_exact_mut(4).zip(guide.chunks_exact_mut(4)) {
                if color[3] == 0 {
                    color.fill(0);
                    guide.fill(0);
                }
            }
            [color, guide].map(|rgba| Sheet {
                width,
                height,
                rgba,
            })
        });
        let parts = [part([0, 0], [width, height], [0, 0])];
        let [full, bare] = [&sheets, &cleared].map(|sheets| {
            let layers = sheets.each_ref().map(|[color, guide]| FigureLayer {
                guide: Some(guide),
                dyes: [Some(RED), Some(BLUE), None, Some(RED)],
                ..plain(color, &parts)
            });
            compose_figure(&Figure {
                frame: [width, height],
                frames: 1,
                layers: &layers,
                outline,
            })
            .unwrap()
        });
        assert_eq!(full.winners(), bare.winners());
        let shows = |x: usize, y: usize| full.winners()[y * width as usize + x] != NO_LAYER;
        let [across, down] = [width as usize, height as usize];
        for (index, (full, bare)) in (full.pixels().chunks_exact(4))
            .zip(bare.pixels().chunks_exact(4))
            .enumerate()
        {
            let [x, y] = [index % across, index / across];
            // Smooth sampling reaches one pixel past what shows, corners included.
            let reached = (y.saturating_sub(1)..down.min(y + 2))
                .any(|y| (x.saturating_sub(1)..across.min(x + 2)).any(|x| shows(x, y)));
            if reached {
                assert_eq!(full, bare, "{x}, {y}");
            }
            clear += usize::from(reached && !shows(x, y));
        }
    }
    assert!(clear > 20, "{clear} clear pixels beside the figure");
}

#[test]
fn the_outline_lies_under_a_soft_edge_and_is_as_soft() {
    let solid = [200, 100, 0, 255];
    for (alpha, under, beside) in [
        // The mean of the edge and the black line below it, and the line beside.
        (64, [50, 25, 0, 255], 64),
        (128, [100, 50, 0, 255], 128),
        (191, [150, 75, 0, 255], 191),
        (255, solid, 255),
        (0, [0, 0, 0, 255], 0),
    ] {
        let edge = [200, 100, 0, alpha];
        let art = sheet(4, &[solid, edge, [0; 4], [0; 4]]);
        let parts = [part([0, 0], [4, 1], [0, 0])];
        let outlined = |outline| {
            compose_figure(&Figure {
                frame: [4, 1],
                frames: 1,
                layers: &[plain(&art, &parts)],
                outline: Some(outline),
            })
            .unwrap()
        };
        let figure = outlined(Outline::Color([0, 0, 0, 255]));
        let pixels: Vec<_> = figure.pixels().chunks_exact(4).collect();
        assert_eq!(pixels[..2], [solid, under], "{alpha}");
        assert_eq!(pixels[2], [0, 0, 0, beside], "{alpha}");
        let line = |shows| if shows { OUTLINE_LAYER } else { 0 };
        assert_eq!(figure.winners()[1], line(alpha < 128), "{alpha}");
        // A shade of the edge's own colour, however faint the edge is.
        let shaded = outlined(Outline::Shade(128));
        if alpha > 0 {
            assert_eq!(shaded.pixels()[8..12], [100, 50, 0, beside], "{alpha}");
        }
        // A line that is half clear fills half of what is free.
        let half = outlined(Outline::Color([0, 0, 0, 128]));
        let free = 255 - u32::from(alpha);
        let filled = u32::from(alpha) + (free * 128 + 127) / 255;
        assert_eq!(u32::from(half.pixels()[7]), filled, "{alpha}");
    }
}

#[test]
fn a_line_too_faint_to_show_is_no_line() {
    let texel = [255, 255, 255, 3];
    let art = sheet(5, &[[0; 4], texel, [0; 4], [0; 4], [0; 4]]);
    let parts = [part([0, 0], [5, 1], [0, 0])];
    let figure = compose_figure(&Figure {
        frame: [5, 1],
        frames: 1,
        layers: &[plain(&art, &parts)],
        outline: Some(Outline::Color([90, 60, 30, 40])),
    })
    .unwrap();
    let beside = [255, 255, 255, 0];
    assert_eq!(
        figure.pixels(),
        [beside, texel, beside, [0; 4], [0; 4]].concat()
    );
    let none = NO_LAYER;
    assert_eq!(figure.winners(), [none, 0, none, none, none]);
}

#[test]
fn what_is_evenly_faint_gets_no_line_inside() {
    let faint = [200, 100, 0, 100];
    let art = sheet(3, &[faint; 9]);
    let parts = [part([0, 0], [3, 3], [1, 1])];
    let figure = compose_figure(&Figure {
        frame: [5, 5],
        frames: 1,
        layers: &[plain(&art, &parts)],
        outline: Some(Outline::Shade(128)),
    })
    .unwrap();
    for (index, pixel) in figure.pixels().chunks_exact(4).enumerate() {
        let [x, y] = [index % 5, index / 5].map(|side| side == 0 || side == 4);
        let expected = match (x, y) {
            (false, false) => faint,
            (true, true) => [100, 50, 0, 0],
            _ => [100, 50, 0, 100],
        };
        assert_eq!(pixel, expected, "{index}");
    }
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
        outline: Some(Outline::Color([1, 2, 3, 200])),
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
        outline: Some(Outline::Color([255; 4])),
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
fn a_shaded_outline_takes_a_dark_shade_of_what_it_touches() {
    let texels = [
        [200, 100, 40, 255],
        [0; 4],
        [100, 50, 20, 51],
        [0; 4],
        [0; 4],
    ];
    let art = sheet(5, &texels);
    let parts = [part([0, 0], [5, 1], [0, 1])];
    let figure = compose_figure(&Figure {
        frame: [5, 3],
        frames: 1,
        layers: &[plain(&art, &parts)],
        outline: Some(Outline::Shade(165)),
    })
    .unwrap();
    // 165/256 of the solid pixel, of the faint one, and of both, in which the
    // solid one counts for five times as much.
    let [one, faint, both] = [[129, 64, 26], [64, 32, 13], [118, 59, 24]];
    let line = |[red, green, blue]: [u8; 3], alpha| [red, green, blue, alpha];
    // Clear pixels take the colour of the lines they touch, by alpha as well.
    let above = [line(one, 255), line([118, 59, 24], 0), line(faint, 51)];
    assert_eq!(figure.pixels()[..12], above.concat());
    let middle = [texels[0], line(both, 255), texels[2], line(faint, 51)];
    assert_eq!(figure.pixels()[20..36], middle.concat());
    let line = OUTLINE_LAYER;
    assert_eq!(figure.winners()[5..10], [0, line, 0, line, NO_LAYER]);
}

#[test]
fn a_level_dyes_dark_and_light_art_alike() {
    for material in [DyeMaterial::Cloth, DyeMaterial::Metal] {
        let ramp = |level| {
            Dye {
                material,
                level,
                ..RED
            }
            .ramp()
        };
        let usual = ramp(Dye::LEVEL);
        for level in [1, 62, 111, 200, 255] {
            let stretched = ramp(level);
            // Plainly lit art becomes the dye itself, and black stays black.
            assert_eq!(stretched[usize::from(level)], RED.color, "{level}");
            assert_eq!(stretched[0], usual[0]);
            assert!(
                stretched
                    .windows(2)
                    .all(|pair| (0..3).all(|channel| pair[0][channel] <= pair[1][channel]))
            );
        }
        // Half as light as plainly lit is so at every level.
        assert_eq!(ramp(62)[31], usual[64]);
        assert_eq!(ramp(62)[93], usual[192]);
        assert_eq!(ramp(62)[124..], [usual[255]; 132]);
    }
    let color = sheet(1, &[[62, 62, 62, 255]]);
    let guide = sheet(1, &[[1, 128, 0, 255]]);
    let parts = [part([0, 0], [1, 1], [0, 0])];
    let layer = FigureLayer {
        guide: Some(&guide),
        dyes: [Some(Dye { level: 62, ..RED }), None, None, None],
        ..plain(&color, &parts)
    };
    assert_eq!(row(&[layer], 1).unwrap().pixels(), [170, 32, 36, 255]);
}

#[test]
fn invalid_figures_are_refused() {
    let color = sheet(2, &[[1, 2, 3, 255]; 4]);
    let parts = [part([0, 0], [2, 1], [0, 0])];
    let layer = plain(&color, &parts);
    assert!(row(&[layer], 2).is_ok());
    assert!(row(&[], 2).is_ok());
    assert!(row(&[layer; 32], 2).is_ok());
    assert_eq!(row(&[layer], 0), Err(FigureError::Empty));
    assert_eq!(row(&[layer; 33], 2), Err(FigureError::TooManyLayers));
    assert_eq!(row(&[layer], u32::MAX), Err(FigureError::TooLarge));
    assert!(row(&[layer], 32_768).is_ok());
    assert_eq!(row(&[layer], 32_769), Err(FigureError::TooLarge));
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
    // However faint: a soft edge needs the area of what it is the edge of.
    let faint = sheet(2, &[[1, 2, 3, 1]; 4]);
    let faint = FigureLayer {
        color: &faint,
        ..marked
    };
    assert_eq!(
        row(&[layer, faint], 2),
        Err(FigureError::UnknownArea { layer: 1, area: 5 })
    );
    let refused = compose_figure(&Figure {
        frame: [1, 1],
        frames: 1,
        layers: &[],
        outline: Some(Outline::Shade(0)),
    });
    assert_eq!(refused, Err(FigureError::InvalidShade));
}

/// The digests, as a texture store keeps them, of four layers of noise in two
/// frames: without a line, with one colour and with a shade. `alphas` are the
/// ones the noise takes. The browser package's tests make the same figures and
/// expect the same digests.
fn digests(alphas: [u8; 4]) -> [String; 3] {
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
                let alpha = alphas[usize::from(alpha & 3)];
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
                    level: [Dye::LEVEL, 62, 111, 230][usize::from(area ^ index)],
                })
            }),
            ..plain(color, &parts)
        })
        .collect();
    [
        None,
        Some(Outline::Color([9, 8, 7, 255])),
        Some(Outline::Shade(165)),
    ]
    .map(|outline| {
        let figure = compose_figure(&Figure {
            frame: [20, 18],
            frames: 2,
            layers: &layers,
            outline,
        })
        .unwrap();
        let sides = [figure.width(), figure.height()].map(u32::to_le_bytes);
        let envelope = [b"ATX1", &sides[0][..], &sides[1], figure.pixels()].concat();
        Sha256::digest(envelope)
            .iter()
            .fold(String::new(), |hex, byte| format!("{hex}{byte:02x}"))
    })
}

#[test]
fn every_machine_makes_the_same_bytes() {
    // Art without soft edges, then with them.
    assert_eq!(
        digests([0, 255, 255, 255]),
        [
            "425f27fdbaac4c1100613404015195282b9ec8e0f4c37358ab4b4f094884ca31",
            "72deb6380ab9947dfbd33f0c0c9e255b29d1deda843a39bd02cc4dc8860ab10c",
            "ad7698a17110c53126513ca6ec61bd56b35733e00d35279e345fb38b31b95e50",
        ]
    );
    assert_eq!(
        digests([0, 90, 200, 255]),
        [
            "61326c32bdc69a9f770df45b7d6a681b17252eb5888238ed47c3c518e6f692a9",
            "03ffaa08c1d5972dd21bb7310a1554efb6f9fa2163fc9bfe07920358c774c912",
            "b5a834de50eb1fdb6fdb9da9f74fa161ad1e3f9f08627b21bbce41b18630b716",
        ]
    );
}

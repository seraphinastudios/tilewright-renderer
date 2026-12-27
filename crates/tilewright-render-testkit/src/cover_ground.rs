// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What lies in a compiled world, as the reference draws it: a street, a house
//! with and without its roof, a bridge and a corner that nobody has seen.

use crate::{ReferenceRenderer, cover_provider, cover_textures, offscreen_target};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_api::{RenderRequest, Renderer};
use tilewright_render_world::{
    AmbientField, Anchor, BlockShape, Camera, Cover, EaveShape, FogField, FogStyle, HeightField,
    LandField, LandTile, Light, Lighting, Material, Opening, Projection, RetainedWorld, Shape,
    ShapeArt, ShapePlace, Side, Sky, TextureRef, TileRect, Visibility, Wall, WallField, WallShape,
    WallSide, WorldObject, WorldUpdate, WorldView, compile, shape_faces,
};
use tilewright_scene::{CoverAmount, CoverJoints, CoverKind, CoverLook, SceneLimits, SemanticId};

const SIDE: i64 = 20;
const AREA: TileRect = TileRect {
    origin: [0, 0],
    width: 20,
    height: 20,
};

fn indoors([x, y]: [i64; 2]) -> bool {
    (4..9).contains(&x) && (5..10).contains(&y)
}

fn hidden([x, y]: [i64; 2]) -> bool {
    x + y < 8
}

fn kind(patch_share: u8, joints: CoverJoints) -> CoverKind {
    CoverKind {
        holds: 255,
        joints,
        patch_share,
        joint_share: if joints == CoverJoints::None { 0 } else { 40 },
        grain_share: 60,
        soft: 20,
        trodden: 0,
    }
}

fn each<T>(tile: impl Fn([i64; 2]) -> T) -> Vec<T> {
    (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| [x, y]))
        .map(tile)
        .collect()
}

#[allow(clippy::too_many_lines)]
fn view(projection: Projection, amount: Option<u8>) -> WorldView {
    let arts = cover_textures();
    let art = |name: &str| {
        let (_, id, [width, height], digest) = *arts.iter().find(|(own, ..)| *own == name).unwrap();
        TextureRef {
            id,
            revision: 1,
            digest,
            width,
            height,
        }
    };
    let camera = Camera {
        projection,
        center: [10.0, 9.0],
        zoom: 1.0,
        width: 640,
        height: 420,
        sampling: tilewright_scene::Sampling::Nearest,
    };
    let mut world = RetainedWorld::new(camera.on_whole_pixels(), SceneLimits::default());
    let mut update = WorldUpdate::default();
    let mut put = |tile: [i64; 2], surface, name: &str, kind| {
        let id = SemanticId(u32::try_from(update.objects.len() + 1).unwrap());
        update.put(WorldObject {
            surface,
            cover: kind,
            ..WorldObject::new(id, tile, 0, Anchor::Ground, art(name))
        });
    };
    for tile in each(|tile| tile) {
        let street = (11..14).contains(&tile[0]);
        let (name, kind) = match (indoors(tile), street) {
            (true, _) => ("cover-sand", Some(1)),
            (_, true) => ("cover-paving", Some(0)),
            _ => ("cover-grass", Some(1)),
        };
        // One tile that holds nothing.
        put(tile, 0, name, kind.filter(|_| tile != [16, 12]));
    }
    for x in 9..18 {
        put([x, 15], 1, "cover-paving", Some(0));
    }
    // Large things at the edge of what is seen, and of what is in sight.
    for (id, tile) in (10_000..).zip([[2, 2], [15, 6]]) {
        let id = SemanticId(id);
        update.put(WorldObject {
            footprint: [3, 3],
            scale: [2.0; 2],
            ..WorldObject::new(id, tile, 0, Anchor::Standing, art("cover-blocks"))
        });
    }
    let bridge = HeightField {
        origin: [9, 15],
        width: 9,
        height: 1,
        heights: vec![Some(20); 9],
    };
    update.surfaces.insert((0, 1), Some(Arc::new(bridge)));
    let fog = |tile: [i64; 2]| match tile {
        tile if hidden(tile) => Visibility::Unseen,
        [x, _] if x > 16 => Visibility::Remembered,
        _ => Visibility::Visible,
    };
    let fog = FogField {
        origin: [0, 0],
        width: 20,
        height: 20,
        tiles: each(fog),
    };
    update.fog.insert(0, Some(Arc::new(fog)));
    update.fog_style = Some(FogStyle::default());
    let wall = |[x, y]: [i64; 2]| {
        let mut wall = Wall::default();
        let door = [x, y] == [8, 7];
        if indoors([x, y]) {
            for (side, next) in [[x, y - 1], [x + 1, y], [x, y + 1], [x - 1, y]]
                .into_iter()
                .enumerate()
            {
                if !indoors(next) && !door {
                    wall.sides[side] = 255;
                }
            }
        }
        wall
    };
    let walls = WallField {
        origin: [0, 0],
        width: 20,
        height: 20,
        tiles: each(wall),
    };
    update.walls.insert(0, Some(Arc::new(walls)));
    let land = |tile: [i64; 2]| {
        // More beside the street than on it.
        let place = |x: i64| if (12..=13).contains(&x) { 0 } else { 200 };
        let [one, other] = [place(tile[0]), place(tile[0] + 1)];
        let under_bridge = tile[1] == 15 && (9..18).contains(&tile[0]);
        Some(LandTile {
            open: if indoors(tile) || under_bridge {
                0
            } else {
                255
            },
            open_above: 255,
            place: [one, other, other, one],
            place_above: [255; 4],
            ..LandTile::default()
        })
    };
    let land = LandField::new(AREA, &each(land)).unwrap();
    update.land.insert(0, Some(Arc::new(land)));
    update.cover = Some(amount.map(|amount| Cover {
        amounts: [CoverAmount {
            least: amount / 4,
            most: amount,
        }; 8],
        kinds: vec![kind(78, CoverJoints::Dark), kind(118, CoverJoints::None)],
        look: CoverLook::default(),
    }));
    world.frame(update, camera.on_whole_pixels(), 0).unwrap();
    world.view()
}

/// The picture, and which object each pixel shows.
fn picture(view: &WorldView) -> (Vec<u8>, Vec<u32>) {
    let scene = compile(view, SceneLimits::default()).unwrap();
    let target = offscreen_target(view.camera.width, view.camera.height);
    let mut renderer = ReferenceRenderer::new(target).unwrap();
    let resources = cover_provider().unwrap();
    let request = RenderRequest {
        scene: &scene,
        resources,
    };
    let frame = renderer.render(request).unwrap();
    (frame.rgba8, frame.semantic_ids)
}

const PROJECTIONS: [Projection; 2] = [
    Projection::Isometric {
        tile_width: 48,
        tile_height: 24,
    },
    Projection::TopDown { tile_size: 24 },
];

fn fog_of(projection: Projection) -> BTreeMap<i16, Arc<FogField>> {
    view(projection, None).fog
}

#[test]
fn cover_that_is_not_there_changes_no_pixel() {
    for projection in PROJECTIONS {
        for smooth in [false, true] {
            let show = |amount| {
                let mut view = view(projection, amount);
                view.smooth_edges = smooth;
                // None of these counts without lighting.
                let lamp = Light::new([12.5, 9.5], 4.0, [1.0, 0.5, 0.2]);
                view.lights.insert(1, lamp);
                view.sky = Some(Sky {
                    open: [0.5; 3],
                    ..Sky::default()
                });
                let dim = AmbientField {
                    origin: [0, 0],
                    width: 20,
                    height: 20,
                    tiles: vec![[90; 3]; 400],
                };
                view.ambient.insert(0, Arc::new(dim));
                picture(&view).0
            };
            // The view with cover takes plain light, the other none.
            assert!(show(None) == show(Some(0)), "{projection:?} {smooth}");
            for roof in [Roof::None, Roof::Half, Roof::Whole] {
                let mut view = street(projection, 0, roof);
                view.smooth_edges = smooth;
                view.fog = fog_of(projection);
                let with = picture(&view).0;
                view.cover = None;
                let count = with
                    .chunks(4)
                    .zip(picture(&view).0.chunks(4))
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(count, 0, "{projection:?} {smooth} {roof:?}");
            }
        }
    }
}

#[test]
fn snow_lies_where_the_land_is_open_and_seen() {
    for projection in PROJECTIONS {
        let bare = view(projection, Some(0));
        let (before, ids) = picture(&bare);
        for (amount, light) in [(120, false), (255, false), (255, true)] {
            let mut snowed = view(projection, Some(amount));
            let mut before = before.clone();
            if light {
                snowed.lighting = Some(Lighting {
                    ambient: [0.5, 0.5, 0.7],
                    ..Lighting::default()
                });
                let bare = WorldView {
                    cover: bare.cover.clone(),
                    ..snowed.clone()
                };
                before = picture(&bare).0;
            }
            let (after, _) = picture(&snowed);
            let mut changed: BTreeMap<u32, [u32; 2]> = BTreeMap::new();
            for ((before, after), id) in before.chunks_exact(4).zip(after.chunks_exact(4)).zip(&ids)
            {
                let count = changed.entry(*id).or_default();
                count[0] += u32::from(before != after);
                count[1] += 1;
            }
            let mut white = 0;
            for object in &snowed.objects {
                let Some([changed, all]) = changed.get(&object.semantic_id.0).copied() else {
                    continue;
                };
                let tile = object.tile;
                // The door stands open, so a little drifts in around it.
                let beside_door = tile[0] == 8 && (6..9).contains(&tile[1]);
                if object.cover.is_none() || hidden(tile) || indoors(tile) && !beside_door {
                    assert_eq!(changed, 0, "{tile:?}");
                } else if object.surface > 0 && amount == 255 {
                    assert!(changed * 10 > all * 9, "{tile:?}: {changed} of {all}");
                    white += 1;
                }
            }
            assert!(white == 9 || amount < 255, "{white}");
            // Some of the street shows at first, and more lies beside it.
            let share = |x: i64| {
                let own = snowed.objects.iter().filter(|object| {
                    object.tile[0] == x && (9..14).contains(&object.tile[1]) && object.surface == 0
                });
                let sums = own.filter_map(|object| changed.get(&object.semantic_id.0));
                let [changed, all] =
                    sums.fold([0; 2], |sum, one| [sum[0] + one[0], sum[1] + one[1]]);
                f64::from(changed) / f64::from(all)
            };
            assert!(share(12) < share(14), "{} {}", share(12), share(14));
            assert!(share(14) > 0.15);
        }
    }
}

/// How much of the house's roof is there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Roof {
    None,
    /// It comes or goes.
    Half,
    Whole,
}

fn material(name: &str, side: &str, tiles: [f32; 2]) -> Material {
    let arts = cover_textures();
    let art = |name: &str| {
        let (_, id, [width, height], digest) = *arts.iter().find(|(own, ..)| *own == name).unwrap();
        ShapeArt {
            texture: TextureRef {
                id,
                revision: 1,
                digest,
                width,
                height,
            },
            rect: None,
        }
    };
    Material {
        south: art(side),
        east: art(side),
        top: art(name),
        tiles,
        rise: 32.0,
    }
}

const WALL_HEIGHT: f32 = 40.0;
const GARDEN: std::ops::Range<i64> = 9..18;

/// How high the roof lies over a corner of a tile: it rises from all sides.
fn roof_height([x, y]: [i64; 2]) -> f32 {
    let inwards = (x - 4).min(9 - x).min(y - 5).min(10 - y);
    WALL_HEIGHT
        + if inwards > 1 {
            26.0
        } else {
            13.0 * f32::from(u8::from(inwards == 1))
        }
}

/// The house with its walls and roof, and a garden wall that goes on from its
/// back wall to the street and past it. All of it is seen.
#[allow(clippy::too_many_lines)]
fn street(projection: Projection, amount: u8, roof: Roof) -> WorldView {
    let mut view = view(projection, Some(amount));
    let tiles = each(|_| Visibility::Visible);
    let fog = FogField {
        tiles,
        ..(*view.fog[&0]).clone()
    };
    view.fog.insert(0, Arc::new(fog));
    let mut id = 20_000;
    let mut put = |tile: [i64; 2], shapes: &[Shape], roof: Option<f32>| {
        let place = ShapePlace { tile, projection };
        id += 1;
        let blocks = material("cover-blocks", "cover-blocks", [2.0; 2]);
        let object = WorldObject {
            cover: Some(0),
            faces: shape_faces(&place, shapes).unwrap(),
            overhead: roof.is_some(),
            alpha: roof.unwrap_or(1.0),
            ..WorldObject::new(
                SemanticId(id),
                tile,
                3 + u16::from(roof.is_some()),
                Anchor::Standing,
                blocks.top.texture,
            )
        };
        view.objects.push(object);
    };
    for tile in each(|tile| tile) {
        let [x, y] = tile;
        let stands = |next: [i64; 2]| indoors(tile) != indoors(next);
        let (south, east) = (stands([x, y + 1]), stands([x + 1, y]));
        let garden = y == 4 && GARDEN.contains(&x) && !(11..14).contains(&x);
        let window = || {
            WallSide::Opening(Box::new(Opening {
                span: [0.25, 0.75],
                heights: [14.0, 30.0],
                arch: 0.0,
                depth: 0.15,
                panes: Vec::new(),
                frame: None,
            }))
        };
        let door = || {
            WallSide::Opening(Box::new(Opening {
                span: [0.2, 0.8],
                heights: [0.0, 32.0],
                arch: 8.0,
                depth: 0.15,
                panes: Vec::new(),
                frame: None,
            }))
        };
        let side = |there: bool, open: bool, what: &dyn Fn() -> WallSide| match (there, open) {
            (false, _) => WallSide::Open,
            (true, false) => WallSide::Solid,
            (true, true) => what(),
        };
        let post = tile == [3, 4];
        if south || east || post || garden {
            let wall = WallShape {
                south: side(south || garden, x == 6, &window),
                east: side(east, y == 7, if x == 8 { &door } else { &window }),
                height: if garden { 18.0 } else { WALL_HEIGHT },
                base: 0.0,
                thickness: 0.25,
                material: material("cover-blocks", "cover-blocks", [2.0; 2]),
                coping: None,
                soften: 0.2,
            };
            put(tile, &[Shape::Wall(wall)], None);
        }
        if indoors(tile) && roof != Roof::None {
            let corner = |across, down| roof_height([x + across, y + down]);
            let heights = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
            let tiles = material("cover-roof-red-tiles", "cover-roof-red-tiles", [2.0, 1.0]);
            let mut shapes = vec![Shape::Block(BlockShape {
                heights,
                south: [heights[3], heights[2]],
                east: [heights[1], heights[2]],
                base: 0.0,
                material: tiles,
                sides: None,
                shades: [1.0; 4],
            })];
            for (at_edge, side, last) in
                [(y == 9, Side::South, x == 8), (x == 8, Side::East, false)]
            {
                let over = 0.3;
                let corner = [
                    side == Side::East && y == 9,
                    last || side == Side::East && y == 5,
                ];
                if at_edge {
                    shapes.push(Shape::Eave(EaveShape {
                        side,
                        height: WALL_HEIGHT,
                        over,
                        fall: 13.0,
                        ends: corner.map(|corner| if corner { over } else { 0.0 }),
                        material: tiles,
                        trim: None,
                        shade: 1.0,
                    }));
                }
            }
            put(
                tile,
                &shapes,
                Some(if roof == Roof::Half { 0.5 } else { 1.0 }),
            );
        }
    }
    view
}

#[test]
fn a_house_is_white_from_outside_and_dry_inside() {
    for (at, projection) in PROJECTIONS.into_iter().enumerate() {
        for roof in [Roof::None, Roof::Half, Roof::Whole] {
            let (before, ids) = picture(&street(projection, 0, roof));
            let amounts: &[u8] = if at == 0 { &[90, 255] } else { &[255] };
            for &amount in amounts {
                let snowed = street(projection, amount, roof);
                let (after, _) = picture(&snowed);
                let mut changed: BTreeMap<u32, [u32; 2]> = BTreeMap::new();
                let pairs = before.chunks_exact(4).zip(after.chunks_exact(4));
                for ((before, after), id) in pairs.zip(&ids) {
                    let count = changed.entry(*id).or_default();
                    count[0] += u32::from(before != after);
                    count[1] += 1;
                }
                let mut roofs = [0; 2];
                let mut garden = 0;
                for object in &snowed.objects {
                    let Some([white, all]) = changed.get(&object.semantic_id.0).copied() else {
                        continue;
                    };
                    if object.overhead {
                        roofs = [roofs[0] + white, roofs[1] + all];
                    } else if object.faces.is_empty() {
                        let [x, y] = object.tile;
                        let beside_door = x == 8 && (6..9).contains(&y);
                        if indoors(object.tile) && !beside_door {
                            assert_eq!(white, 0, "{:?}", object.tile);
                        }
                    } else if GARDEN.contains(&object.tile[0]) {
                        garden += white;
                    } else if [[6, 4], [3, 7]].contains(&object.tile) {
                        // A sill of a window at the back, out in the open, which the
                        // roof hides, and from above the wall over it.
                        let hidden = roof != Roof::None || at > 0;
                        assert!(white > 0 || amount < 255 || hidden);
                    } else if object.tile != [3, 4] {
                        assert_eq!(white, 0, "{:?}", object.tile);
                    }
                }
                assert!(garden > 40, "{garden}");
                if amount == 255 && roof != Roof::None {
                    assert!(roofs[0] * 10 > roofs[1] * 9, "{roofs:?}");
                }
            }
        }
    }
}

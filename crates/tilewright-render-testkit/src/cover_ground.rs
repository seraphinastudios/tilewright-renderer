// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What lies on the ground of a compiled world, as the reference draws it: a
//! street, a house without its roof, a bridge and a corner that nobody has seen.

use crate::{ReferenceRenderer, cover_provider, cover_textures, offscreen_target};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_api::{RenderRequest, Renderer};
use tilewright_render_world::{
    AmbientField, Anchor, Camera, Cover, FogField, FogStyle, HeightField, LandField, LandTile,
    Light, Lighting, Projection, RetainedWorld, Sky, TextureRef, TileRect, Visibility, Wall,
    WallField, WorldObject, WorldUpdate, WorldView, compile,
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

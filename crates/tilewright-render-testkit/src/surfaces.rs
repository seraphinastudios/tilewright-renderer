// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The corpus world with more than one surface on its level.

use crate::world::{GRASS, ORB, PILLAR, SAND, compiled};
use crate::world_texture;
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Anchor, Camera, ContactShadow, CornerRule, HeightField, Projection, RetainedWorld, SlopeLight,
    Stretch, WorldObject, WorldView,
};
use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

/// A road that bends over flat ground, with pillars on it, under it and beside
/// it, each with its contact shadow.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn surfaces_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&surfaces_world_view(width, height))
}

pub(crate) fn surfaces_world_view(width: u32, height: u32) -> WorldView {
    let rises = [0, 12, 24, 36, 48, 36, 24, 12, 0];
    let road = HeightField {
        origin: [2, 0],
        width: 2,
        height: 9,
        heights: rises.iter().flat_map(|height| [Some(*height); 2]).collect(),
    };
    let ground = |id, tile, surface, texture| WorldObject {
        surface,
        ..WorldObject::new(
            SemanticId(id),
            tile,
            1,
            Anchor::Ground,
            world_texture(texture),
        )
    };
    let below = (0..9).flat_map(|y| (0..6).map(move |x| [x, y]));
    let above = (0..9).flat_map(|y| (2..4).map(move |x| [x, y]));
    let mut objects: Vec<_> = (1..)
        .zip(below)
        .map(|(id, tile)| ground(id, tile, 0, GRASS))
        .chain(
            (101..)
                .zip(above)
                .map(|(id, tile)| ground(id, tile, 1, SAND)),
        )
        .collect();
    for (id, tile, surface, texture) in [
        (200, [2, 4], 1, PILLAR),
        (201, [3, 6], 1, PILLAR),
        (202, [2, 4], 0, PILLAR),
        (203, [4, 5], 0, PILLAR),
        (204, [1, 6], 0, ORB),
    ] {
        objects.push(WorldObject {
            surface,
            contact: Some(ContactShadow {
                radius: 0.4,
                strength: 0.75,
            }),
            ..WorldObject::new(
                SemanticId(id),
                tile,
                3,
                Anchor::Standing,
                world_texture(texture),
            )
        });
    }
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.0, 4.5],
        zoom: 1.0,
        width,
        height,
        sampling: Sampling::Nearest,
    };
    WorldView {
        revision: 1,
        clear_color: [0.05, 0.05, 0.08, 1.0],
        ground_layer_ranks: 2,
        stretch: Stretch {
            rule: CornerRule::Max,
            cliff_threshold: Some(12),
            linked_corners: true,
            ..Stretch::default()
        },
        slope_light: SlopeLight {
            strength: 0.75,
            ..SlopeLight::default()
        },
        surfaces: BTreeMap::from([((0, 1), Arc::new(road))]),
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

#[cfg(test)]
mod tests {
    use super::surfaces_world_view;
    use crate::{ReferenceRenderer, offscreen_target, world_provider};
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_world::{WorldView, compile};
    use tilewright_scene::SceneLimits;

    fn render(view: &WorldView) -> FrameOutput {
        let scene = compile(view, SceneLimits::default()).unwrap();
        ReferenceRenderer::new(offscreen_target(view.camera.width, view.camera.height))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: world_provider().unwrap(),
            })
            .unwrap()
    }

    /// How many pixels show each of the wanted objects.
    fn shown(frame: &FrameOutput, wanted: impl Fn(u32) -> bool) -> usize {
        let ids = frame.semantic_ids.iter();
        ids.filter(|id| wanted(**id)).count()
    }

    #[test]
    fn the_deck_cuts_nobody_on_it_and_hides_who_is_under_it() {
        let deck = |shown: u32| (101..=118).contains(&shown);
        for zoom in [1.0, 2.0] {
            let mut view = surfaces_world_view(576, 448);
            view.camera.zoom = zoom;
            let whole = render(&view);
            let mut alone = |id: u32| {
                let objects = std::mem::take(&mut view.objects);
                view.objects = objects.clone();
                view.objects.retain(|object| object.semantic_id.0 == id);
                let count = shown(&render(&view), |shown| shown == id);
                view.objects = objects;
                count
            };
            // Whole pillars on the road, and in front of it.
            for id in [200, 201, 203] {
                assert_eq!(shown(&whole, |shown| shown == id), alone(id), "{id}");
            }
            let hidden = alone(202);
            // Of somebody under the deck, only what no deck lies over shows.
            view.objects.retain(|object| object.semantic_id.0 != 202);
            let bare = render(&view);
            let pairs = || whole.semantic_ids.iter().zip(&bare.semantic_ids);
            let through = pairs().filter(|(with, without)| **with == 202 && deck(**without));
            assert_eq!(through.count(), 0);
            let under = pairs().filter(|(with, _)| **with == 202).count();
            assert!(under * 2 < hidden, "{under} {hidden}");
            // The ground shows beside the deck.
            assert!(shown(&whole, |shown| (1..=54).contains(&shown)) > 10_000);
            assert!(shown(&whole, deck) > 5_000);
        }
    }
}

// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The world with a road over its ground, and fires in it.

use crate::surfaces::surfaces_world_view;
use crate::world::compiled;
use std::sync::Arc;
use tilewright_render_world::{
    Births, Effect, EffectMove, EffectPoint, EffectSource, EffectSpec, EmitterSpec, PlacedEffect,
    Sway, WorldView,
};
use tilewright_scene::SceneBundle;

/// Fires on a road, under it and beside it, with smoke and embers.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn effects_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&effects_world_view(width, height))
}

/// Two of those fires on their way for a second: one passes in front of the
/// pillars, and one goes along the road, higher and higher, and is put on the
/// ground beside it.
///
/// # Errors
/// Returns a scene validation error if dimensions exceed limits.
#[must_use = "effect scene construction can fail"]
pub fn moving_effects_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = effects_world_view(width, height);
    view.effects.retain(|id, _| *id <= 2);
    for step in 0..=10_u32 {
        let way = f64::from(step);
        let road = EffectMove {
            tile: [3.5, 1.0 + way * 0.3],
            height: Some(way * 4.0),
            ..EffectMove::default()
        };
        let aside = EffectMove {
            tile: [5.5, 3.5],
            surface: Some(0),
            ..EffectMove::default()
        };
        let ground = EffectMove {
            tile: [1.25 + way * 0.5, 6.25],
            ..EffectMove::default()
        };
        let clock = 4_000 + u64::from(step) * 100;
        let steps = [if step < 7 { road } else { aside }, ground];
        for (effect, step) in view.effects.values_mut().zip(steps) {
            let last = (clock > 4_000).then(|| clock - 100);
            Arc::make_mut(effect).go(&step, clock, last);
        }
    }
    compiled(&view)
}

fn effects_world_view(width: u32, height: u32) -> WorldView {
    let fire = Arc::new(fire());
    let at = |tile, surface, seed| {
        Arc::new(PlacedEffect {
            surface,
            layer_rank: 3,
            seed,
            ..PlacedEffect::new(Arc::clone(&fire), EffectPoint { tile, height: 0.0 })
        })
    };
    let places = [
        at([3.5, 2.7], 1, 1),
        at([2.7, 5.5], 0, 2),
        at([5.3, 6.6], 0, 3),
        // Behind a pillar and before it.
        at([1.3, 6.3], 0, 4),
        at([4.8, 5.8], 0, 5),
    ];
    WorldView {
        clock_millis: 5_000,
        effects: (1..).zip(places).collect(),
        ..surfaces_world_view(width, height)
    }
}

/// Flames, the smoke over them, and embers.
fn fire() -> Effect {
    let steady = |rate| Births::PerSecond {
        rate,
        after: 0,
        lasts: None,
    };
    let sway = |tiles, per_second| Sway { tiles, per_second };
    let flames = EmitterSpec {
        from: EffectSource::Disc(0.18),
        rise: [30.0, 52.0],
        sway: sway(0.06, 1.7),
        size: vec![(0.0, 7.0), (0.3, 11.0), (1.0, 2.0)],
        shine: vec![(0.0, 1.0), (1.0, 0.8)],
        color: vec![
            (0.0, [255, 210, 110, 0]),
            (0.1, [255, 190, 80, 179]),
            (0.5, [255, 96, 24, 140]),
            (1.0, [120, 20, 8, 0]),
        ],
        ..EmitterSpec::new(steady(60.0), [500, 900], 7.0)
    };
    let smoke = EmitterSpec {
        from: EffectSource::Disc(0.12),
        height: 22.0,
        rise: [22.0, 34.0],
        sway: sway(0.15, 0.5),
        lit: true,
        size: vec![(0.0, 8.0), (1.0, 22.0)],
        color: vec![
            (0.0, [90, 80, 76, 0]),
            (0.3, [80, 76, 74, 56]),
            (1.0, [60, 60, 62, 0]),
        ],
        ..EmitterSpec::new(steady(8.0), [1_200, 2_000], 8.0)
    };
    let embers = EmitterSpec {
        from: EffectSource::Disc(0.15),
        out: [0.05, 0.25],
        rise: [45.0, 85.0],
        sway: sway(0.1, 1.3),
        size: vec![(0.0, 2.5), (1.0, 1.0)],
        shine: vec![(0.0, 1.0)],
        color: vec![(0.0, [255, 230, 150, 255]), (1.0, [255, 90, 20, 0])],
        ..EmitterSpec::new(steady(7.0), [500, 1_100], 2.5)
    };
    let spec = EffectSpec {
        emitters: vec![flames, smoke, embers],
        still_millis: 400,
    };
    Effect::new(&spec).expect("the fire keeps every rule")
}

#[cfg(test)]
mod tests {
    use super::effects_world_view;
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

    /// How much the one effect left in the view changes each pixel.
    fn lit(view: &WorldView) -> Vec<u8> {
        let bare = WorldView {
            effects: std::collections::BTreeMap::new(),
            ..view.clone()
        };
        let (with, without) = (render(view), render(&bare));
        assert_eq!(with.semantic_ids, without.semantic_ids);
        let pixels = with.rgba8.chunks(4).zip(without.rgba8.chunks(4));
        pixels
            .map(|(with, without)| {
                let channels = with.iter().zip(without);
                channels
                    .map(|(with, without)| with.abs_diff(*without))
                    .max()
                    .unwrap_or(0)
            })
            .collect()
    }

    #[test]
    fn a_road_hides_the_fire_under_it_and_nothing_of_the_one_on_it() {
        let deck = |id: u32| (101..=118).contains(&id);
        for clock in (0..20).map(|step| 5_000 + step * 137) {
            let mut view = effects_world_view(576, 448);
            view.clock_millis = clock;
            let all = view.effects.clone();
            let mut alone = |id: u32| {
                view.effects = all.clone();
                view.effects.retain(|other, _| *other == id);
                view.clone()
            };

            let mut on_road = alone(1);
            let shown = lit(&on_road);
            // Nobody but the ground is near it: without anything in the way
            // the same pixels are lit.
            on_road.objects.retain(|object| object.semantic_id.0 == 1);
            let whole = lit(&on_road);
            // The ground may be brighter than what shows on nothing.
            let bright = |lit: u8| lit > 60;
            let missing = whole.iter().zip(&shown);
            let missing = missing.filter(|(whole, shown)| bright(**whole) && **shown == 0);
            assert_eq!(missing.count(), 0, "{clock}");
            assert!(shown.iter().filter(|lit| bright(**lit)).count() > 100);

            let under = alone(2);
            let ids = render(&under).semantic_ids;
            // At most the faint edge of smoke that is about to touch the road.
            let through = lit(&under)
                .into_iter()
                .zip(&ids)
                .filter(|(_, id)| deck(**id));
            let most = through.map(|(lit, _)| lit).max();
            assert!(most.is_some_and(|most| most < 12), "{clock}: {most:?}");
        }
    }
}

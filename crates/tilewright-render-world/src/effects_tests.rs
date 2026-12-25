// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{
    Aim, Births, Effect, EffectError, EffectMoment, EffectParticle, EffectPoint, EffectProblem,
    EffectSource, EffectSpec, EmitterShape, EmitterSpec, Landing, ParticleLook, Sway,
};

const HERE: EffectPoint = EffectPoint {
    tile: [10.5, 20.25],
    height: 3.0,
};

fn rate(rate: f64) -> Births {
    Births::PerSecond {
        rate,
        after: 0,
        lasts: None,
    }
}

fn burst(count: u32) -> Births {
    Births::Burst { count, after: 0 }
}

fn effect(emitters: Vec<EmitterSpec>) -> Effect {
    Effect::new(&EffectSpec {
        emitters,
        still_millis: 0,
    })
    .unwrap()
}

fn at(clock_millis: u64) -> EffectMoment {
    EffectMoment {
        clock_millis,
        start_millis: 0,
        end_millis: None,
        seed: 7,
        amount: 1.0,
    }
}

fn shown(effect: &Effect, moment: &EffectMoment) -> Vec<EffectParticle> {
    let mut all = Vec::new();
    effect.particles(moment, |_| HERE, |particle| all.push(particle));
    all
}

fn close(left: f64, right: f64, by: f64) {
    assert!((left - right).abs() <= by, "{left} is not near {right}");
}

/// The fire of `docs/EFFECTS.md`.
fn fire() -> Vec<EmitterSpec> {
    vec![
        EmitterSpec {
            from: EffectSource::Disc(0.18),
            rise: [30.0, 52.0],
            sway: Sway {
                tiles: 0.06,
                per_second: 1.7,
            },
            size: vec![(0.0, 7.0), (0.3, 11.0), (1.0, 2.0)],
            color: vec![
                (0.0, [255, 210, 110, 0]),
                (0.1, [255, 190, 80, 179]),
                (0.5, [255, 96, 24, 140]),
                (1.0, [120, 20, 8, 0]),
            ],
            shine: vec![(0.0, 1.0), (1.0, 0.8)],
            ..EmitterSpec::new(rate(60.0), [500, 900], 1.0)
        },
        EmitterSpec {
            from: EffectSource::Disc(0.12),
            height: 22.0,
            rise: [22.0, 34.0],
            sway: Sway {
                tiles: 0.15,
                per_second: 0.5,
            },
            lit: true,
            size: vec![(0.0, 8.0), (1.0, 22.0)],
            color: vec![
                (0.0, [90, 80, 76, 0]),
                (0.3, [80, 76, 74, 56]),
                (1.0, [60, 60, 62, 0]),
            ],
            ..EmitterSpec::new(rate(8.0), [1_200, 2_000], 1.0)
        },
        EmitterSpec {
            from: EffectSource::Disc(0.15),
            rise: [45.0, 85.0],
            out: [0.05, 0.25],
            sway: Sway {
                tiles: 0.1,
                per_second: 1.3,
            },
            size: vec![(0.0, 2.5), (1.0, 1.0)],
            color: vec![(0.0, [255, 230, 150, 255]), (1.0, [255, 90, 20, 0])],
            shine: vec![(0.0, 1.0)],
            ..EmitterSpec::new(rate(7.0), [500, 1_100], 1.0)
        },
    ]
}

/// One of everything a particle can do.
fn everything() -> Vec<EmitterSpec> {
    vec![
        EmitterSpec {
            from: EffectSource::Ring(0.4),
            out: [-0.6, -0.1],
            spin: [0.2, 0.9],
            shape: EmitterShape::Flake,
            ..EmitterSpec::new(rate(90.0), [400, 1_300], 3.0)
        },
        EmitterSpec {
            height: 10.0,
            out: [0.8, 3.4],
            aim: Some(Aim {
                toward: [3.0, -4.0],
                spread: 0.25,
            }),
            rise: [40.0, 150.0],
            pull: 260.0,
            drag: 0.6,
            ground: Landing::Bounce(0.4),
            shape: EmitterShape::Streak { long: 5.0 },
            ..EmitterSpec::new(rate(70.0), [450, 1_500], 8.0)
        },
        EmitterSpec {
            from: EffectSource::Line([0.5, -0.5, 20.0]),
            pull: 60.0,
            drag: 1.5,
            sway: Sway {
                tiles: 0.12,
                per_second: 0.9,
            },
            ground: Landing::Stay,
            shape: EmitterShape::Art {
                frames: 6,
                millis: None,
            },
            ..EmitterSpec::new(rate(40.0), [700, 1_300], 5.0)
        },
    ]
}

/// FNV-1a over the bits of everything a particle says.
fn checksum(effect: &Effect, clocks: impl Iterator<Item = u64>) -> u64 {
    let mut sum = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |value: u64| {
        for byte in value.to_le_bytes() {
            sum = (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for clock in clocks {
        for particle in shown(effect, &at(clock)) {
            let mut point = |point: EffectPoint| {
                add(point.tile[0].to_bits());
                add(point.tile[1].to_bits());
                add(point.height.to_bits());
            };
            point(particle.place);
            match particle.look {
                ParticleLook::Spot | ParticleLook::Ring => {}
                ParticleLook::Streak { toward, .. } => point(toward),
                ParticleLook::Flake { turn } => add(turn.to_bits()),
                ParticleLook::Art { frame } => add(u64::from(frame)),
            }
            add(u64::from(particle.size.to_bits()));
            add(u64::from(u32::from_le_bytes(particle.color)));
            add(u64::from(particle.shine));
        }
    }
    sum
}

/// The same bits on every machine. A change of these numbers changes how
/// every effect looks.
#[test]
fn particles_are_the_same_to_the_bit() {
    let clocks = || (0..60).map(|step| step * 137);
    assert_eq!(checksum(&effect(fire()), clocks()), 259_918_606_056_483_567);
    assert_eq!(
        checksum(&effect(everything()), clocks()),
        4_115_632_348_884_476_379
    );
}

/// Counts births one by one and compares.
#[test]
fn the_right_particles_are_alive() {
    let life = 730;
    for (per_second, after, lasts, end) in [
        (60.0, 0, None, None),
        (7.0, 250, None, Some(3_100)),
        (0.4, 0, None, None),
        (333.333, 90, Some(1_234), None),
        (1_500.0, 13, Some(1), None),
        (90.0, 400, Some(5_000), Some(2_000)),
        (90.0, 400, None, Some(100)),
    ] {
        let effect = effect(vec![EmitterSpec::new(
            Births::PerSecond {
                rate: per_second,
                after,
                lasts,
            },
            [life, life],
            4.0,
        )]);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let thousandths = (per_second * 1_000.0_f64).round() as u64;
        for clock in (0..9_000).step_by(17).chain([1_000_000, 86_400_123]) {
            // Particle `i` is born at the first whole millisecond that is not
            // before `i / rate` seconds.
            let expected = (0..u64::from(u32::MAX))
                .map(|index| (index * 1_000_000).div_ceil(thousandths))
                .take_while(|born| *born < lasts.map_or(u64::MAX, u64::from))
                .map(|born| born + u64::from(after))
                .take_while(|born| *born <= clock && *born < end.unwrap_or(u64::MAX))
                .filter(|born| clock - born < u64::from(life))
                .count();
            let moment = EffectMoment {
                start_millis: 5_000,
                end_millis: end.map(|end| end + 5_000),
                ..at(clock + 5_000)
            };
            assert_eq!(
                shown(&effect, &moment).len(),
                expected,
                "{per_second} a second at {clock}"
            );
            assert!(expected <= effect.most_particles() as usize);
        }
    }
}

#[test]
fn a_burst_is_born_at_once_and_dies() {
    let effect = effect(vec![EmitterSpec::new(
        Births::Burst {
            count: 40,
            after: 100,
        },
        [200, 300],
        4.0,
    )]);
    let count = |clock| shown(&effect, &at(clock)).len();
    assert_eq!([count(99), count(100), count(299)], [0, 40, 40]);
    assert!((1..40).contains(&count(350)));
    assert_eq!(count(400), 0);
    assert_eq!(effect.length_millis(), Some(400));
    assert_eq!(effect.longest_life_millis(), 300);
    assert_eq!(effect.most_particles(), 40);
    let early = EffectMoment {
        start_millis: 1,
        ..at(0)
    };
    assert_eq!(shown(&effect, &early), []);
}

#[test]
fn only_an_effect_that_stops_has_a_length() {
    let lasting = |lasts| {
        EmitterSpec::new(
            Births::PerSecond {
                rate: 5.0,
                after: 30,
                lasts,
            },
            [100, 200],
            1.0,
        )
    };
    let stops = effect(vec![lasting(Some(1_000)), lasting(Some(10))]);
    assert_eq!(stops.length_millis(), Some(1_230));
    assert_eq!(shown(&stops, &at(1_230)), []);
    assert_eq!(
        effect(vec![lasting(Some(1_000)), lasting(None)]).length_millis(),
        None
    );
}

#[test]
fn any_clock_can_be_asked() {
    let effect = effect(everything());
    let _ = shown(&effect, &at(u64::MAX));
    // Ten years on there are as many as after ten seconds, give or take.
    let years = shown(&effect, &at(10 * 365 * 86_400_000)).len();
    assert!(years.abs_diff(shown(&effect, &at(10_000)).len()) < 40);
}

#[test]
fn ending_stops_births_and_moves_nothing() {
    let effect = effect(fire());
    let ended = EffectMoment {
        end_millis: Some(3_000),
        ..at(3_400)
    };
    let (all, left) = (shown(&effect, &at(3_400)), shown(&effect, &ended));
    assert!(!left.is_empty() && left.len() < all.len());
    assert!(left.iter().all(|particle| all.contains(particle)));
    let gone = EffectMoment {
        clock_millis: 3_000 + u64::from(effect.longest_life_millis()),
        ..ended
    };
    assert_eq!(shown(&effect, &gone), []);
}

#[test]
fn a_smaller_amount_is_a_part_of_all() {
    let effect = effect(everything());
    let some = |amount| {
        shown(
            &effect,
            &EffectMoment {
                amount,
                ..at(4_000)
            },
        )
    };
    let (all, half, few) = (some(1.0), some(0.5), some(0.1));
    assert_eq!(all, shown(&effect, &at(4_000)));
    assert!(half.iter().all(|particle| all.contains(particle)));
    assert!(few.iter().all(|particle| half.contains(particle)));
    assert!((all.len() / 3..all.len() * 2 / 3).contains(&half.len()));
    assert!(!few.is_empty() && few.len() < half.len());
    assert_eq!(some(0.0), []);
}

#[test]
fn seeds_and_emitters_have_their_own_luck() {
    let one = EmitterSpec {
        from: EffectSource::Disc(1.0),
        ..EmitterSpec::new(burst(8), [500, 500], 4.0)
    };
    let effect = effect(vec![one.clone(), one]);
    let all = shown(&effect, &at(0));
    let other = shown(&effect, &EffectMoment { seed: 8, ..at(0) });
    for index in 0..8 {
        assert_ne!(all[index].place, all[index + 8].place);
        assert_ne!(all[index].place, other[index].place);
    }
}

#[test]
fn directions_spread_evenly() {
    let effect = effect(vec![EmitterSpec {
        from: EffectSource::Ring(2.0),
        ..EmitterSpec::new(burst(4_096), [500, 500], 4.0)
    }]);
    let mut octants = [0_u32; 8];
    for particle in shown(&effect, &at(0)) {
        let [x, y] = [0, 1].map(|axis| particle.place.tile[axis] - HERE.tile[axis]);
        close((x * x + y * y).sqrt(), 2.0, 1e-9);
        let octant = usize::from(x > 0.0) * 4 + usize::from(y > 0.0) * 2;
        octants[octant + usize::from(x.abs() > y.abs())] += 1;
    }
    assert!(
        octants.iter().all(|count| (430..600).contains(count)),
        "{octants:?}"
    );
}

#[test]
fn an_aim_sends_them_one_way() {
    let sent = |spread| {
        let effect = effect(vec![EmitterSpec {
            out: [2.0, 2.0],
            aim: Some(Aim {
                toward: [30.0, 40.0],
                spread,
            }),
            ..EmitterSpec::new(burst(200), [1_000, 1_000], 4.0)
        }]);
        shown(&effect, &at(500))
            .into_iter()
            .map(|particle| [0, 1].map(|axis| particle.place.tile[axis] - HERE.tile[axis]))
            .collect::<Vec<_>>()
    };
    for [x, y] in sent(0.0) {
        close(x, 0.6, 1e-9);
        close(y, 0.8, 1e-9);
    }
    // A quarter turn: at most an eighth to each side.
    let least = 0.5_f64.sqrt() - 1e-3;
    let along: Vec<f64> = sent(0.25).iter().map(|[x, y]| x * 0.6 + y * 0.8).collect();
    assert!(along.iter().all(|along| *along >= least));
    assert!(along.iter().any(|along| *along < 0.75));
}

#[test]
fn drag_slows_and_pull_ends_in_an_even_fall() {
    let place = |emitter: EmitterSpec, clock| shown(&effect(vec![emitter]), &at(clock))[0].place;
    let slowed = EmitterSpec {
        rise: [100.0, 100.0],
        drag: 2.0,
        ..EmitterSpec::new(burst(1), [9_000, 9_000], 4.0)
    };
    // 100 * 1 / (1 + 2 * 1) over a start of 3.
    close(place(slowed, 1_000).height, 3.0 + 100.0 / 3.0, 1e-9);
    let falling = EmitterSpec {
        height: 4_000.0,
        pull: 100.0,
        drag: 4.0,
        ..EmitterSpec::new(burst(1), [9_000, 9_000], 4.0)
    };
    let fall =
        |clock| place(falling.clone(), clock).height - place(falling.clone(), clock + 100).height;
    // The even speed is pull / drag, 25 pixels a second.
    close(fall(8_000), 2.5, 0.01);
    assert!(fall(100) < fall(1_000));
}

#[test]
fn the_ground_ends_holds_or_throws_back() {
    let landing = |ground| {
        effect(vec![EmitterSpec {
            height: 20.0,
            out: [1.0, 1.0],
            pull: 400.0,
            ground,
            sway: Sway {
                tiles: 0.2,
                per_second: 1.0,
            },
            ..EmitterSpec::new(burst(1), [2_000, 2_000], 4.0)
        }])
    };
    // From 23 pixels up it lands after the root of 2 * 23 / 400 seconds: 339 ms.
    let ends = landing(Landing::End);
    assert_eq!(shown(&ends, &at(338)).len(), 1);
    assert_eq!(shown(&ends, &at(341)), []);

    let stays = landing(Landing::Stay);
    let lying = shown(&stays, &at(341))[0].place;
    close(lying.height, 0.0, 0.0);
    assert_eq!(shown(&stays, &at(1_999))[0].place, lying);
    let before = shown(&stays, &at(338))[0].place;
    close(before.tile[0], lying.tile[0], 0.02);

    let bounces = landing(Landing::Bounce(0.5));
    let height = |clock| shown(&bounces, &at(clock))[0].place.height;
    // Half the speed goes a quarter as high, after half the time.
    close(height(339 + 170), 23.0 / 4.0, 0.1);
    assert!(height(339 + 330) > 0.0);
    close(height(339 + 345), 0.0, 0.0);
    let rests = shown(&bounces, &at(700))[0].place;
    assert_eq!(shown(&bounces, &at(1_900))[0].place, rests);
}

#[test]
fn nothing_goes_below_the_ground_or_jumps() {
    for ground in [Landing::End, Landing::Stay, Landing::Bounce(1.0)] {
        let emitters = everything()
            .into_iter()
            .map(|emitter| EmitterSpec {
                births: burst(1),
                life: [3_000, 3_000],
                ground,
                ..emitter
            })
            .collect();
        let effect = effect(emitters);
        for seed in 0..40 {
            let mut last = [None::<EffectPoint>; 3];
            for clock in 0..3_000 {
                for particle in shown(&effect, &EffectMoment { seed, ..at(clock) }) {
                    let place = particle.place;
                    assert!(place.height >= 0.0);
                    if let Some(before) = last[particle.emitter].replace(place) {
                        // At 5 ms from the true landing, under 5 tiles and
                        // under 400 pixels a second.
                        for axis in 0..2 {
                            close(place.tile[axis], before.tile[axis], 0.03);
                        }
                        close(place.height, before.height, 2.0);
                    }
                }
            }
        }
    }
}

#[test]
fn spin_turns_around_the_middle() {
    let effect = effect(vec![EmitterSpec {
        from: EffectSource::Ring(1.0),
        spin: [0.5, 0.5],
        ..EmitterSpec::new(burst(20), [2_000, 2_000], 4.0)
    }]);
    let (start, half) = (shown(&effect, &at(0)), shown(&effect, &at(1_000)));
    for (before, after) in start.iter().zip(&half) {
        for axis in 0..2 {
            let from = before.place.tile[axis] - HERE.tile[axis];
            close(after.place.tile[axis] - HERE.tile[axis], -from, 1e-9);
        }
    }
}

#[test]
fn a_line_is_filled_from_end_to_end() {
    let effect = effect(vec![EmitterSpec {
        from: EffectSource::Line([0.5, -1.0, 20.0]),
        ..EmitterSpec::new(burst(500), [500, 500], 4.0)
    }]);
    let mut parts: Vec<f64> = shown(&effect, &at(0))
        .iter()
        .map(|particle| {
            let part = (particle.place.height - HERE.height) / 20.0;
            close(particle.place.tile[0], HERE.tile[0] + 0.5 * part, 1e-9);
            close(particle.place.tile[1], HERE.tile[1] - part, 1e-9);
            part
        })
        .collect();
    parts.sort_by(f64::total_cmp);
    assert!(parts[0] >= 0.0 && parts[0] < 0.02 && parts[499] > 0.98 && parts[499] <= 1.0);
}

#[test]
fn only_carried_particles_follow() {
    let moving = |clock| EffectPoint {
        #[allow(clippy::cast_precision_loss)]
        tile: [clock as f64, 0.0],
        height: 5.0,
    };
    for carried in [false, true] {
        let effect = effect(vec![EmitterSpec {
            carried,
            ..EmitterSpec::new(
                Births::Burst {
                    count: 1,
                    after: 100,
                },
                [900, 900],
                4.0,
            )
        }]);
        let moment = EffectMoment {
            start_millis: 1_000,
            ..at(1_600)
        };
        let mut tiles = Vec::new();
        effect.particles(&moment, moving, |particle| {
            tiles.push(particle.place.tile[0]);
        });
        assert_eq!(tiles, [if carried { 1_600.0 } else { 1_100.0 }]);
    }
}

#[test]
fn a_streak_points_where_it_goes() {
    let effect = effect(vec![EmitterSpec {
        height: 30.0,
        rise: [-200.0, -200.0],
        ground: Landing::Stay,
        shape: EmitterShape::Streak { long: 6.0 },
        ..EmitterSpec::new(burst(1), [1_000, 1_000], 8.0)
    }]);
    let streak = |clock| {
        let particle = shown(&effect, &at(clock))[0];
        let ParticleLook::Streak { toward, long } = particle.look else {
            panic!("not a streak");
        };
        close(long, 6.0, 0.0);
        (particle.place, toward)
    };
    let (place, toward) = streak(50);
    close(toward.height, place.height - 200.0 * 0.016, 1e-9);
    let (place, toward) = streak(400);
    assert_eq!(place, toward);
}

#[test]
fn art_runs_over_the_life_or_by_time() {
    let frame = |millis, clock| {
        let effect = effect(vec![EmitterSpec {
            shape: EmitterShape::Art { frames: 4, millis },
            ..EmitterSpec::new(burst(1), [1_000, 1_000], 8.0)
        }]);
        match shown(&effect, &at(clock))[0].look {
            ParticleLook::Art { frame } => frame,
            look => panic!("{look:?}"),
        }
    };
    assert_eq!(
        [0, 249, 250, 999].map(|clock| frame(None, clock)),
        [0, 0, 1, 3]
    );
    assert_eq!(
        [0, 99, 100, 399, 400].map(|clock| frame(Some(100), clock)),
        [0, 0, 1, 3, 0]
    );
}

#[test]
fn looks_run_from_point_to_point() {
    let effect = effect(vec![EmitterSpec {
        size: vec![(0.0, 10.0), (1.0, 73.0)],
        color: vec![(0.5, [0, 100, 255, 255]), (0.75, [255, 0, 255, 0])],
        shine: vec![(0.0, 1.0), (1.0, 0.0)],
        ..EmitterSpec::new(burst(1), [640, 640], 1.0)
    }]);
    let first = shown(&effect, &at(0))[0];
    assert_eq!(
        (first.size, first.color, first.shine),
        (10.0, [0, 100, 255, 255], 255)
    );
    // One step of 64 is 10 ms long.
    let later = shown(&effect, &at(400))[0];
    close(f64::from(later.size), 50.0, 1e-6);
    assert!(later.color[0] > 100 && later.color[1] < 70 && later.color[3] < 160);
    // From three quarters of its life it cannot be seen.
    assert_eq!(shown(&effect, &at(480)), []);
}

#[test]
fn a_broken_rule_names_its_field() {
    use EffectProblem::{Count, NoDirection, OutOfOrder, OutOfRange, Reversed, TooManyAlive};

    let good = || EmitterSpec::new(rate(10.0), [500, 900], 4.0);
    let refused = |emitter: EmitterSpec| {
        let error = Effect::new(&EffectSpec {
            emitters: vec![good(), emitter],
            still_millis: 0,
        })
        .unwrap_err();
        assert_eq!(error.emitter, Some(1));
        (error.field, error.problem)
    };
    macro_rules! refuses {
        ($field:literal, $problem:pat, $($name:ident: $value:expr),+) => {
            let (field, problem) = refused(EmitterSpec { $($name: $value,)+ ..good() });
            assert_eq!(field, $field);
            assert!(matches!(problem, $problem), "{problem:?}");
        };
    }
    refuses!("life", OutOfRange { .. }, life: [15, 100]);
    refuses!("life", OutOfRange { .. }, life: [100, 20_001]);
    refuses!("life", Reversed, life: [200, 100]);
    refuses!("births", OutOfRange { .. }, births: rate(0.0));
    refuses!("births", OutOfRange { .. }, births: rate(f64::NAN));
    refuses!("births", OutOfRange { .. }, births: burst(0));
    refuses!("births", OutOfRange { .. }, births: burst(4_097));
    refuses!("births", TooManyAlive { alive: 4_501 }, births: rate(5_000.1));
    refuses!("births", OutOfRange { .. },
        births: Births::PerSecond { rate: 1.0, after: 0, lasts: Some(0) });
    refuses!("from", OutOfRange { .. }, from: EffectSource::Disc(-0.1));
    refuses!("from", OutOfRange { .. }, from: EffectSource::Ring(16.1));
    refuses!("from", OutOfRange { .. }, from: EffectSource::Line([0.0, 0.0, f64::INFINITY]));
    refuses!("height", OutOfRange { .. }, height: -1.0);
    refuses!("out", Reversed, out: [1.0, 0.5]);
    refuses!("out", OutOfRange { .. }, out: [0.0, 65.0]);
    refuses!("aim", NoDirection, aim: Some(Aim { toward: [0.0; 2], spread: 0.1 }));
    refuses!("aim", OutOfRange { .. }, aim: Some(Aim { toward: [1.0; 2], spread: 1.1 }));
    refuses!("rise", OutOfRange { .. }, rise: [f64::NAN, 0.0]);
    refuses!("pull", OutOfRange { .. }, pull: -1.0);
    refuses!("drag", OutOfRange { .. }, drag: -1.0);
    refuses!("sway", OutOfRange { .. }, sway: Sway { tiles: 17.0, per_second: 1.0 });
    refuses!("spin", OutOfRange { .. }, spin: [0.0, 17.0]);
    refuses!("ground", OutOfRange { .. }, ground: Landing::Bounce(1.1));
    refuses!("shape", OutOfRange { .. }, shape: EmitterShape::Streak { long: 0.5 });
    refuses!("shape", OutOfRange { .. }, shape: EmitterShape::Art { frames: 0, millis: None });
    refuses!("shape", OutOfRange { .. },
        shape: EmitterShape::Art { frames: 1, millis: Some(0) });
    refuses!("size", Count { most: 8 }, size: Vec::new());
    refuses!("size", OutOfRange { .. }, size: vec![(0.0, 256.0)]);
    refuses!("color", Count { most: 8 }, color: vec![(0.0, [0; 4]); 9]);
    refuses!("color", OutOfRange { .. }, color: vec![(1.1, [0; 4])]);
    refuses!("shine", OutOfOrder, shine: vec![(0.5, 0.0), (0.5, 1.0)]);
    refuses!("shine", OutOfRange { .. }, shine: vec![(0.0, -0.1)]);

    for emitters in [Vec::new(), vec![good(); 9]] {
        let error = Effect::new(&EffectSpec {
            emitters,
            still_millis: 0,
        })
        .unwrap_err();
        assert_eq!((error.emitter, error.field), (None, "emitters"));
    }
    let error = EffectError {
        emitter: Some(1),
        field: "life",
        problem: Reversed,
    };
    assert_eq!(
        error.to_string(),
        "emitters[1].life: the least is more than the most"
    );
}

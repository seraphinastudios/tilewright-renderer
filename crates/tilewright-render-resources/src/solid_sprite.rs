// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Where pictures stand in space.

use crate::solid::{DEPTH_PARTS, DEPTH_STEPS, ONE, WORLD, in_world, sine_cosine, turned};
use crate::{SolidCorner, SolidView};
use tilewright_scene::{PLACE_STEPS_PER_TILE, SCALE_STEPS, SolidArt, SolidSprite, Stands};

/// How much nearer a rank is: 1/256 of a tile side.
const RANK: i64 = DEPTH_STEPS / 256 * DEPTH_PARTS;

/// One flat piece of a sprite. Its corners go from the bottom left one to the
/// bottom right one and on, and its two triangles are 0, 1, 2 and 0, 2, 3.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidBoard {
    pub corners: [SolidCorner; 4],
    /// Where its corners are in the frame, of which 0 to 1 is the whole.
    pub texture: [[f64; 2]; 4],
    /// Which way it faces the viewer: east, up and south. Only the direction counts.
    pub facing: [f64; 3],
    /// Whether it also shows when it is seen from behind.
    pub both_sides: bool,
}

/// The way across the ground that a turn looks to, and the one on its right: east
/// and south.
fn ways(turn: u16) -> [[i128; 2]; 2] {
    ways_of(turned(turn))
}

fn ways_of(sine_cosine: [i64; 2]) -> [[i128; 2]; 2] {
    let [sine, cosine] = sine_cosine.map(i128::from);
    [[sine, -cosine], [cosine, sine]]
}

/// The product of two ways, in the steps of one.
fn dot(one: [i128; 2], other: [i128; 2]) -> i128 {
    (one[0] * other[0] + one[1] * other[1] + (1 << (ONE - 1))) >> ONE
}

/// Divides and rounds to the nearest.
fn divided(value: i128, by: i128) -> i64 {
    let (value, by) = if by < 0 { (-value, -by) } else { (value, by) };
    i64::try_from((2 * value + by).div_euclid(2 * by)).unwrap_or(i64::MAX)
}

/// How far apart texels of the art are in the world.
struct ArtView {
    ahead: [i128; 2],
    right: [i128; 2],
    down: i128,
    level: i128,
    scale: i128,
}

/// Bits below a step of the world in the corners of boards. At the largest scale such a
/// step is 2 subpixels, and rounding to whole ones would push the corners out of a plane
/// that stands slanted.
const FINER: u32 = 4;

/// Finer steps of the world that a texel has at a scale of 1.
const TEXEL: i128 = (WORLD as i128 * SCALE_STEPS as i128) << FINER;

impl ArtView {
    fn new(art: SolidArt) -> Self {
        let [ahead, right] = ways(art.turn);
        let [down, level] = sine_cosine(crate::solid::tilt_angle(art.tilt)).map(i128::from);
        Self {
            ahead,
            right,
            down,
            level,
            scale: i128::from(art.scale),
        }
    }

    /// `texels` along a way, whose length in the world is 1/`shorter` of them.
    fn across(&self, texels: i128, way: [i128; 2], shorter: i128) -> [i64; 2] {
        way.map(|way| divided(texels * TEXEL * way, self.scale * shorter))
    }

    /// The point, from the foot, that shows a texel so many to the right of and
    /// above it, on ground.
    fn on_ground(&self, right: i128, up: i128) -> [i64; 3] {
        let [x, z] = self.across(right, self.right, 1 << ONE);
        let [ahead_x, ahead_z] = self.across(up, self.ahead, self.down);
        [x + ahead_x, 0, z + ahead_z]
    }

    /// The same in the upright plane that runs along `way`.
    fn in_plane(&self, right: i128, up: i128, way: [i128; 2]) -> [i64; 3] {
        let (across, ahead) = (dot(way, self.right), dot(way, self.ahead));
        let [x, z] = self.across(right, way, across);
        let height = ((up * across) << ONE) - right * ahead * self.down;
        let y = divided(height * TEXEL, self.scale * across * self.level);
        [x, y, z]
    }
}

/// The place in an upright plane that looks the same as `place` in the view of the
/// art. The plane faces `side` and goes through `foot`. What lies on a table that is
/// a sprite in this plane stands there itself, with a higher rank. For a model on
/// such a table, move `foot` out from the plane by as much as the model reaches back
/// from its place, or that part of it sinks into the table.
///
/// `None` for a plane that the art's viewer sees almost edge-on, for an `art` that no
/// scene may have, and where the place is outside the world.
#[must_use]
pub fn place_on_sprite(
    art: SolidArt,
    place: [i32; 3],
    foot: [i32; 3],
    side: u16,
) -> Option<[i32; 3]> {
    if !art.valid() || art.edge_on(side) {
        return None;
    }
    let view = ArtView::new(art);
    let [faces, _] = ways(side);
    let nearer = -dot(view.ahead, faces);
    let apart: i128 = [0, 2]
        .into_iter()
        .zip(faces)
        .map(|(axis, faces)| (i128::from(foot[axis]) - i128::from(place[axis])) * faces)
        .sum();
    // Along the line of sight, whose way across the ground is `level` long.
    let across = |ahead: i128| divided(-ahead * apart, nearer << ONE);
    let up = divided(apart * view.down, nearer * view.level);
    let moved = [across(view.ahead[0]), up, across(view.ahead[1])];
    let mut found = place;
    for (part, by) in found.iter_mut().zip(moved) {
        *part = i32::try_from(i64::from(*part) + by).ok()?;
    }
    Some(found)
}

/// One sprite in one view.
struct Placed<'a> {
    camera: &'a SolidView,
    art: ArtView,
    /// Its place in the world.
    stands: [i64; 3],
    /// Its left edge and its width, in texels from its foot.
    left: i128,
    width: i128,
    /// Its upper and lower edge, in texels above its foot.
    top: i128,
    bottom: i128,
    nearer: i64,
}

/// A board and how far above the foot each of its corners is, in finer steps.
type Raised = (SolidBoard, [i64; 4]);

const UP: [f64; 3] = [0.0, 1.0, 0.0];

#[allow(clippy::cast_precision_loss)]
fn horizontal(way: [i128; 2]) -> [f64; 3] {
    [way[0] as f64, 0.0, way[1] as f64]
}

impl Placed<'_> {
    /// The rows between two heights of the art, each texel where `place` puts it.
    #[allow(clippy::cast_precision_loss)]
    fn board(
        &self,
        [high, low]: [i128; 2],
        facing: [f64; 3],
        place: impl Fn(i128, i128) -> [i64; 3],
    ) -> Raised {
        let right = self.left + self.width;
        let texels = [
            [self.left, low],
            [right, low],
            [right, high],
            [self.left, high],
        ];
        let places = texels.map(|[x, y]| place(x, y));
        let in_world = |place: [i64; 3]| -> [i64; 3] {
            std::array::from_fn(|axis| (self.stands[axis] << FINER) + place[axis])
        };
        let height = (self.top - self.bottom) as f64;
        let [high, low] = [high, low].map(|row| (self.top - row) as f64 / height);
        let board = SolidBoard {
            corners: places.map(|place| self.camera.project_finer(in_world(place), FINER)),
            texture: [[0.0, low], [1.0, low], [1.0, high], [0.0, high]],
            facing,
            both_sides: true,
        };
        (board, places.map(|place| place[1]))
    }

    /// By its rank, and as many place steps back.
    fn ranked(&self, (mut board, _): Raised, back: u16) -> SolidBoard {
        let back = i64::from(back) * (DEPTH_STEPS / i64::from(PLACE_STEPS_PER_TILE)) * DEPTH_PARTS;
        for corner in &mut board.corners {
            corner.depth += self.nearer - back;
        }
        board
    }

    /// The same pixels at the level of the foot, or `None` if the view does not
    /// look down.
    fn grounded(&self, (mut board, heights): Raised) -> Option<SolidBoard> {
        let down = i128::from(self.camera.tilt()[0]);
        if down == 0 {
            return None;
        }
        let parts = i128::from(DEPTH_STEPS * DEPTH_PARTS / WORLD) << (ONE - FINER);
        for (corner, height) in board.corners.iter_mut().zip(heights) {
            corner.depth += self.nearer - divided(i128::from(height) * parts, down);
        }
        board.facing = UP;
        Some(board)
    }

    /// In the upright plane that faces `side`.
    fn in_plane(&self, side: u16) -> Raised {
        let [faces, _] = ways(side);
        let [_, along] = ways(side.wrapping_add(1 << 15));
        let [ahead, _] = self.camera.ways();
        // The side of it that is seen.
        let faces = if dot(faces, ahead) <= 0 {
            faces
        } else {
            faces.map(|part| -part)
        };
        self.board([self.top, self.bottom], horizontal(faces), |x, y| {
            self.art.in_plane(x, y, along)
        })
    }

    /// Facing the viewer: what is above the foot upright, the rest on the ground.
    fn free(&self, back: u16) -> [Option<SolidBoard>; 3] {
        let art = &self.art;
        let [ahead, right] = self.camera.ways();
        let fold = 0.clamp(self.bottom, self.top);
        let towards = horizontal(ahead.map(|part| -part));
        let upright = (self.top > fold).then(|| {
            self.board([self.top, fold], towards, |x, y| {
                let [east, south] = art.across(x, right, 1 << ONE);
                let up = divided((y * TEXEL) << ONE, art.scale * art.level);
                [east, up, south]
            })
        });
        let lies = (fold > self.bottom).then(|| {
            self.board([fold, self.bottom], UP, |x, y| {
                let [east, south] = art.across(x, right, 1 << ONE);
                let [ahead_x, ahead_z] = art.across(y, ahead, art.down);
                [east + ahead_x, 0, south + ahead_z]
            })
        });
        [
            upright.map(|board| self.ranked(board, back)),
            // Only a board that steps back can sink into the ground.
            upright
                .filter(|_| back > 0)
                .and_then(|board| self.grounded(board)),
            lies.map(|board| self.ranked(board, 0)),
        ]
    }
}

impl SolidView {
    /// The pieces that a sprite is drawn from. Where they lie one over another,
    /// they show the same texels, and the nearest counts.
    ///
    /// # Panics
    /// It may for a sprite or an `art` that
    /// [`with_solid`](tilewright_scene::SceneBundle::with_solid) refuses.
    pub fn boards(
        &self,
        sprite: &SolidSprite,
        art: SolidArt,
    ) -> impl Iterator<Item = SolidBoard> + use<> {
        let [foot_x, top] = sprite.foot.map(i128::from);
        let placed = Placed {
            camera: self,
            art: ArtView::new(art),
            stands: sprite.place.map(in_world),
            left: -foot_x,
            width: i128::from(sprite.frame.width),
            top,
            bottom: top - i128::from(sprite.frame.height),
            nearer: (i64::from(sprite.rank) + 1) * RANK,
        };
        let boards = match sprite.stands {
            Stands::Free { back } => placed.free(back),
            Stands::Along { side, back } => {
                let plane = placed.in_plane(side);
                let on_ground = placed.grounded(plane);
                [Some(placed.ranked(plane, back)), on_ground, None]
            }
            Stands::OnWall { side } => {
                let board = placed.ranked(placed.in_plane(side), 0);
                let shown = SolidBoard {
                    both_sides: false,
                    ..board
                };
                [Some(shown), None, None]
            }
            Stands::Flat => {
                let rows = [placed.top, placed.bottom];
                let level = placed.board(rows, UP, |x, y| placed.art.on_ground(x, y));
                [Some(placed.ranked(level, 0)), None, None]
            }
        };
        boards.into_iter().flatten()
    }

    /// Which way it looks and what is on its right, east and south.
    fn ways(&self) -> [[i128; 2]; 2] {
        ways_of(self.turn())
    }
}

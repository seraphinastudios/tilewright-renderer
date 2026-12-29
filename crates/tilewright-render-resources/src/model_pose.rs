// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Works out poses of models and where their points are in them. Every machine
//! gets the same bits: `docs/MODELS.md` gives the rules, which this follows
//! operation by operation.

use crate::{BonePose, Model, PointWeights};

/// Takes a point from where it is at rest to where it is in a pose: three rows
/// of three numbers for the turn and one for the shift, in tile sides.
pub type BoneMatrix = [[f32; 4]; 3];

/// Steps of a tile side in bodies and pieces.
const STEPS: f64 = 4_096.0;

/// The smallest and largest places of a model in a pose, in tile sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelBox {
    pub low: [f32; 3],
    pub high: [f32; 3],
}

#[allow(clippy::cast_possible_truncation)] // Rounding to 32 bits is the rule.
fn single(value: f64) -> f32 {
    value as f32
}

impl BonePose {
    /// The matrix of the bone, whose turn a [`Model`] has accepted: so no number
    /// here leaves 32 bits, and `whole` is not 0.
    fn matrix(self) -> BoneMatrix {
        let [x, y, z, w] = self.turn.map(i32::from);
        let whole = x * x + y * y + z * z + w * w;
        let turned = [
            [
                whole - 2 * (y * y + z * z),
                2 * (x * y - z * w),
                2 * (x * z + y * w),
            ],
            [
                2 * (x * y + z * w),
                whole - 2 * (x * x + z * z),
                2 * (y * z - x * w),
            ],
            [
                2 * (x * z - y * w),
                2 * (y * z + x * w),
                whole - 2 * (x * x + y * y),
            ],
        ];
        std::array::from_fn(|row| {
            std::array::from_fn(|column| match turned[row].get(column) {
                Some(part) => single(f64::from(*part) / f64::from(whole)),
                None => single(f64::from(self.shift[row]) / STEPS),
            })
        })
    }
}

/// A place at rest, or a direction, held by up to four bones. `None` if one of
/// the bones has no matrix.
fn held<const PLACE: bool>(
    matrices: &[BoneMatrix],
    weights: PointWeights,
    at: [f64; 3],
) -> Option<[f32; 3]> {
    let mut sum = [0.0_f64; 3];
    for (bone, share) in weights.bones.into_iter().zip(weights.shares) {
        if share == 0 {
            continue;
        }
        let matrix = matrices.get(usize::from(bone))?;
        for (sum, row) in sum.iter_mut().zip(matrix) {
            // One operation after the other: never a fused multiply-add.
            let mut value = f64::from(row[0]) * at[0];
            value += f64::from(row[1]) * at[1];
            value += f64::from(row[2]) * at[2];
            if PLACE {
                value /= STEPS;
                value += f64::from(row[3]);
            }
            *sum += f64::from(share) * value;
        }
    }
    Some(sum.map(|part| single(part / 255.0)))
}

/// One bone that holds a point alone.
const fn alone(bone: u8) -> PointWeights {
    PointWeights {
        bones: [bone, 0, 0, 0],
        shares: [255, 0, 0, 0],
    }
}

impl Model {
    /// The matrices of all bones in a pose, counted among all poses of the body.
    /// `None` if there is no such pose.
    #[must_use]
    pub fn matrices(&self, pose: usize) -> Option<Vec<BoneMatrix>> {
        (pose < self.pose_count()).then(|| {
            (0..usize::from(self.skeleton_bones()))
                .filter_map(|bone| self.bone_pose(pose, bone))
                .map(BonePose::matrix)
                .collect()
        })
    }

    /// Where a point is, in tile sides. `matrices` are those of the body in a
    /// pose, also for a piece; a still thing needs none. `None` if there is no
    /// such point or a matrix is missing.
    #[must_use]
    pub fn place(&self, matrices: &[BoneMatrix], number: usize) -> Option<[f32; 3]> {
        self.placed(matrices, self.point(number)?.place, self.weights(number))
    }

    /// Which way a point's surface faces. Only the direction counts. `None` as
    /// for [`Model::place`].
    #[must_use]
    pub fn facing(&self, matrices: &[BoneMatrix], number: usize) -> Option<[f32; 3]> {
        let facing = self.point(number)?.facing;
        match self.weights(number) {
            Some(weights) => held::<false>(matrices, weights, facing.map(f64::from)),
            None => Some(facing.map(f32::from)),
        }
    }

    /// Where a named point is, in tile sides. `None` if there is no such point
    /// or a matrix is missing.
    #[must_use]
    pub fn named_place(&self, matrices: &[BoneMatrix], name: &str) -> Option<[f32; 3]> {
        let point = self
            .named_points()
            .iter()
            .find(|point| point.name == name)?;
        self.placed(matrices, point.place, Some(alone(point.bone)))
    }

    /// Where a named point is and how what hangs there is turned: takes a place of the
    /// hanging thing, in tile sides, to where it is in the pose of this model. `None` as for
    /// [`Model::named_place`].
    #[must_use]
    pub fn named_matrix(&self, matrices: &[BoneMatrix], name: &str) -> Option<BoneMatrix> {
        let place = self.named_place(matrices, name)?;
        let point = self
            .named_points()
            .iter()
            .find(|point| point.name == name)?;
        let own = BonePose {
            turn: point.turn,
            shift: [0; 3],
        }
        .matrix();
        let mut turned = own.map(|[x, y, z, _]| [x, y, z]);
        if self.skeleton_bones() > 0 {
            let bone = matrices.get(usize::from(point.bone))?;
            turned = std::array::from_fn(|row| {
                std::array::from_fn(|column| {
                    // One operation after the other, as for a point.
                    let mut sum = f64::from(bone[row][0]) * f64::from(own[0][column]);
                    sum += f64::from(bone[row][1]) * f64::from(own[1][column]);
                    sum += f64::from(bone[row][2]) * f64::from(own[2][column]);
                    single(sum)
                })
            });
        }
        Some(std::array::from_fn(|row| {
            let [x, y, z] = turned[row];
            [if point.mirrored { -x } else { x }, y, z, place[row]]
        }))
    }

    /// The box around the model in a pose. It can be a little larger than the
    /// model, never smaller but for rounding. `None` for a body without shapes
    /// or if a matrix is missing.
    #[must_use]
    pub fn bounds(&self, matrices: &[BoneMatrix]) -> Option<ModelBox> {
        let mut around: Option<ModelBox> = None;
        for (bone, held) in (0_u8..).zip(self.boxes()) {
            let Some(held) = held else { continue };
            for corner in 0..8 {
                let at = std::array::from_fn(|axis| {
                    if corner >> axis & 1 == 0 {
                        held.low[axis]
                    } else {
                        held.high[axis]
                    }
                });
                let place = self.placed(matrices, at, Some(alone(bone)))?;
                let kept = around.get_or_insert(ModelBox {
                    low: place,
                    high: place,
                });
                for (axis, part) in place.into_iter().enumerate() {
                    kept.low[axis] = kept.low[axis].min(part);
                    kept.high[axis] = kept.high[axis].max(part);
                }
            }
        }
        around
    }

    fn placed(
        &self,
        matrices: &[BoneMatrix],
        at: [i16; 3],
        weights: Option<PointWeights>,
    ) -> Option<[f32; 3]> {
        match weights {
            Some(weights) if self.skeleton_bones() > 0 => {
                held::<true>(matrices, weights, at.map(f64::from))
            }
            _ => {
                let steps = f32::from(1_u16 << self.grid());
                Some(at.map(|part| f32::from(part) / steps))
            }
        }
    }
}

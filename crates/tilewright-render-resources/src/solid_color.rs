// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Colours of models, which are multiplied as light. Only a table and exact
//! operations, so every machine gets the same bytes.

use crate::ModelSurface;

/// The most light a channel can have, in the steps of [`LIGHT`].
const FULL: f64 = 16_777_216.0;

/// How much light each byte of a stored colour (sRGB) stands for.
#[rustfmt::skip]
const LIGHT: [u32; 256] = [
    0, 5092, 10_185, 15_277, 20_369, 25_462, 30_554, 35_646,
    40_739, 45_831, 50_923, 56_146, 61_682, 67_524, 73_676, 80_144,
    86_931, 94_043, 101_483, 109_255, 117_364, 125_813, 134_607, 143_749,
    153_244, 163_095, 173_306, 183_880, 194_821, 206_133, 217_819, 229_883,
    242_327, 255_157, 268_373, 281_981, 295_983, 310_382, 325_182, 340_386,
    355_996, 372_016, 388_449, 405_298, 422_565, 440_255, 458_369, 476_910,
    495_881, 515_286, 535_127, 555_406, 576_126, 597_291, 618_902, 640_963,
    663_476, 686_443, 709_868, 733_752, 758_099, 782_910, 808_189, 833_938,
    860_159, 886_854, 914_027, 941_680, 969_814, 998_433, 1_027_538, 1_057_133,
    1_087_218, 1_117_798, 1_148_873, 1_180_447, 1_212_520, 1_245_097, 1_278_179, 1_311_767,
    1_345_865, 1_380_475, 1_415_598, 1_451_237, 1_487_394, 1_524_071, 1_561_270, 1_598_994,
    1_637_244, 1_676_023, 1_715_332, 1_755_173, 1_795_550, 1_836_463, 1_877_915, 1_919_907,
    1_962_442, 2_005_522, 2_049_149, 2_093_324, 2_138_049, 2_183_328, 2_229_161, 2_275_550,
    2_322_497, 2_370_005, 2_418_074, 2_466_708, 2_515_908, 2_565_675, 2_616_012, 2_666_920,
    2_718_402, 2_770_458, 2_823_092, 2_876_304, 2_930_097, 2_984_472, 3_039_432, 3_094_977,
    3_151_110, 3_207_832, 3_265_145, 3_323_052, 3_381_553, 3_440_650, 3_500_346, 3_560_641,
    3_621_538, 3_683_038, 3_745_144, 3_807_855, 3_871_176, 3_935_106, 3_999_648, 4_064_803,
    4_130_573, 4_196_960, 4_263_965, 4_331_589, 4_399_836, 4_468_706, 4_538_200, 4_608_321,
    4_679_069, 4_750_448, 4_822_457, 4_895_099, 4_968_376, 5_042_288, 5_116_838, 5_192_027,
    5_267_856, 5_344_328, 5_421_443, 5_499_204, 5_577_611, 5_656_667, 5_736_372, 5_816_729,
    5_897_738, 5_979_402, 6_061_722, 6_144_699, 6_228_335, 6_312_631, 6_397_589, 6_483_210,
    6_569_496, 6_656_448, 6_744_068, 6_832_357, 6_921_317, 7_010_948, 7_101_253, 7_192_233,
    7_283_889, 7_376_223, 7_469_237, 7_562_930, 7_657_306, 7_752_366, 7_848_110, 7_944_540,
    8_041_658, 8_139_465, 8_237_963, 8_337_152, 8_437_035, 8_537_612, 8_638_885, 8_740_855,
    8_843_524, 8_946_893, 9_050_964, 9_155_737, 9_261_215, 9_367_397, 9_474_287, 9_581_885,
    9_690_192, 9_799_210, 9_908_940, 10_019_383, 10_130_542, 10_242_416, 10_355_008, 10_468_318,
    10_582_349, 10_697_100, 10_812_575, 10_928_773, 11_045_697, 11_163_346, 11_281_724, 11_400_831,
    11_520_668, 11_641_236, 11_762_538, 11_884_573, 12_007_344, 12_130_852, 12_255_098, 12_380_082,
    12_505_807, 12_632_274, 12_759_484, 12_887_438, 13_016_137, 13_145_583, 13_275_776, 13_406_719,
    13_538_412, 13_670_857, 13_804_054, 13_938_006, 14_072_712, 14_208_175, 14_344_396, 14_481_375,
    14_619_114, 14_757_615, 14_896_878, 15_036_905, 15_177_696, 15_319_253, 15_461_578, 15_604_671,
    15_748_533, 15_893_166, 16_038_571, 16_184_750, 16_331_702, 16_479_430, 16_627_934, 16_777_216,
];

/// The light of a stored value from 0 to 255. Between two bytes it goes on
/// evenly.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
pub fn light_of(value: f64) -> f64 {
    let value = value.clamp(0.0, 255.0);
    let low = (value.floor() as usize).min(254);
    let [low_light, high_light] = [low, low + 1].map(|at| f64::from(LIGHT[at]));
    (low_light + (high_light - low_light) * (value - low as f64)) / FULL
}

/// The byte that is stored for a light, the nearest one; 255 for any above 1.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn stored_light(light: f64) -> u8 {
    let light = light * FULL;
    // The last byte whose light is not above this one.
    let low = LIGHT
        .partition_point(|step| f64::from(*step) <= light)
        .saturating_sub(1);
    let Some(next) = LIGHT.get(low + 1) else {
        return u8::MAX;
    };
    let [below, above] = [LIGHT[low], *next].map(f64::from);
    let up = usize::from((light - below) * 2.0 >= above - below);
    (low + up) as u8
}

/// What the light of a surface's art is multiplied by: its own colour, or the dye
/// divided by the dye level.
#[must_use]
pub fn surface_tint(surface: &ModelSurface, dyes: &[Option<[u8; 3]>; 4]) -> [f64; 3] {
    let light = |bytes: [u8; 3]| bytes.map(|byte| light_of(f64::from(byte)));
    let dye = usize::from(surface.area)
        .checked_sub(1)
        .and_then(|area| *dyes.get(area)?);
    match dye {
        Some(dye) => {
            let (dye, level) = (light(dye), light(surface.level));
            std::array::from_fn(|channel| dye[channel] / level[channel])
        }
        None => light(surface.color),
    }
}

/// The colour of a point: the stored colour of its art, the share of light that
/// the art keeps there, from 0 to 1, and its [`surface_tint`].
#[must_use]
pub fn surface_rgb(art: [f64; 3], shade: f64, tint: [f64; 3]) -> [u8; 3] {
    std::array::from_fn(|channel| stored_light(light_of(art[channel]) * shade * tint[channel]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Finish;

    #[test]
    fn the_table_is_srgb() {
        for (byte, light) in (0_u8..=255).zip(LIGHT) {
            let value = f64::from(byte) / 255.0;
            let exact = if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            };
            assert!((exact * FULL - f64::from(light)).abs() < 0.51, "{byte}");
            assert_eq!(stored_light(light_of(f64::from(byte))), byte);
        }
        assert_eq!((stored_light(-1.0), stored_light(9.0)), (0, 255));
        // The middle between two bytes goes up, just below it does not.
        let middle = light_of(100.5);
        assert_eq!(
            (stored_light(middle), stored_light(middle - 1e-9)),
            (101, 100)
        );
    }

    #[test]
    fn art_as_light_as_the_level_gets_the_dye() {
        let mut surface = ModelSurface {
            picture: None,
            color: [255, 128, 0],
            level: [180, 90, 60],
            area: 2,
            finish: Finish::Plain,
            both_sides: false,
            keeps_facing: false,
            cut_out: false,
            cover: false,
            glow: 0,
            clothes: false,
            repeat: 1,
        };
        let dyes = [Some([1, 2, 3]), Some([40, 200, 90]), None, None];
        let level = surface.level.map(f64::from);
        let worn = |surface: &ModelSurface| surface_rgb(level, 1.0, surface_tint(surface, &dyes));
        assert_eq!(worn(&surface), [40, 200, 90]);
        // Lighter art ends at the brightest.
        let white = surface_rgb([255.0; 3], 1.0, surface_tint(&surface, &dyes));
        assert_eq!(white, [61, 255, 255]);
        for area in [0, 3] {
            surface.area = area;
            let plain = surface_rgb([255.0; 3], 1.0, surface_tint(&surface, &dyes));
            assert_eq!(plain, [255, 128, 0]);
        }
        surface.area = 4;
        let last = [None, None, None, Some([40, 200, 90])];
        assert_eq!(
            surface_rgb(level, 1.0, surface_tint(&surface, &last)),
            [40, 200, 90]
        );
        // Half of the light is far more than half of the byte.
        assert_eq!(surface_rgb([255.0; 3], 0.5, [1.0; 3]), [188; 3]);
    }
}

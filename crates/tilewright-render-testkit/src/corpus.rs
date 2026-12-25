// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/// Maximum absolute difference in one RGBA8 channel for a named corpus case.
///
/// Software Vulkan measurements require two steps for these two fixtures;
/// particles are worked out in whole numbers and must match exactly; every
/// other case, including unknown names, retains the one-step contract.
/// This allowance never applies to semantic, depth or coverage planes.
/// See `corpus/README.md` for the measured color contract and provenance.
#[must_use]
pub fn corpus_maximum_rgba_channel_difference(name: &str) -> u8 {
    match name {
        "structural-fog-ui" | "shared-ui-dpi-125" => 2,
        "particles" => 0,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::corpus_maximum_rgba_channel_difference;

    #[test]
    fn measured_exceptions_do_not_relax_other_corpus_cases() {
        // An unexpected two-step error must still fail every other fixture,
        // including the same shared UI at 1.5 DPI and misspelled/new cases.
        let difference = 24_u8.abs_diff(22);
        assert_eq!(corpus_maximum_rgba_channel_difference("particles"), 0);
        for name in [
            "overlap-square",
            "unaligned-wide",
            "high-density-1024",
            "world-iso-terrain",
            "world-top-down",
            "world-levels",
            "world-terrain",
            "world-surfaces",
            "world-light",
            "world-light-storeys",
            "world-light-sky",
            "world-contact",
            "world-pivot",
            "world-bloom",
            "world-water",
            "world-grade",
            "world-round-fog",
            "world-show-through",
            "world-faces",
            "world-shapes",
            "world-facing",
            "atlas-layered-characters",
            "shared-ui-dpi-150",
            "shared-ui-dpi-126",
            "new-case",
        ] {
            let allowance = corpus_maximum_rgba_channel_difference(name);
            assert_eq!(allowance, 1, "{name}");
            assert!(
                difference > allowance,
                "{name} accepted an unexpected error"
            );
        }
        for name in ["structural-fog-ui", "shared-ui-dpi-125"] {
            let allowance = corpus_maximum_rgba_channel_difference(name);
            assert_eq!(allowance, 2, "{name}");
            assert!(difference <= allowance, "{name}");
            assert!(
                25_u8.abs_diff(22) > allowance,
                "{name} accepted three steps"
            );
        }
    }
}

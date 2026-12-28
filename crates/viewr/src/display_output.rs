//! Convert working sRGB pixels into an unmanaged display's ICC encoding.
//!
//! Managed compositors keep tagged sRGB and convert themselves. This module
//! exists for the remaining Windows-legacy and real X11 paths, where the
//! framebuffer bytes are shown without a compositor transform. Export, edit,
//! and thumbnail buffers stay in working sRGB.

use std::borrow::Cow;
use std::sync::Arc;

use crate::error::Error;

/// Resolve transparency in working color before measuring gamut or encoding
/// for a monitor. Opaque photos keep their borrowed preview buffer.
fn on_white_paper(rgba: &[u8]) -> Result<Cow<'_, [u8]>, &'static str> {
    let (pixels, tail) = rgba.as_chunks::<4>();
    if !tail.is_empty() {
        return Err("preview pixels are not packed RGBA");
    }
    if pixels.iter().all(|pixel| pixel[3] == 255) {
        return Ok(Cow::Borrowed(rgba));
    }
    let mut paper = Vec::new();
    paper
        .try_reserve_exact(rgba.len())
        .map_err(|_| "could not allocate print preview")?;
    let linear = crate::color::srgb_decode_table();
    for pixel in pixels {
        paper.extend_from_slice(&crate::color::rgb_on_print_paper(*pixel, linear));
        paper.push(255);
    }
    Ok(Cow::Owned(paper))
}

/// Optional sRGB-to-display transform applied at GPU upload.
#[derive(Clone)]
pub(crate) struct DisplayOutputNormalizer {
    transform: Option<Arc<moxcms::Transform8BitExecutor>>,
    // Only the active, admitted display profile. Exact comparison on focus
    // avoids rebuilding a transform and all textures for an unchanged ICC.
    profile: Option<Arc<[u8]>>,
}

impl DisplayOutputNormalizer {
    /// Leave working sRGB pixels unchanged.
    #[must_use]
    pub(crate) const fn identity() -> Self {
        Self {
            transform: None,
            profile: None,
        }
    }

    /// Build a display transform from admitted RGB ICC bytes.
    ///
    /// Bound, parse, and require an 8-bit RGBA transform from working sRGB
    /// into the display encoding. Anything else is `None` so the caller keeps
    /// the deterministic sRGB fallback instead of presenting a guessed result.
    #[must_use]
    pub(crate) fn from_profile_bytes(bytes: &[u8]) -> Option<Self> {
        if !crate::display_state::admit_display_profile(bytes) {
            return None;
        }
        let destination = crate::color::parse_bounded_icc_profile(bytes)?;
        let source = moxcms::ColorProfile::new_srgb();
        let transform = source
            .create_transform_8bit(
                moxcms::Layout::Rgba,
                &destination,
                moxcms::Layout::Rgba,
                moxcms::TransformOptions::default(),
            )
            .ok()?;
        Some(Self {
            transform: Some(transform),
            profile: Some(Arc::from(bytes)),
        })
    }

    /// None means the existing textures are already in the requested encoding.
    /// Rejected profiles must also drop a previously active conversion.
    pub(crate) fn replacement(&self, bytes: Option<&[u8]>) -> Option<Self> {
        if self.profile.as_deref() == bytes {
            return None;
        }
        bytes
            .and_then(Self::from_profile_bytes)
            .or_else(|| self.is_applied().then(Self::identity))
    }

    /// Proof the working copy first. The display ICC must never affect
    /// the gamut measurement, exported image or the next preview rebuild.
    pub(crate) fn print_preview<'a>(
        &self,
        rgba: &'a [u8],
        proof: Option<(
            &crate::color::SoftProofProfile,
            crate::color::SoftProofOptions,
        )>,
    ) -> Result<(Cow<'a, [u8]>, Option<f32>), &'static str> {
        let mut working = on_white_paper(rgba)?;
        let percent = if let Some((profile, options)) = proof {
            let proofed = crate::color::soft_proof_srgb_rgba8(&working, profile, options)?;
            let percent = proofed.out_of_gamut_percent();
            working = Cow::Owned(proofed.rgba);
            Some(percent)
        } else {
            None
        };
        if self.is_applied() {
            let converted = self
                .apply(&working)
                .map_err(|_| "display color conversion failed")?
                .into_owned();
            working = Cow::Owned(converted);
        }
        Ok((working, percent))
    }

    /// Whether presented pixels are converted for a display ICC.
    #[must_use]
    pub(crate) const fn is_applied(&self) -> bool {
        self.transform.is_some()
    }

    /// Convert tightly packed RGBA8 working sRGB into display-referred bytes.
    ///
    /// Identity returns the input unchanged. A live transform copies, so the
    /// working buffer used for export and edits is never mutated.
    pub(crate) fn apply<'a>(&self, rgba: &'a [u8]) -> Result<Cow<'a, [u8]>, Error> {
        let Some(transform) = self.transform.as_ref() else {
            return Ok(Cow::Borrowed(rgba));
        };
        if !rgba.len().is_multiple_of(4) {
            return Err(Error::Gpu(
                "display color conversion source is not packed RGBA".into(),
            ));
        }
        let mut converted = Vec::new();
        converted.try_reserve_exact(rgba.len()).map_err(|error| {
            Error::Gpu(format!(
                "could not allocate display color conversion: {error}"
            ))
        })?;
        converted.resize(rgba.len(), 0);
        transform
            .transform(rgba, &mut converted)
            .map_err(|_| Error::Gpu("display color conversion failed".into()))?;
        Ok(Cow::Owned(converted))
    }
}

#[cfg(test)]
mod tests {
    use super::DisplayOutputNormalizer;
    use crate::display_state::admit_display_profile;

    const TOLERANCE: i32 = 1;

    fn encode(profile: &moxcms::ColorProfile) -> Vec<u8> {
        profile.encode().expect("encode display ICC fixture")
    }

    fn assert_channels(what: &str, actual: &[u8], expected: [u8; 4]) {
        for (channel, (value, target)) in actual.iter().zip(expected.iter()).enumerate() {
            let drift = i32::from(*value) - i32::from(*target);
            assert!(
                drift.abs() <= TOLERANCE,
                "{what}: channel {channel} was {value}, expected {target}"
            );
        }
        assert_eq!(actual[3], expected[3], "{what}: alpha");
    }

    #[test]
    fn identity_leaves_working_pixels_borrowed_and_unchanged() {
        let pixels = [10_u8, 20, 30, 40, 200, 150, 100, 255];
        let output = DisplayOutputNormalizer::identity().apply(&pixels).unwrap();
        assert!(!DisplayOutputNormalizer::identity().is_applied());
        assert!(matches!(output, std::borrow::Cow::Borrowed(_)));
        assert_eq!(&*output, &pixels);
    }

    #[test]
    fn working_srgb_converts_to_published_display_reference_values() {
        // Destination values are derived from the published matrices and
        // transfer functions, not recorded from this library. sRGB, Display
        // P3, and Adobe RGB share a D65 white point, so neutrals stay
        // neutral. Display P3 shares the sRGB transfer function. Adobe RGB
        // uses gamma 563/256, so mid gray drops one code value. Saturated
        // sRGB orange moves by tens of code values against a one-value
        // tolerance, which rejects a wrong matrix or transfer function.
        struct Case {
            profile: fn() -> moxcms::ColorProfile,
            what: &'static str,
            input: [u8; 4],
            expected: [u8; 4],
        }
        let cases = [
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 black",
                input: [0, 0, 0, 255],
                expected: [0, 0, 0, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 white",
                input: [255, 255, 255, 255],
                expected: [255, 255, 255, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 mid gray",
                input: [128, 128, 128, 200],
                expected: [128, 128, 128, 200],
            },
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 saturated sRGB orange",
                input: [210, 120, 35, 17],
                expected: [198, 124, 56, 17],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB black",
                input: [0, 0, 0, 255],
                expected: [0, 0, 0, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB white",
                input: [255, 255, 255, 255],
                expected: [255, 255, 255, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB mid gray",
                input: [128, 128, 128, 255],
                expected: [127, 127, 127, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB saturated sRGB orange",
                input: [210, 120, 35, 255],
                expected: [188, 119, 47, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_srgb,
                what: "sRGB display is its own destination",
                input: [210, 120, 35, 90],
                expected: [210, 120, 35, 90],
            },
        ];

        for case in cases {
            let bytes = encode(&(case.profile)());
            let output = DisplayOutputNormalizer::from_profile_bytes(&bytes)
                .expect(case.what)
                .apply(&case.input)
                .unwrap();
            assert_channels(case.what, &output, case.expected);
        }
    }

    #[test]
    fn unusable_profiles_do_not_build_a_display_transform() {
        assert!(DisplayOutputNormalizer::from_profile_bytes(&[]).is_none());
        assert!(DisplayOutputNormalizer::from_profile_bytes(b"not an ICC profile").is_none());
        assert!(
            DisplayOutputNormalizer::from_profile_bytes(&vec![
                0;
                viewr_protocol::MAX_COLOR_PROFILE_BYTES
                    + 1
            ])
            .is_none()
        );

        let mut cmyk = moxcms::ColorProfile::new_srgb();
        cmyk.color_space = moxcms::DataColorSpace::Cmyk;
        let encoded = encode(&cmyk);
        assert!(!admit_display_profile(&encoded));
        assert!(DisplayOutputNormalizer::from_profile_bytes(&encoded).is_none());

        let gray = encode(&moxcms::ColorProfile::new_gray_with_gamma(2.2));
        assert!(DisplayOutputNormalizer::from_profile_bytes(&gray).is_none());
    }

    #[test]
    fn applied_transform_rejects_a_truncated_rgba_buffer() {
        let bytes = encode(&moxcms::ColorProfile::new_display_p3());
        let output = DisplayOutputNormalizer::from_profile_bytes(&bytes).unwrap();
        let error = output.apply(&[1, 2, 3]).unwrap_err();
        assert!(
            error.to_string().contains("packed RGBA"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn reprobe_reuses_only_identical_display_encodings() {
        let id = DisplayOutputNormalizer::identity();
        let p3 = encode(&moxcms::ColorProfile::new_display_p3());
        let adobe = encode(&moxcms::ColorProfile::new_adobe_rgb());
        assert!(id.replacement(None).is_none());
        assert!(id.replacement(Some(b"invalid")).is_none());
        let first = id.replacement(Some(&p3)).unwrap();
        assert!(first.replacement(Some(&p3.clone())).is_none());
        let next = first.replacement(Some(&adobe)).unwrap();
        assert!(next.is_applied());
        assert!(next.replacement(Some(&adobe)).is_none());
        assert!(!next.replacement(None).unwrap().is_applied());
        assert!(!next.replacement(Some(b"invalid")).unwrap().is_applied());
        let returned = next.replacement(Some(&p3)).unwrap();
        let input = [210, 120, 35, 255];
        assert_eq!(
            returned.apply(&input).unwrap(),
            first.apply(&input).unwrap()
        );
        assert_ne!(returned.apply(&input).unwrap(), next.apply(&input).unwrap());
    }

    #[test]
    fn print_proofs_paper_colors_before_display_conversion() {
        let original = [255, 0, 0, 0, 255, 0, 0, 1, 0, 0, 0, 128, 255, 0, 0, 255];
        let pixels = original;
        let display = DisplayOutputNormalizer::identity();
        let (plain, _) = display.print_preview(&pixels, None).unwrap();
        // Alpha 1 red rounds to paper white. Half black is 187 in sRGB
        // after compositing in linear light, whereas byte blending gives 127.
        assert_eq!(&plain[..8], &[255; 8]);
        assert_eq!(&plain[8..12], &[187, 187, 187, 255]);
        let profile = crate::color::SoftProofProfile::grayscale_gamma_2_2();
        let proof = Some((
            &profile,
            crate::color::SoftProofOptions {
                gamut_warning: true,
                ..crate::color::SoftProofOptions::default()
            },
        ));
        let (marked, percent) = display.print_preview(&pixels, proof).unwrap();
        assert!((percent.unwrap() - 25.0).abs() < f32::EPSILON);
        assert_eq!(&marked[..8], &[255; 8]);
        assert_eq!(&marked[12..], &[224, 32, 208, 255]);
        let monitor = DisplayOutputNormalizer::from_profile_bytes(&encode(
            &moxcms::ColorProfile::new_display_p3(),
        ))
        .unwrap();
        for (options, expected) in [(None, plain), (proof, marked)] {
            let (shown, actual) = monitor.print_preview(&pixels, options).unwrap();
            assert_eq!(shown, monitor.apply(&expected).unwrap());
            assert_eq!(actual, options.and(percent));
        }
        assert_eq!(pixels, original);
        assert!(display.print_preview(&pixels[..3], None).is_err());
        assert!(display.print_preview(&pixels[..3], proof).is_err());
        assert!(matches!(
            display.print_preview(&pixels[12..], None).unwrap().0,
            std::borrow::Cow::Borrowed(_)
        ));
    }

    #[test]
    fn print_converts_once_after_proof_and_keeps_source_and_gamut_measurement() {
        let profile = crate::color::SoftProofProfile::grayscale_gamma_2_2();
        let options = crate::color::SoftProofOptions {
            intent: crate::color::SoftProofIntent::RelativeColorimetric,
            gamut_warning: true,
        };
        let input = [210, 120, 35, 255, 128, 128, 128, 255];
        let source = input;
        let display = DisplayOutputNormalizer::from_profile_bytes(&encode(
            &moxcms::ColorProfile::new_display_p3(),
        ))
        .unwrap();
        let (plain, percent) = display.print_preview(&input, None).unwrap();
        assert_eq!(percent, None);
        assert_channels("unproofed preview", &plain[..4], [198, 124, 56, 255]);
        let proof = Some((&profile, options));
        let (working, expected_percent) = DisplayOutputNormalizer::identity()
            .print_preview(&input, proof)
            .unwrap();
        let (shown, actual_percent) = display.print_preview(&input, proof).unwrap();
        assert_eq!(actual_percent, expected_percent);
        assert!(actual_percent.unwrap() > 0.0);
        assert_eq!(shown, display.apply(&working).unwrap());
        assert_ne!(shown, working);
        assert_eq!(display.print_preview(&input, None).unwrap().0, plain);
        assert_eq!(source, input);
    }
}

//! Optical culling inspection: RGB/luminance histogram, highlight/shadow
//! clipping overlay parameters, GPU focus peaking controls, and 100% loupe math.
//!
//! Pure domain logic stays here so histogram binning, clipping percentages,
//! shader uniform packing, and cursor-anchored loupe geometry are tested without
//! a GPU device or window.

use crate::view::{
    FitLimit, MAX_ZOOM, ViewportInsets, actual_size_zoom, cursor_to_ndc, fit_pixel_scale_for_mode,
    fit_to_viewport_for_mode, pan_after_zoom_at_cursor, reachable_pan_offset,
};

/// Default normalized Sobel gradient threshold for GPU focus peaking.
pub const DEFAULT_PEAKING_THRESHOLD: f32 = 0.32;

/// Maximum pixels examined without allocating an intermediate image.
pub const MAX_HISTOGRAM_SAMPLES: u64 = 262_144;

/// RGB channel and luminance selection for normalized histogram plotting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistogramChannel {
    /// Red sRGB channel (`0..=255`).
    Red,
    /// Green sRGB channel (`0..=255`).
    Green,
    /// Blue sRGB channel (`0..=255`).
    Blue,
    /// Integer Rec. 709 luminance (`0..=255`).
    Luma,
}

/// 8-bit sRGB per-channel and Rec. 709 luminance histogram plus clipping counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageHistogram {
    /// Per-bin sample counts for the red channel.
    pub red: [u32; 256],
    /// Per-bin sample counts for the green channel.
    pub green: [u32; 256],
    /// Per-bin sample counts for the blue channel.
    pub blue: [u32; 256],
    /// Per-bin sample counts for Rec. 709 luminance.
    pub luma: [u32; 256],
    /// Total number of non-transparent sampled pixels.
    pub sampled_pixels: u64,
    /// Number of sampled pixels with any channel at `254..=255`.
    pub highlight_clipped_pixels: u64,
    /// Number of sampled pixels with any channel at `0..=1`.
    pub shadow_clipped_pixels: u64,
}

impl ImageHistogram {
    /// Compute an RGB and Rec. 709 luminance histogram from tightly packed RGBA8.
    ///
    /// Returns `None` when dimensions are invalid, the slice length does not
    /// match `width * height * 4`, or every sampled pixel is fully transparent.
    #[must_use]
    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8]) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let expected_len = viewr_protocol::checked_rgba_len(width, height).ok()?;
        if rgba.len() != expected_len {
            return None;
        }

        let total_pixels = u64::from(width) * u64::from(height);
        let pixels = rgba.as_chunks::<4>().0;
        // One deterministic sample per equal-area interval. Vary its offset
        // by a golden-ratio step to avoid always reading the same stripe
        // of a repeating pattern. Validated dimensions bound all products.
        let samples = (0..total_pixels.min(MAX_HISTOGRAM_SAMPLES)).map(|i| {
            let index = if total_pixels <= MAX_HISTOGRAM_SAMPLES {
                i
            } else {
                let start = i * total_pixels / MAX_HISTOGRAM_SAMPLES;
                let end = (i + 1) * total_pixels / MAX_HISTOGRAM_SAMPLES;
                let phase = (i as u32).wrapping_mul(0x9E37_79B9);
                start + ((u64::from(phase) * (end - start)) >> 32)
            };
            pixels[index as usize]
        });

        let mut red = [0_u32; 256];
        let mut green = [0_u32; 256];
        let mut blue = [0_u32; 256];
        let mut luma = [0_u32; 256];
        let mut sampled_pixels = 0_u64;
        let mut highlight_clipped_pixels = 0_u64;
        let mut shadow_clipped_pixels = 0_u64;

        for [r, g, b, a] in samples {
            if a == 0 {
                continue;
            }
            red[usize::from(r)] = red[usize::from(r)].saturating_add(1);
            green[usize::from(g)] = green[usize::from(g)].saturating_add(1);
            blue[usize::from(b)] = blue[usize::from(b)].saturating_add(1);
            let y = ((54_u32 * u32::from(r) + 183_u32 * u32::from(g) + 19_u32 * u32::from(b) + 128)
                >> 8)
                .min(255) as usize;
            luma[y] = luma[y].saturating_add(1);

            sampled_pixels = sampled_pixels.saturating_add(1);
            if r >= 254 || g >= 254 || b >= 254 {
                highlight_clipped_pixels = highlight_clipped_pixels.saturating_add(1);
            }
            if r <= 1 || g <= 1 || b <= 1 {
                shadow_clipped_pixels = shadow_clipped_pixels.saturating_add(1);
            }
        }

        (sampled_pixels > 0).then_some(Self {
            red,
            green,
            blue,
            luma,
            sampled_pixels,
            highlight_clipped_pixels,
            shadow_clipped_pixels,
        })
    }

    /// Percentage of visible sampled pixels with any RGB channel at `254..=255`.
    #[must_use]
    pub fn highlight_clipped_percent(&self) -> f64 {
        if self.sampled_pixels == 0 {
            return 0.0;
        }
        (self.highlight_clipped_pixels as f64 / self.sampled_pixels as f64) * 100.0
    }

    /// Percentage of visible sampled pixels with any RGB channel at `0..=1`.
    #[must_use]
    pub fn shadow_clipped_percent(&self) -> f64 {
        if self.sampled_pixels == 0 {
            return 0.0;
        }
        (self.shadow_clipped_pixels as f64 / self.sampled_pixels as f64) * 100.0
    }

    /// Return `[0.0, 1.0]` normalized heights for one histogram channel.
    ///
    /// Scales by the peak interior bin (`1..=254`) when non-zero so heavy edge
    /// clipping does not flatten midtone distribution readability, falling back
    /// to the overall peak for solid black/white tones.
    #[must_use]
    pub fn normalized_bins(&self, channel: HistogramChannel) -> [f32; 256] {
        let bins = match channel {
            HistogramChannel::Red => &self.red,
            HistogramChannel::Green => &self.green,
            HistogramChannel::Blue => &self.blue,
            HistogramChannel::Luma => &self.luma,
        };
        let interior_peak = bins[1..=254].iter().copied().max().unwrap_or(0);
        let peak = if interior_peak > 0 {
            interior_peak
        } else {
            bins.iter().copied().max().unwrap_or(0)
        };
        if peak == 0 {
            return [0.0; 256];
        }
        let denom = peak as f32;
        std::array::from_fn(|index| (bins[index] as f32 / denom).clamp(0.0, 1.0))
    }
}

/// Session-only GPU inspection overlay flags packed into `Placement`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectState {
    /// Highlight (`>= 254`) and shadow (`<= 1`) zebra overlays enabled.
    pub clipping_zebras: bool,
    /// 3x3 GPU Sobel focus peaking overlay enabled.
    pub focus_peaking: bool,
    /// Normalized perceptual-luma Sobel threshold for focus peaking.
    pub peaking_threshold: f32,
}

impl Default for InspectState {
    fn default() -> Self {
        Self {
            clipping_zebras: false,
            focus_peaking: false,
            peaking_threshold: DEFAULT_PEAKING_THRESHOLD,
        }
    }
}

impl InspectState {
    /// Toggle highlight/shadow clipping zebras and return the new state.
    pub fn toggle_clipping_zebras(&mut self) -> bool {
        self.clipping_zebras = !self.clipping_zebras;
        self.clipping_zebras
    }

    /// Toggle GPU focus peaking overlay and return the new state.
    pub fn toggle_focus_peaking(&mut self) -> bool {
        self.focus_peaking = !self.focus_peaking;
        self.focus_peaking
    }

    /// Pack overlay state for `Placement::inspect_params`:
    /// `[clipping_zebras, focus_peaking, peaking_threshold, 0.0]`.
    #[must_use]
    pub fn shader_params(&self) -> [f32; 4] {
        let threshold = if self.peaking_threshold.is_finite() {
            self.peaking_threshold.clamp(0.05, 1.0)
        } else {
            DEFAULT_PEAKING_THRESHOLD
        };
        [
            if self.clipping_zebras { 1.0 } else { 0.0 },
            if self.focus_peaking { 1.0 } else { 0.0 },
            threshold,
            0.0,
        ]
    }
}

/// Camera zoom and center pan snapshot saved while Hold-to-Inspect Loupe runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedViewTransform {
    /// Pre-loupe zoom factor relative to fit.
    pub zoom: f32,
    /// Pre-loupe horizontal NDC pan offset.
    pub offset_x: f32,
    /// Pre-loupe vertical NDC pan offset.
    pub offset_y: f32,
}

/// Tracks temporary hold-to-inspect 100% loupe activation without altering saved pan/zoom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoupeState {
    saved: Option<SavedViewTransform>,
}

impl LoupeState {
    /// Whether the temporary loupe is currently engaged.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.saved.is_some()
    }

    /// Capture the pre-loupe transform if not already engaged.
    pub fn begin(&mut self, saved: SavedViewTransform) -> bool {
        if self.saved.is_some() {
            return false;
        }
        self.saved = Some(saved);
        true
    }

    /// End the loupe hold and return the saved pre-loupe transform.
    pub fn end(&mut self) -> Option<SavedViewTransform> {
        self.saved.take()
    }
}

/// Compute a cursor-anchored loupe transform (100% actual size, or 200% if
/// already zoomed at or past 100%), constrained to keep the image reachable.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_loupe_transform(
    saved: SavedViewTransform,
    viewport: (u32, u32),
    image: (u32, u32),
    rotated90: bool,
    insets: ViewportInsets,
    fit_limit: FitLimit,
    cursor_px: (f64, f64),
    min_visible_px: f32,
) -> Option<SavedViewTransform> {
    if !saved.zoom.is_finite()
        || saved.zoom <= 0.0
        || !saved.offset_x.is_finite()
        || !saved.offset_y.is_finite()
    {
        return None;
    }
    let base = fit_to_viewport_for_mode(viewport, image, rotated90, insets, fit_limit);
    let fit_scale = fit_pixel_scale_for_mode(viewport, image, rotated90, insets, fit_limit);
    if fit_scale <= 0.0 {
        return None;
    }
    let actual_zoom = actual_size_zoom(fit_scale);
    let target_zoom = if saved.zoom < actual_zoom * 0.98 {
        actual_zoom
    } else {
        (actual_zoom * 2.0).clamp(saved.zoom.min(MAX_ZOOM), MAX_ZOOM)
    };
    let cursor_ndc = cursor_to_ndc(cursor_px, viewport)?;
    let factor = target_zoom / saved.zoom;
    let total_offset = [
        base.offset[0] + saved.offset_x,
        base.offset[1] + saved.offset_y,
    ];
    let next_total = pan_after_zoom_at_cursor(total_offset, cursor_ndc, factor);

    let mut placed = base;
    placed.scale = base.scale.map(|axis| axis * target_zoom);
    placed.offset = next_total;
    let constrained = reachable_pan_offset(viewport, insets, placed, min_visible_px)?;

    Some(SavedViewTransform {
        zoom: target_zoom,
        offset_x: constrained[0] - base.offset[0],
        offset_y: constrained[1] - base.offset[1],
    })
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_PEAKING_THRESHOLD, HistogramChannel, ImageHistogram, InspectState, LoupeState,
        MAX_HISTOGRAM_SAMPLES, SavedViewTransform, compute_loupe_transform,
    };
    use crate::view::{FitLimit, ViewportInsets};

    #[test]
    fn histogram_counts_channels_luma_and_clipping_accurately() {
        // 4 pixels: pure black, pure white, mid-gray (128), fully transparent red (skipped).
        let rgba = [
            0, 0, 0, 255, // shadow clipped
            255, 255, 255, 255, // highlight clipped
            128, 128, 128, 255, // midtone
            254, 1, 0, 0, // transparent: must not contribute
        ];
        let hist = ImageHistogram::from_rgba8(2, 2, &rgba).expect("valid histogram");
        assert_eq!(hist.sampled_pixels, 3);
        assert_eq!(hist.highlight_clipped_pixels, 1);
        assert_eq!(hist.shadow_clipped_pixels, 1);
        assert_eq!(hist.red[0], 1);
        assert_eq!(hist.red[128], 1);
        assert_eq!(hist.red[255], 1);
        assert_eq!(hist.red[254], 0);
        assert_eq!(hist.luma[0], 1);
        assert_eq!(hist.luma[128], 1);
        assert_eq!(hist.luma[255], 1);
        assert!((hist.highlight_clipped_percent() - 100.0 / 3.0).abs() < 1e-6);
        assert!((hist.shadow_clipped_percent() - 100.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn histogram_rejects_invalid_geometry_or_fully_transparent_image() {
        assert_eq!(ImageHistogram::from_rgba8(0, 2, &[]), None);
        assert_eq!(ImageHistogram::from_rgba8(2, 0, &[]), None);
        assert_eq!(ImageHistogram::from_rgba8(2, 2, &[0; 12]), None);
        let transparent = [255_u8, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0];
        assert_eq!(ImageHistogram::from_rgba8(2, 2, &transparent), None);
    }

    #[test]
    fn histogram_normalization_uses_interior_peak_to_preserve_midtones() {
        // 10 highlight-clipped white pixels + 2 midtone (100) + 1 midtone (50).
        let mut rgba = Vec::new();
        for _ in 0..10 {
            rgba.extend_from_slice(&[255, 255, 255, 255]);
        }
        rgba.extend_from_slice(&[100, 100, 100, 255]);
        rgba.extend_from_slice(&[100, 100, 100, 255]);
        rgba.extend_from_slice(&[50, 50, 50, 255]);
        let hist = ImageHistogram::from_rgba8(13, 1, &rgba).expect("histogram");

        let norm = hist.normalized_bins(HistogramChannel::Luma);
        assert!((norm[100] - 1.0).abs() < 1e-6);
        assert!((norm[50] - 0.5).abs() < 1e-6);
        assert!((norm[255] - 1.0).abs() < 1e-6);

        // Pure solid white falls back to full range peak.
        let white = [255, 255, 255, 255, 255, 255, 255, 255];
        let white_hist = ImageHistogram::from_rgba8(2, 1, &white).expect("white histogram");
        let white_norm = white_hist.normalized_bins(HistogramChannel::Red);
        assert!((white_norm[255] - 1.0).abs() < 1e-6);
        assert_eq!(white_norm[128], 0.0);
    }

    #[test]
    fn histogram_subsamples_large_images_deterministically() {
        // 1024x1024 = 1,048,576 pixels -> groups of 4 -> 262,144 samples.
        let count = 1024_usize * 1024;
        let mut rgba = Vec::with_capacity(count * 4);
        for _ in 0..count {
            rgba.extend_from_slice(&[64, 128, 192, 255]);
        }
        let hist = ImageHistogram::from_rgba8(1024, 1024, &rgba).expect("subsampled histogram");
        assert_eq!(hist.sampled_pixels, MAX_HISTOGRAM_SAMPLES);
        assert_eq!(hist.highlight_clipped_pixels, 0);
        assert_eq!(hist.shadow_clipped_pixels, 0);
    }

    #[test]
    fn histogram_respects_the_cap_just_above_it_and_does_not_alias_stripes() {
        let solid = vec![255; 513 * 512 * 4];
        let hist = ImageHistogram::from_rgba8(513, 512, &solid).unwrap();
        assert_eq!(hist.sampled_pixels, MAX_HISTOGRAM_SAMPLES);

        // A fixed stride of four hits only white, reporting 100% clipped.
        let stripes = [
            255, 255, 255, 255, 0, 0, 0, 255, 128, 128, 128, 255, 128, 128, 128, 255,
        ]
        .repeat(1024 * 1024 / 4);
        let hist = ImageHistogram::from_rgba8(1024, 1024, &stripes).unwrap();
        assert!((hist.highlight_clipped_percent() - 25.0).abs() < 0.1);
        assert!((hist.shadow_clipped_percent() - 25.0).abs() < 0.1);
        assert_eq!(Some(hist), ImageHistogram::from_rgba8(1024, 1024, &stripes));
    }

    #[test]
    fn inspect_state_toggles_and_packs_shader_params() {
        let mut inspect = InspectState::default();
        assert_eq!(
            inspect.shader_params(),
            [0.0, 0.0, DEFAULT_PEAKING_THRESHOLD, 0.0]
        );
        assert!(inspect.toggle_clipping_zebras());
        assert_eq!(
            inspect.shader_params(),
            [1.0, 0.0, DEFAULT_PEAKING_THRESHOLD, 0.0]
        );
        assert!(inspect.toggle_focus_peaking());
        assert_eq!(
            inspect.shader_params(),
            [1.0, 1.0, DEFAULT_PEAKING_THRESHOLD, 0.0]
        );
        assert!(!inspect.toggle_clipping_zebras());
        assert!(!inspect.toggle_focus_peaking());
        assert_eq!(
            inspect.shader_params(),
            [0.0, 0.0, DEFAULT_PEAKING_THRESHOLD, 0.0]
        );
    }

    #[test]
    fn loupe_state_saves_and_restores_transform_cleanly() {
        let mut loupe = LoupeState::default();
        let initial = SavedViewTransform {
            zoom: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
        };
        assert!(!loupe.is_active());
        assert!(loupe.begin(initial));
        assert!(loupe.is_active());
        // Duplicate press while already held is ignored and does not overwrite initial.
        assert!(!loupe.begin(SavedViewTransform {
            zoom: 3.0,
            offset_x: 0.2,
            offset_y: -0.1,
        }));
        assert_eq!(loupe.end(), Some(initial));
        assert!(!loupe.is_active());
        assert_eq!(loupe.end(), None);
    }

    #[test]
    fn compute_loupe_transform_jumps_to_100_percent_and_keeps_cursor_anchored() {
        // 4000x3000 photo in 1000x750 window -> fit scale is 0.25 -> 100% actual size zoom is 4.0.
        let saved = SavedViewTransform {
            zoom: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
        };
        let target = compute_loupe_transform(
            saved,
            (1000, 750),
            (4000, 3000),
            false,
            ViewportInsets::default(),
            FitLimit::Fill,
            (750.0, 375.0),
            32.0,
        )
        .expect("loupe target");
        assert!((target.zoom - 4.0).abs() < 1e-4);
        // Cursor on right half (+0.5 NDC) shifts pan negative to keep that point under cursor.
        assert!(target.offset_x < -1.0);
        assert!(target.offset_y.abs() < 1e-5);

        // Starting already at 100% zoom steps up to 200% (zoom = 8.0).
        let already_100 = SavedViewTransform {
            zoom: 4.0,
            offset_x: 0.0,
            offset_y: 0.0,
        };
        let boosted = compute_loupe_transform(
            already_100,
            (1000, 750),
            (4000, 3000),
            false,
            ViewportInsets::default(),
            FitLimit::Fill,
            (500.0, 375.0),
            32.0,
        )
        .expect("loupe boost");
        assert!((boosted.zoom - 8.0).abs() < 1e-4);
    }

    #[test]
    fn non_finite_peaking_threshold_and_excess_zoom_do_not_panic() {
        let state = InspectState {
            clipping_zebras: false,
            focus_peaking: true,
            peaking_threshold: f32::NAN,
        };
        assert_eq!(state.shader_params()[2], DEFAULT_PEAKING_THRESHOLD);

        let excessive = SavedViewTransform {
            zoom: super::MAX_ZOOM * 4.0,
            offset_x: 0.0,
            offset_y: 0.0,
        };
        let target = compute_loupe_transform(
            excessive,
            (1000, 750),
            (4000, 3000),
            false,
            ViewportInsets::default(),
            FitLimit::Fill,
            (500.0, 375.0),
            32.0,
        )
        .expect("excess zoom clamps cleanly");
        assert!((target.zoom - super::MAX_ZOOM).abs() < 1e-4);
    }
}

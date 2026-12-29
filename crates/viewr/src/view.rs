//! Pure geometry for placing an image inside the viewport.
//!
//! Kept separate from the GPU code so the sizing math is unit-tested without a
//! device or a window. The renderer turns a [`Placement`] into the vertex-shader
//! transform.

/// How the current image sits in the viewport, expressed in normalized device
/// coordinates: `scale` is the image's half-extent as a fraction of the viewport
/// (1.0 fills the axis), `offset` shifts its center (0.0 is centered).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Half-extent along x and y as a fraction of the viewport.
    pub scale: [f32; 2],
    /// Center offset along x and y in normalized device coordinates.
    pub offset: [f32; 2],
    /// 2x2 matrix for UV rotation and flipping.
    pub uv_matrix: [f32; 4],
    /// Crop rect [x0, y0, x1, y1] in UV space. Width <= 0 disables crop preview.
    pub crop_rect: [f32; 4],
    /// Optical inspection parameters:
    /// `[clipping_zebras, focus_peaking, peaking_threshold, _reserved]`.
    pub inspect_params: [f32; 4],
}

/// Physical-pixel space reserved by persistent application chrome.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewportInsets {
    /// Reserved pixels at the left edge.
    pub left: f32,
    /// Reserved pixels at the right edge.
    pub right: f32,
    /// Reserved pixels at the top edge.
    pub top: f32,
    /// Reserved pixels at the bottom edge.
    pub bottom: f32,
}

/// Integer physical-pixel rectangle available to the image renderer.
///
/// The rectangle uses wgpu's top-left origin and can be passed directly to a
/// render-pass scissor. Its dimensions are always non-zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalViewport {
    /// Left edge in physical pixels.
    pub x: u32,
    /// Top edge in physical pixels.
    pub y: u32,
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
}

impl PhysicalViewport {
    /// Convert this physical rectangle to logical UI coordinates.
    #[must_use]
    pub fn logical_bounds(self, scale_factor: f64) -> Option<[f32; 4]> {
        if !scale_factor.is_finite() || scale_factor <= 0.0 {
            return None;
        }
        let scale = scale_factor as f32;
        Some([
            self.x as f32 / scale,
            self.y as f32 / scale,
            self.x.saturating_add(self.width) as f32 / scale,
            self.y.saturating_add(self.height) as f32 / scale,
        ])
    }

    /// Intersect this rectangle with a physical render-target extent.
    #[must_use]
    pub fn intersect(self, extent: (u32, u32)) -> Option<Self> {
        let left = self.x.min(extent.0);
        let top = self.y.min(extent.1);
        let right = self.x.saturating_add(self.width).min(extent.0);
        let bottom = self.y.saturating_add(self.height).min(extent.1);
        let width = right.saturating_sub(left);
        let height = bottom.saturating_sub(top);
        (width > 0 && height > 0).then_some(Self {
            x: left,
            y: top,
            width,
            height,
        })
    }
}

/// Resolve chrome insets to an image-safe physical-pixel scissor rectangle.
///
/// Inner edges round inward so fractional scale factors cannot leak even one
/// image pixel under docked chrome. A fully consumed viewport returns `None`.
#[must_use]
#[allow(
    clippy::cast_sign_loss,
    reason = "all float edges are clamped to non-negative viewport bounds before conversion"
)]
pub fn safe_viewport_rect(
    viewport: (u32, u32),
    insets: ViewportInsets,
) -> Option<PhysicalViewport> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }

    let width_f = width as f32;
    let height_f = height as f32;
    let left = insets.left.max(0.0).min(width_f).ceil() as u32;
    let top = insets.top.max(0.0).min(height_f).ceil() as u32;
    let right = (width_f - insets.right.max(0.0))
        .clamp(left as f32, width_f)
        .floor() as u32;
    let bottom = (height_f - insets.bottom.max(0.0))
        .clamp(top as f32, height_f)
        .floor() as u32;

    let available_width = right.saturating_sub(left);
    let available_height = bottom.saturating_sub(top);
    (available_width > 0 && available_height > 0).then_some(PhysicalViewport {
        x: left,
        y: top,
        width: available_width,
        height: available_height,
    })
}

/// Convert a physical-pixel rectangle to logical UI coordinates.
#[must_use]
pub fn physical_rect_to_logical(rect: [f32; 4], scale_factor: f64) -> Option<[f32; 4]> {
    if !scale_factor.is_finite()
        || scale_factor <= 0.0
        || !rect.iter().all(|value| value.is_finite())
    {
        return None;
    }
    let scale = scale_factor as f32;
    Some(rect.map(|value| value / scale))
}

/// Build the source-UV transform for quarter-turn rotation and axis flips.
///
/// The matrix is stored column-major as `[m00, m10, m01, m11]`, matching the
/// shader uniform and the CPU hit-testing path.
#[must_use]
pub fn uv_transform(rotation_steps: i32, flip_h: bool, flip_v: bool) -> [f32; 4] {
    let mut matrix = match rotation_steps.rem_euclid(4) {
        1 => [0.0, -1.0, 1.0, 0.0],
        2 => [-1.0, 0.0, 0.0, -1.0],
        3 => [0.0, 1.0, -1.0, 0.0],
        _ => [1.0, 0.0, 0.0, 1.0],
    };
    if flip_h {
        matrix[0] = -matrix[0];
        matrix[2] = -matrix[2];
    }
    if flip_v {
        matrix[1] = -matrix[1];
        matrix[3] = -matrix[3];
    }
    matrix
}

/// One display pixel per source pixel. [`FitLimit::ActualSize`] uses this ceiling.
const MAX_FIT_SCALE: f32 = 1.0;

/// How far Fit may scale one source pixel against one display pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FitLimit {
    /// Shrink or enlarge until one axis fills the available viewport.
    Fill,
    /// Shrink to fit, and never enlarge past actual size.
    ActualSize,
}

impl FitLimit {
    /// Fullscreen always fills. A window fills unless this session caps Fit.
    #[must_use]
    pub(crate) const fn for_view(fullscreen: bool, cap_at_actual_size: bool) -> Self {
        if fullscreen || !cap_at_actual_size {
            Self::Fill
        } else {
            Self::ActualSize
        }
    }

    const fn max_scale(self) -> f32 {
        match self {
            Self::Fill => f32::MAX,
            Self::ActualSize => MAX_FIT_SCALE,
        }
    }
}

/// Scale the image to fit entirely within the viewport, preserving aspect ratio
/// and centering it. The longer-relative axis touches the edges; the other is
/// letterboxed. A small source enlarges to that edge. A zero viewport or image
/// dimension yields a hidden placement rather than a division by zero.
#[must_use]
pub fn fit_to_window(viewport: (u32, u32), image: (u32, u32), rotated90: bool) -> Placement {
    fit_to_viewport(viewport, image, rotated90, ViewportInsets::default())
}

/// Fit an image inside the window area that remains after persistent chrome.
///
/// Scale and offset remain expressed against the full window because the GPU
/// shader renders into that target. Invalid or fully consumed viewports yield a
/// hidden placement.
#[must_use]
pub fn fit_to_viewport(
    viewport: (u32, u32),
    image: (u32, u32),
    rotated90: bool,
    insets: ViewportInsets,
) -> Placement {
    fit_to_viewport_for_mode(viewport, image, rotated90, insets, FitLimit::Fill)
}

/// Fit with an explicit fill or actual-size cap.
#[must_use]
pub(crate) fn fit_to_viewport_for_mode(
    viewport: (u32, u32),
    image: (u32, u32),
    rotated90: bool,
    insets: ViewportInsets,
    limit: FitLimit,
) -> Placement {
    fit_to_viewport_with_limit(viewport, image, rotated90, insets, limit.max_scale())
}

fn fit_to_viewport_with_limit(
    viewport: (u32, u32),
    image: (u32, u32),
    rotated90: bool,
    insets: ViewportInsets,
    max_scale: f32,
) -> Placement {
    let (vw, vh) = (viewport.0 as f32, viewport.1 as f32);
    let (iw, ih) = if rotated90 {
        (image.1 as f32, image.0 as f32)
    } else {
        (image.0 as f32, image.1 as f32)
    };

    let left = insets.left.max(0.0).min(vw);
    let right = (vw - insets.right.max(0.0)).max(left);
    let top = insets.top.max(0.0).min(vh);
    let bottom = (vh - insets.bottom.max(0.0)).max(top);
    let available_width = right - left;
    let available_height = bottom - top;

    if vw <= 0.0
        || vh <= 0.0
        || iw <= 0.0
        || ih <= 0.0
        || available_width <= 0.0
        || available_height <= 0.0
    {
        return Placement {
            scale: [0.0, 0.0],
            offset: [0.0, 0.0],
            uv_matrix: [1.0, 0.0, 0.0, 1.0],
            crop_rect: [0.0, 0.0, 0.0, 0.0],
            inspect_params: [0.0, 0.0, 0.0, 0.0],
        };
    }
    let s = (available_width / iw)
        .min(available_height / ih)
        .min(max_scale);
    let center_x = f32::midpoint(left, right);
    let center_y = f32::midpoint(top, bottom);
    Placement {
        scale: [(iw * s) / vw, (ih * s) / vh],
        offset: [center_x / vw * 2.0 - 1.0, 1.0 - center_y / vh * 2.0],
        uv_matrix: [1.0, 0.0, 0.0, 1.0],
        crop_rect: [0.0, 0.0, 0.0, 0.0],
        inspect_params: [0.0, 0.0, 0.0, 0.0],
    }
}

/// Fit a complete image inside an arbitrary physical-pixel collage tile.
///
/// Like fullscreen Fit, this may enlarge a small source because the tile is
/// already derived from that photo's aspect ratio. It never crops or distorts.
#[must_use]
pub fn fit_to_physical_viewport(
    target: (u32, u32),
    image: (u32, u32),
    viewport: PhysicalViewport,
    rotated90: bool,
) -> Placement {
    let right = target
        .0
        .saturating_sub(viewport.x.saturating_add(viewport.width)) as f32;
    let bottom = target
        .1
        .saturating_sub(viewport.y.saturating_add(viewport.height)) as f32;
    fit_to_viewport_with_limit(
        target,
        image,
        rotated90,
        ViewportInsets {
            left: viewport.x as f32,
            right,
            top: viewport.y as f32,
            bottom,
        },
        f32::MAX,
    )
}

/// Physical display pixels occupied by one source-image pixel at fit.
///
/// A value of `1.0` is actual size. Rotation swaps the source axes before the
/// scale is derived. Invalid geometry yields `0.0`.
#[must_use]
pub fn fit_pixel_scale(
    viewport: (u32, u32),
    image: (u32, u32),
    rotated90: bool,
    insets: ViewportInsets,
) -> f32 {
    fit_pixel_scale_for_mode(viewport, image, rotated90, insets, FitLimit::Fill)
}

/// Physical pixel scale at Fit for an explicit fill or actual-size cap.
#[must_use]
pub(crate) fn fit_pixel_scale_for_mode(
    viewport: (u32, u32),
    image: (u32, u32),
    rotated90: bool,
    insets: ViewportInsets,
    limit: FitLimit,
) -> f32 {
    let source_width = if rotated90 { image.1 } else { image.0 } as f32;
    if source_width <= 0.0 || viewport.0 == 0 {
        return 0.0;
    }
    let placement = fit_to_viewport_for_mode(viewport, image, rotated90, insets, limit);
    placement.scale[0] * viewport.0 as f32 / source_width
}

/// Upper zoom factor shared by single-photo and two-up compare views.
pub(crate) const MAX_ZOOM: f32 = 64.0;

/// Keep wheel steps continuous from Actual Size when fullscreen Fit enlarges.
#[must_use]
pub(crate) fn zoom_after_step(current: f32, factor: f32, fit_pixel_scale: f32) -> f32 {
    if !factor.is_finite() || factor <= 0.0 {
        return current;
    }
    // A resize or a change of focused Compare pane can raise the floor above
    // the current zoom. Hold there on zoom-out and allow small steps back in.
    let floor = 0.05 / fit_pixel_scale.max(1.0);
    let minimum = if current > 0.0 {
        floor.min(current)
    } else {
        floor
    };
    (current * factor).clamp(minimum, MAX_ZOOM)
}

/// Zoom multiplier for 100% Actual Size, clamped within viewr's zoom range.
#[must_use]
pub(crate) fn actual_size_zoom(fit_pixel_scale: f32) -> f32 {
    if !fit_pixel_scale.is_finite() || fit_pixel_scale <= 0.0 {
        return 1.0;
    }
    let minimum = 0.05 / fit_pixel_scale.max(1.0);
    (1.0 / fit_pixel_scale).clamp(minimum, MAX_ZOOM)
}

/// Convert a trackpad pinch magnification delta into a positive zoom multiplier.
#[must_use]
pub(crate) fn pinch_zoom_factor(delta: f64) -> Option<f32> {
    if !delta.is_finite() || delta.abs() < 1e-6 {
        return None;
    }
    let factor = delta.clamp(-0.5, 0.5).exp() as f32;
    (factor.is_finite() && factor > 0.0).then_some(factor)
}

/// Apply a multiplicative zoom while keeping the NDC point under the cursor fixed.
///
/// `cursor_ndc` is the pointer position in normalized device coordinates
/// (`[-1, 1]` on each axis, y up). `offset` is the current pan in NDC.
/// Returns the pan that should be used after `zoom` becomes `zoom * factor`.
#[must_use]
pub fn pan_after_zoom_at_cursor(offset: [f32; 2], cursor_ndc: [f32; 2], factor: f32) -> [f32; 2] {
    // offset' = cursor - (cursor - offset) * factor
    [
        cursor_ndc[0] - (cursor_ndc[0] - offset[0]) * factor,
        cursor_ndc[1] - (cursor_ndc[1] - offset[1]) * factor,
    ]
}

/// Keep a reachable portion of the placed image inside the image-safe viewport.
///
/// Motion within these bounds is unchanged. The minimum overlap is measured in
/// physical pixels and shrinks for images or viewports smaller than that amount.
/// Returns `None` when geometry cannot be displayed.
pub(crate) fn reachable_pan_offset(
    viewport: (u32, u32),
    insets: ViewportInsets,
    placement: Placement,
    minimum_visible: f32,
) -> Option<[f32; 2]> {
    let safe = safe_viewport_rect(viewport, insets)?;
    if !minimum_visible.is_finite()
        || minimum_visible <= 0.0
        || !placement
            .scale
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
        || !placement.offset.iter().all(|value| value.is_finite())
    {
        return None;
    }
    let lower = cursor_to_ndc(
        (f64::from(safe.x), f64::from(safe.y + safe.height)),
        viewport,
    )?;
    let upper = cursor_to_ndc(
        (f64::from(safe.x + safe.width), f64::from(safe.y)),
        viewport,
    )?;
    Some(std::array::from_fn(|axis| {
        let extent = if axis == 0 { viewport.0 } else { viewport.1 } as f32;
        let visible = (minimum_visible * 2.0 / extent)
            .min(placement.scale[axis] * 2.0)
            .min(upper[axis] - lower[axis]);
        let lo = lower[axis] - placement.scale[axis] + visible;
        let hi = upper[axis] + placement.scale[axis] - visible;
        if lo >= hi {
            f32::midpoint(lo, hi)
        } else {
            placement.offset[axis].clamp(lo, hi)
        }
    }))
}

/// Convert a physical-pixel cursor position to NDC (y up).
#[must_use]
pub fn cursor_to_ndc(cursor_px: (f64, f64), viewport: (u32, u32)) -> Option<[f32; 2]> {
    if !cursor_px.0.is_finite() || !cursor_px.1.is_finite() {
        return None;
    }
    let (vw, vh) = (f64::from(viewport.0), f64::from(viewport.1));
    if vw <= 0.0 || vh <= 0.0 {
        return None;
    }
    let ndc_x = ((cursor_px.0 / vw) * 2.0 - 1.0) as f32;
    let ndc_y = (1.0 - (cursor_px.1 / vh) * 2.0) as f32;
    (ndc_x.is_finite() && ndc_y.is_finite()).then_some([ndc_x, ndc_y])
}

#[cfg(test)]
mod tests {
    use super::{
        FitLimit, PhysicalViewport, ViewportInsets, cursor_to_ndc, fit_pixel_scale,
        fit_to_physical_viewport, fit_to_viewport, fit_to_viewport_for_mode, fit_to_window,
        pan_after_zoom_at_cursor, physical_rect_to_logical, reachable_pan_offset,
        safe_viewport_rect, uv_transform,
    };

    fn is_zero(v: [f32; 2]) -> bool {
        v[0].abs() < f32::EPSILON && v[1].abs() < f32::EPSILON
    }

    fn assert_matrix_close(actual: [f32; 4], expected: [f32; 4]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn exact_fit_fills_both_axes() {
        let p = fit_to_window((800, 600), (800, 600), false);
        assert!((p.scale[0] - 1.0).abs() < 1e-6);
        assert!((p.scale[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn wide_image_letterboxes_vertically() {
        // A 2:1 image in a 1:1 viewport fills width, is half height.
        let p = fit_to_window((1000, 1000), (2000, 1000), false);
        assert!((p.scale[0] - 1.0).abs() < 1e-6);
        assert!((p.scale[1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn tall_image_letterboxes_horizontally() {
        let p = fit_to_window((1000, 1000), (1000, 2000), false);
        assert!((p.scale[0] - 0.5).abs() < 1e-6);
        assert!((p.scale[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_small_image_fills_the_window_unless_fit_is_capped() {
        // A 100 by 100 source in a 1000 by 1000 viewport fills both axes.
        let filled = fit_to_window((1000, 1000), (100, 100), false);
        assert!((filled.scale[0] - 1.0).abs() < 1e-6);
        assert!((filled.scale[1] - 1.0).abs() < 1e-6);

        // The session cap restores the historical actual-size rest.
        let capped = fit_to_viewport_for_mode(
            (1000, 1000),
            (100, 100),
            false,
            ViewportInsets::default(),
            FitLimit::ActualSize,
        );
        assert!((capped.scale[0] - 0.1).abs() < 1e-6);
        assert!((capped.scale[1] - 0.1).abs() < 1e-6);
        assert!(capped.offset[0].abs() < 1e-6);
        assert!(capped.offset[1].abs() < 1e-6);
    }

    #[test]
    fn fit_limit_fills_unless_a_window_asks_for_the_cap() {
        assert_eq!(FitLimit::for_view(false, false), FitLimit::Fill);
        assert_eq!(FitLimit::for_view(true, false), FitLimit::Fill);
        assert_eq!(FitLimit::for_view(true, true), FitLimit::Fill);
        assert_eq!(FitLimit::for_view(false, true), FitLimit::ActualSize);
    }

    #[test]
    fn is_always_centered() {
        let p = fit_to_window((1280, 720), (4000, 3000), false);
        assert!(is_zero(p.offset));
    }

    #[test]
    fn degenerate_dimensions_are_hidden_not_panicking() {
        assert!(is_zero(fit_to_window((0, 0), (100, 100), false).scale));
        assert!(is_zero(fit_to_window((100, 100), (0, 0), false).scale));
    }

    #[test]
    fn docked_panels_center_and_fit_inside_the_remaining_viewport() {
        let p = fit_to_viewport(
            (1000, 800),
            (700, 600),
            false,
            ViewportInsets {
                left: 100.0,
                right: 200.0,
                top: 50.0,
                bottom: 150.0,
            },
        );
        assert!((p.scale[0] - 0.7).abs() < 1e-6);
        assert!((p.scale[1] - 0.75).abs() < 1e-6);
        assert!((p.offset[0] + 0.1).abs() < 1e-6);
        assert!((p.offset[1] - 0.125).abs() < 1e-6);
    }

    #[test]
    fn arbitrary_physical_viewport_centers_the_complete_image_in_its_cell() {
        let placement = fit_to_physical_viewport(
            (1000, 800),
            (800, 400),
            PhysicalViewport {
                x: 100,
                y: 200,
                width: 400,
                height: 300,
            },
            false,
        );
        assert!((placement.scale[0] - 0.4).abs() < 1e-6);
        assert!((placement.scale[1] - 0.25).abs() < 1e-6);
        assert!((placement.offset[0] + 0.4).abs() < 1e-6);
        assert!((placement.offset[1] - 0.125).abs() < 1e-6);

        let rotated = fit_to_physical_viewport(
            (1000, 800),
            (800, 400),
            PhysicalViewport {
                x: 100,
                y: 200,
                width: 400,
                height: 300,
            },
            true,
        );
        assert!((rotated.scale[0] - 0.15).abs() < 1e-6);
        assert!((rotated.scale[1] - 0.375).abs() < 1e-6);
    }

    #[test]
    fn collage_tile_enlarges_a_complete_small_image_without_changing_its_aspect() {
        let placement = fit_to_physical_viewport(
            (1000, 800),
            (30, 40),
            PhysicalViewport {
                x: 100,
                y: 200,
                width: 300,
                height: 400,
            },
            false,
        );
        assert!((placement.scale[0] - 0.3).abs() < 1e-6);
        assert!((placement.scale[1] - 0.5).abs() < 1e-6);
        assert!((placement.offset[0] + 0.5).abs() < 1e-6);
        assert!(placement.offset[1].abs() < 1e-6);
        assert!(placement.crop_rect.iter().all(|value| value.abs() < 1e-6));
    }

    #[test]
    fn a_small_source_fills_the_viewport_unless_fit_is_capped() {
        // A 64 by 64 source in a 1000 by 560 viewport fills the shorter axis
        // and stays centered. The session cap keeps it at its own pixels.
        let small = fit_to_viewport((1000, 560), (64, 64), false, ViewportInsets::default());
        assert!((small.scale[0] - 560.0 / 1000.0).abs() < 1e-6);
        assert!((small.scale[1] - 1.0).abs() < 1e-6);
        assert!(small.offset[0].abs() < 1e-6);
        assert!(small.offset[1].abs() < 1e-6);
        assert!(
            (fit_pixel_scale((1000, 560), (64, 64), false, ViewportInsets::default()) - 8.75).abs()
                < 1e-6
        );
        assert!(
            (super::fit_pixel_scale_for_mode(
                (1000, 560),
                (64, 64),
                false,
                ViewportInsets::default(),
                FitLimit::ActualSize,
            ) - 1.0)
                .abs()
                < 1e-6
        );

        // An image that already exceeds one axis is still shrunk to fit.
        assert!(
            (fit_pixel_scale((1000, 560), (2000, 1000), false, ViewportInsets::default()) - 0.5)
                .abs()
                < 1e-6
        );

        // The cap is per fitted axis, not per source axis: a source narrower
        // than the viewport but taller than it still shrinks.
        assert!(
            (fit_pixel_scale((1000, 560), (100, 1120), false, ViewportInsets::default()) - 0.5)
                .abs()
                < 1e-6
        );

        // Rotation swaps the source axes before the scale is derived. A square
        // still fills the shorter axis.
        assert!(
            (fit_pixel_scale((1000, 560), (64, 64), true, ViewportInsets::default()) - 8.75).abs()
                < 1e-6
        );

        // Chrome reduces the space. A small source still fills what remains.
        let docked = fit_pixel_scale(
            (1000, 560),
            (64, 64),
            false,
            ViewportInsets {
                left: 64.0,
                right: 304.0,
                top: 40.0,
                bottom: 112.0,
            },
        );
        assert!((docked - 6.375).abs() < 1e-6);
    }

    #[test]
    fn fullscreen_fits_small_and_large_images_without_cropping() {
        for image in [(64, 64), (100, 60), (60, 100), (6000, 4000)] {
            for rotated in [false, true] {
                let insets = ViewportInsets {
                    left: 300.0,
                    ..ViewportInsets::default()
                };
                let placed = super::fit_to_viewport_for_mode(
                    (1920, 1080),
                    image,
                    rotated,
                    insets,
                    FitLimit::Fill,
                );
                let width = placed.scale[0] * 1920.0;
                let height = placed.scale[1] * 1080.0;
                assert!(width <= 1620.01 && height <= 1080.01);
                assert!((width - 1620.0).abs() < 0.01 || (height - 1080.0).abs() < 0.01);
                let (source_width, source_height) =
                    if rotated { (image.1, image.0) } else { image };
                assert!((width / height - source_width as f32 / source_height as f32).abs() < 1e-5);
                assert!((placed.offset[0] - 300.0 / 1920.0).abs() < 1e-6);
                let fit_scale = super::fit_pixel_scale_for_mode(
                    (1920, 1080),
                    image,
                    rotated,
                    insets,
                    FitLimit::Fill,
                );
                assert!((width / fit_scale - source_width as f32).abs() < 0.01);
                assert!((height / fit_scale - source_height as f32).abs() < 0.01);
            }
        }
        let windowed_scale = super::fit_pixel_scale_for_mode(
            (1920, 1080),
            (64, 64),
            false,
            ViewportInsets::default(),
            FitLimit::Fill,
        );
        assert!((windowed_scale - 1080.0 / 64.0).abs() < 1e-4);
        let capped_scale = super::fit_pixel_scale_for_mode(
            (1920, 1080),
            (64, 64),
            false,
            ViewportInsets::default(),
            FitLimit::ActualSize,
        );
        assert!((capped_scale - 1.0).abs() < 1e-6);
        let hidden = super::fit_to_viewport_for_mode(
            (0, 0),
            (64, 64),
            false,
            ViewportInsets::default(),
            FitLimit::Fill,
        );
        assert!(hidden.scale.iter().all(|value| value.abs() < f32::EPSILON));
    }

    #[test]
    fn zoom_steps_from_actual_size_remain_small_after_fullscreen_enlargement() {
        for fit_scale in [1.0, 10.0, 1080.0] {
            let actual = 1.0 / fit_scale;
            for factor in [1.15, 1.0 / 1.15] {
                let stepped = super::zoom_after_step(actual, factor, fit_scale);
                assert!((stepped * fit_scale - factor).abs() < 1e-6);
            }
            assert!((super::zoom_after_step(0.0, 0.5, fit_scale) * fit_scale - 0.05).abs() < 1e-6);
        }
        assert_eq!(
            super::zoom_after_step(64.0, 1.15, 1.0).to_bits(),
            64.0_f32.to_bits()
        );
        for invalid in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
            assert_eq!(
                super::zoom_after_step(1.0, invalid, 1.0).to_bits(),
                1.0_f32.to_bits()
            );
        }
    }

    #[test]
    fn fit_pixel_scale_reports_actual_display_ratio() {
        assert!(
            (fit_pixel_scale((1000, 800), (2000, 1000), false, ViewportInsets::default()) - 0.5)
                .abs()
                < 1e-6
        );
        assert!(
            (fit_pixel_scale((800, 1000), (2000, 1000), true, ViewportInsets::default()) - 0.5)
                .abs()
                < 1e-6
        );
        assert!(
            fit_pixel_scale((0, 800), (2000, 1000), false, ViewportInsets::default()).abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn chrome_that_consumes_an_axis_hides_the_image() {
        let p = fit_to_viewport(
            (800, 600),
            (100, 100),
            false,
            ViewportInsets {
                left: 500.0,
                right: 500.0,
                ..ViewportInsets::default()
            },
        );
        assert!(is_zero(p.scale));
    }

    #[test]
    fn safe_viewport_rounds_fractional_chrome_inward() {
        let rect = safe_viewport_rect(
            (1000, 800),
            ViewportInsets {
                left: 55.2,
                right: 100.4,
                top: 50.1,
                bottom: 75.5,
            },
        );
        assert_eq!(
            rect,
            Some(PhysicalViewport {
                x: 56,
                y: 51,
                width: 843,
                height: 673,
            })
        );
    }

    #[test]
    fn safe_viewport_rejects_fully_consumed_window() {
        assert_eq!(
            safe_viewport_rect(
                (100, 100),
                ViewportInsets {
                    left: 60.0,
                    right: 40.0,
                    ..ViewportInsets::default()
                }
            ),
            None
        );
    }

    #[test]
    fn physical_geometry_converts_to_logical_points() {
        assert_eq!(
            physical_rect_to_logical([20.0, 40.0, 220.0, 140.0], 2.0),
            Some([10.0, 20.0, 110.0, 70.0])
        );
        assert_eq!(physical_rect_to_logical([0.0; 4], 0.0), None);
        assert_eq!(
            PhysicalViewport {
                x: 20,
                y: 40,
                width: 200,
                height: 100,
            }
            .logical_bounds(2.0),
            Some([10.0, 20.0, 110.0, 70.0])
        );
    }

    #[test]
    fn physical_viewport_is_clamped_to_the_render_target() {
        let viewport = PhysicalViewport {
            x: 80,
            y: 30,
            width: 100,
            height: 90,
        };
        assert_eq!(
            viewport.intersect((120, 80)),
            Some(PhysicalViewport {
                x: 80,
                y: 30,
                width: 40,
                height: 50,
            })
        );
        assert_eq!(viewport.intersect((80, 80)), None);
    }

    #[test]
    fn uv_transform_normalizes_turns_and_applies_flips_once() {
        assert_matrix_close(uv_transform(0, false, false), [1.0, 0.0, 0.0, 1.0]);
        assert_matrix_close(uv_transform(5, false, false), [0.0, -1.0, 1.0, 0.0]);
        assert_matrix_close(uv_transform(-1, false, false), [0.0, 1.0, -1.0, 0.0]);
        assert_matrix_close(uv_transform(0, true, false), [-1.0, 0.0, -0.0, 1.0]);
        assert_matrix_close(uv_transform(0, false, true), [1.0, -0.0, 0.0, -1.0]);
    }

    #[test]
    fn zoom_at_cursor_keeps_cursor_point_fixed() {
        // Point under cursor relative to image center should stay fixed after zoom.
        let offset = [0.2_f32, -0.1];
        let cursor = [0.5_f32, 0.25];
        let factor = 1.15_f32;
        let new_off = pan_after_zoom_at_cursor(offset, cursor, factor);
        // (cursor - offset) / 1  == (cursor - new_off) / factor
        let old_rel = [cursor[0] - offset[0], cursor[1] - offset[1]];
        let new_rel = [
            (cursor[0] - new_off[0]) / factor,
            (cursor[1] - new_off[1]) / factor,
        ];
        assert!((old_rel[0] - new_rel[0]).abs() < 1e-5);
        assert!((old_rel[1] - new_rel[1]).abs() < 1e-5);
    }

    #[test]
    fn pan_limits_preserve_free_motion_until_the_image_becomes_unreachable() {
        let mut placement = fit_to_window((800, 600), (800, 600), false);
        placement.offset = [0.2, -0.1];
        assert_eq!(
            reachable_pan_offset((800, 600), ViewportInsets::default(), placement, 32.0),
            Some(placement.offset)
        );
        placement.offset = [10.0, -10.0];
        let offset = reachable_pan_offset((800, 600), ViewportInsets::default(), placement, 32.0)
            .expect("valid geometry");
        assert!((offset[0] - 1.92).abs() < 1e-5);
        assert!((offset[1] + (2.0 - 64.0 / 600.0)).abs() < 1e-5);
        placement.offset = offset;
        assert_eq!(
            reachable_pan_offset((800, 600), ViewportInsets::default(), placement, 32.0),
            Some(offset),
            "rechecking a bounded pan does not drift"
        );
    }

    #[test]
    fn pan_limits_keep_rotated_and_tiny_images_reachable_behind_docked_chrome() {
        let viewport = (1200, 900);
        let insets = ViewportInsets {
            left: 200.0,
            right: 100.0,
            top: 48.0,
            bottom: 160.0,
        };
        let safe = safe_viewport_rect(viewport, insets).expect("viewport");
        for image in [(2400, 1600), (12, 8), (1, 1)] {
            for rotated in [false, true] {
                for zoom in [0.05, 1.0, 4.0, 64.0] {
                    for desired in [[-100.0, -100.0], [100.0, 100.0], [-100.0, 100.0]] {
                        let mut placement = fit_to_viewport(viewport, image, rotated, insets);
                        placement.scale = placement.scale.map(|value| value * zoom);
                        placement.offset = desired;
                        let offset = reachable_pan_offset(viewport, insets, placement, 64.0)
                            .expect("valid placement");
                        let center = [(offset[0] + 1.0) * 600.0, (1.0 - offset[1]) * 450.0];
                        let half = [placement.scale[0] * 600.0, placement.scale[1] * 450.0];
                        for (axis, start, extent) in
                            [(0, safe.x, safe.width), (1, safe.y, safe.height)]
                        {
                            let overlap = (center[axis] + half[axis]).min((start + extent) as f32)
                                - (center[axis] - half[axis]).max(start as f32);
                            let required = 64.0_f32.min(half[axis] * 2.0).min(extent as f32);
                            assert!(
                                overlap + 0.01 >= required,
                                "image={image:?} rotated={rotated} zoom={zoom} axis={axis}: {overlap} < {required}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pan_limits_reject_hidden_or_invalid_geometry() {
        let placement = fit_to_window((800, 600), (800, 600), false);
        for viewport in [(0, 600), (800, 0)] {
            assert_eq!(
                reachable_pan_offset(viewport, ViewportInsets::default(), placement, 32.0),
                None
            );
        }
        assert_eq!(
            reachable_pan_offset(
                (800, 600),
                ViewportInsets {
                    left: 800.0,
                    ..ViewportInsets::default()
                },
                placement,
                32.0
            ),
            None
        );
        for margin in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                reachable_pan_offset((800, 600), ViewportInsets::default(), placement, margin),
                None
            );
        }
        for (scale, offset) in [
            ([0.0, 1.0], [0.0, 0.0]),
            ([1.0, f32::NAN], [0.0, 0.0]),
            ([1.0, 1.0], [f32::INFINITY, 0.0]),
        ] {
            let invalid = super::Placement {
                scale,
                offset,
                ..placement
            };
            assert_eq!(
                reachable_pan_offset((800, 600), ViewportInsets::default(), invalid, 32.0),
                None
            );
        }
    }

    #[test]
    fn cursor_to_ndc_center_is_origin() {
        let n = cursor_to_ndc((400.0, 300.0), (800, 600)).unwrap();
        assert!(n[0].abs() < 1e-5);
        assert!(n[1].abs() < 1e-5);
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1e42_f64,
            -1e42_f64,
        ] {
            assert_eq!(cursor_to_ndc((bad, 300.0), (800, 600)), None);
            assert_eq!(cursor_to_ndc((400.0, bad), (800, 600)), None);
        }
    }

    #[test]
    fn reachable_pan_offset_handles_narrow_hidpi_and_tiny_viewports_without_panic() {
        for (viewport, insets) in [
            (
                (793_u32, 900_u32),
                ViewportInsets {
                    left: 0.0,
                    top: 64.0,
                    right: 0.0,
                    bottom: 64.0,
                },
            ),
            (
                (320_u32, 480_u32),
                ViewportInsets {
                    left: 0.0,
                    top: 40.0,
                    right: 0.0,
                    bottom: 40.0,
                },
            ),
        ] {
            for scale in [1e-6_f32, 0.01, 0.5, 1.0, 2.0] {
                let placement = super::Placement {
                    scale: [scale, scale],
                    offset: [0.0, 0.0],
                    uv_matrix: [1.0, 0.0, 0.0, 1.0],
                    crop_rect: [0.0, 0.0, 0.0, 0.0],
                    inspect_params: [0.0; 4],
                };
                if let Some(offset) = reachable_pan_offset(viewport, insets, placement, 24.0) {
                    assert!(offset[0].is_finite() && offset[1].is_finite());
                }
            }
        }
    }

    #[test]
    fn actual_size_zoom_clamps_huge_panoramas_to_max_zoom() {
        let panorama_fit = 0.005_f32;
        let actual = super::actual_size_zoom(panorama_fit);
        assert_eq!(actual, super::MAX_ZOOM);
        // Stepping zoom in after Actual Size must not jump downward.
        assert!(super::zoom_after_step(actual, 1.15, panorama_fit) >= actual);
        assert_eq!(super::actual_size_zoom(0.0), 1.0);
        assert_eq!(super::actual_size_zoom(f32::NAN), 1.0);
        assert!((super::actual_size_zoom(0.5) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn pinch_zoom_factor_is_symmetric_bounded_and_rejects_noise() {
        assert_eq!(super::pinch_zoom_factor(0.0), None);
        assert_eq!(super::pinch_zoom_factor(1e-9), None);
        assert_eq!(super::pinch_zoom_factor(f64::NAN), None);
        assert_eq!(super::pinch_zoom_factor(f64::INFINITY), None);
        let zoom_in = super::pinch_zoom_factor(0.2).unwrap();
        let zoom_out = super::pinch_zoom_factor(-0.2).unwrap();
        assert!(zoom_in > 1.0);
        assert!(zoom_out < 1.0);
        assert!((zoom_in * zoom_out - 1.0).abs() < 1e-5);
        assert_eq!(
            super::pinch_zoom_factor(10.0),
            super::pinch_zoom_factor(0.5)
        );
        assert_eq!(
            super::pinch_zoom_factor(-10.0),
            super::pinch_zoom_factor(-0.5)
        );
    }
}

//! Pure crop geometry and output calculations.

/// The aspect-ratio constraint to enforce when cropping.
///
/// Fixed ratios are data rather than enum variants so adding a preset never
/// requires another branch in the crop geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropRatio {
    /// Free-form cropping with no locked ratio.
    Free,
    /// Preserve the current image's original pixel aspect ratio.
    Original,
    /// Lock to an explicit width-to-height ratio.
    Fixed {
        /// Relative width component. Zero is treated as an unlocked ratio.
        width: u16,
        /// Relative height component. Zero is treated as an unlocked ratio.
        height: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CropHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl CropRatio {
    /// A square crop.
    pub const SQUARE: Self = Self::fixed(1, 1);
    /// Standard 3:2 landscape photography crop.
    pub const THREE_TWO: Self = Self::fixed(3, 2);
    /// Portrait orientation of [`Self::THREE_TWO`].
    pub const TWO_THREE: Self = Self::fixed(2, 3);
    /// Standard 4:3 landscape crop.
    pub const FOUR_THREE: Self = Self::fixed(4, 3);
    /// Portrait orientation of [`Self::FOUR_THREE`].
    pub const THREE_FOUR: Self = Self::fixed(3, 4);
    /// Common 8x10 and 16x20 landscape print crop.
    pub const FIVE_FOUR: Self = Self::fixed(5, 4);
    /// Portrait orientation of [`Self::FIVE_FOUR`].
    pub const FOUR_FIVE: Self = Self::fixed(4, 5);
    /// Standard 5:3 landscape crop.
    pub const FIVE_THREE: Self = Self::fixed(5, 3);
    /// Portrait orientation of [`Self::FIVE_THREE`].
    pub const THREE_FIVE: Self = Self::fixed(3, 5);
    /// Widescreen landscape crop.
    pub const SIXTEEN_NINE: Self = Self::fixed(16, 9);
    /// Portrait orientation of [`Self::SIXTEEN_NINE`].
    pub const NINE_SIXTEEN: Self = Self::fixed(9, 16);

    /// Construct an explicit width-to-height crop ratio.
    #[must_use]
    pub const fn fixed(width: u16, height: u16) -> Self {
        Self::Fixed { width, height }
    }

    /// Return explicit ratio components, if this is a fixed ratio.
    #[must_use]
    pub const fn components(self) -> Option<(u16, u16)> {
        match self {
            Self::Fixed { width, height } if width != 0 && height != 0 => Some((width, height)),
            Self::Free | Self::Original | Self::Fixed { .. } => None,
        }
    }

    /// A compact label suitable for the crop toolbar.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Free => "Free".to_owned(),
            Self::Original => "Original".to_owned(),
            Self::Fixed { width, height } => format!("{width}:{height}"),
        }
    }
}
/// Maximum horizon straighten angle in degrees (`-45..=+45`).
pub const MAX_STRAIGHTEN_DEGREES: f32 = 45.0;

const DEFAULT_CROP_MARGIN: f32 = 0.1;
const MINIMUM_CROP_SPAN: f32 = 0.02;

/// Clamp a horizon straighten angle into `[-45, +45]` degrees, snapping tiny
/// values near zero cleanly to `0.0`.
#[must_use]
pub fn clamp_straighten_degrees(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let clamped = degrees.clamp(-MAX_STRAIGHTEN_DEGREES, MAX_STRAIGHTEN_DEGREES);
    if clamped.abs() < 0.05 { 0.0 } else { clamped }
}

/// Largest axis-aligned UV crop rectangle fitting completely inside an image
/// rotated by `angle_degrees`.
#[must_use]
pub fn inscribed_crop_rect(
    image_size: (u32, u32),
    angle_degrees: f32,
    ratio: CropRatio,
) -> [f32; 4] {
    let (iw, ih) = image_size;
    if iw == 0 || ih == 0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let w = iw as f32;
    let h = ih as f32;
    let target_aspect = crop_pixel_aspect(image_size, ratio).unwrap_or(w / h);
    let theta = clamp_straighten_degrees(angle_degrees).abs().to_radians();
    if theta < 1e-4 {
        return default_crop_rect(image_size, ratio);
    }
    let c = theta.cos();
    let s = theta.sin();
    let u_max = (w / (c + s / target_aspect)).min(h / (s + c / target_aspect));
    let v_max = u_max / target_aspect;
    // Slight inward epsilon keeps quantized integer edges strictly inside bounds.
    // Never clamp the lower bound up past the inscribed maximum, or extreme
    // panoramas rotated sharply will overflow outside [0, 1]^2.
    let safety = 0.9995_f32;
    let half_uv_x = ((u_max * safety) / (2.0 * w)).clamp(0.0, 0.5);
    let half_uv_y = ((v_max * safety) / (2.0 * h)).clamp(0.0, 0.5);
    [
        0.5 - half_uv_x,
        0.5 - half_uv_y,
        0.5 + half_uv_x,
        0.5 + half_uv_y,
    ]
}

/// Return whether every corner of normalized `rect` stays inside `[0, 1]^2`
/// when inverse-rotated by `angle_degrees` around the image center.
#[must_use]
pub fn crop_rect_fits_straightened(
    rect: [f32; 4],
    image_size: (u32, u32),
    angle_degrees: f32,
) -> bool {
    let (iw, ih) = image_size;
    if iw == 0 || ih == 0 || !rect.iter().all(|v| v.is_finite()) {
        return false;
    }
    let normalized = sanitize_crop_bounds(rect);
    let theta = clamp_straighten_degrees(angle_degrees).to_radians();
    if theta.abs() < 1e-4 {
        return true;
    }
    let w = iw as f32;
    let h = ih as f32;
    let c = theta.cos();
    let s = theta.sin();
    for x in [normalized[0], normalized[2]] {
        for y in [normalized[1], normalized[3]] {
            let dx = (x - 0.5) * w;
            let dy = (y - 0.5) * h;
            let sx = (dx * c + dy * s) / w + 0.5;
            let sy = (-dx * s + dy * c) / h + 0.5;
            if sx < -1e-5 || sx > 1.0 + 1e-5 || sy < -1e-5 || sy > 1.0 + 1e-5 {
                return false;
            }
        }
    }
    true
}

/// Keep `rect` if it fits inside the straightened frame; otherwise compute
/// the largest centered inscribed rectangle for `ratio`.
#[must_use]
pub fn constrain_crop_rect_for_straighten(
    rect: [f32; 4],
    image_size: (u32, u32),
    angle_degrees: f32,
    ratio: CropRatio,
) -> [f32; 4] {
    let clamped = clamp_straighten_degrees(angle_degrees);
    if clamped == 0.0 || crop_rect_fits_straightened(rect, image_size, clamped) {
        sanitize_crop_bounds(rect)
    } else {
        inscribed_crop_rect(image_size, clamped, ratio)
    }
}

/// Smoothly clamp a live crop move or handle resize against the rotated photo
/// boundary when straightened, preserving aspect ratio for locked drags.
#[must_use]
pub(crate) fn clamp_crop_change_to_straighten(
    previous: [f32; 4],
    candidate: [f32; 4],
    image_size: (u32, u32),
    angle_degrees: f32,
    ratio: CropRatio,
) -> [f32; 4] {
    let clamped = clamp_straighten_degrees(angle_degrees);
    if clamped == 0.0 || crop_rect_fits_straightened(candidate, image_size, clamped) {
        return candidate;
    }
    if !crop_rect_fits_straightened(previous, image_size, clamped) {
        return inscribed_crop_rect(image_size, clamped, ratio);
    }
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..14 {
        let mid = f32::midpoint(lo, hi);
        let probe = std::array::from_fn(|i| previous[i] + (candidate[i] - previous[i]) * mid);
        if crop_rect_fits_straightened(probe, image_size, clamped) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    std::array::from_fn(|i| previous[i] + (candidate[i] - previous[i]) * lo)
}

/// Convert a ratio chosen in visible/output orientation to the decoded source
/// axes used by crop geometry. A quarter turn swaps width and height.
pub(crate) fn crop_ratio_for_source(ratio: CropRatio, rotation_steps: i32) -> CropRatio {
    if rotation_steps.rem_euclid(2) == 0 {
        return ratio;
    }
    match ratio {
        CropRatio::Fixed { width, height } => CropRatio::fixed(height, width),
        CropRatio::Free | CropRatio::Original => ratio,
    }
}

/// Quantize a normalized crop selection for a straighten angle through the
/// exact exporter path. Chrome and accessibility consumers use this seam so
/// announced pixel bounds cannot drift from the full-resolution crop that
/// will be written.
pub(crate) fn quantized_crop_pixel_rect_for_straighten(
    rect: [f32; 4],
    width: u32,
    height: u32,
    ratio: CropRatio,
    angle_degrees: f32,
) -> Option<crate::edit::Rect> {
    crop_pixel_rect_for_straighten(rect, width, height, ratio, angle_degrees)
}

fn crop_integer_ratio(ratio: CropRatio) -> Option<(u32, u32)> {
    let (width, height) = match ratio {
        CropRatio::Fixed { width, height } if width != 0 && height != 0 => {
            (u32::from(width), u32::from(height))
        }
        CropRatio::Free | CropRatio::Original | CropRatio::Fixed { .. } => return None,
    };
    let divisor = greatest_common_divisor(width, height);
    Some((width / divisor, height / divisor))
}

const fn greatest_common_divisor(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}

pub(crate) fn reduced_crop_ratio(width: u32, height: u32) -> Option<(u16, u16)> {
    if width == 0 || height == 0 {
        return None;
    }
    let divisor = greatest_common_divisor(width, height);
    let width = u16::try_from(width / divisor).ok()?;
    let height = u16::try_from(height / divisor).ok()?;
    Some((width, height))
}

pub(crate) fn crop_pixel_aspect(image_size: (u32, u32), ratio: CropRatio) -> Option<f32> {
    let (image_width, image_height) = image_size;
    if image_width == 0 || image_height == 0 {
        return None;
    }
    match ratio {
        CropRatio::Original => Some(image_width as f32 / image_height as f32),
        CropRatio::Fixed { width, height } if width != 0 && height != 0 => {
            Some(f32::from(width) / f32::from(height))
        }
        CropRatio::Free | CropRatio::Fixed { .. } => None,
    }
}

fn crop_uv_aspect(image_size: (u32, u32), ratio: CropRatio) -> Option<f32> {
    let (image_width, image_height) = image_size;
    let pixel_aspect = crop_pixel_aspect(image_size, ratio)?;
    Some(pixel_aspect * image_height as f32 / image_width as f32)
}

pub(crate) fn default_crop_rect(image_size: (u32, u32), ratio: CropRatio) -> [f32; 4] {
    fit_crop_rect_to_ratio(
        [
            DEFAULT_CROP_MARGIN,
            DEFAULT_CROP_MARGIN,
            1.0 - DEFAULT_CROP_MARGIN,
            1.0 - DEFAULT_CROP_MARGIN,
        ],
        image_size,
        ratio,
    )
}

fn sanitize_crop_bounds(bounds: [f32; 4]) -> [f32; 4] {
    let finite_or = |value: f32, fallback: f32| if value.is_finite() { value } else { fallback };
    let x0 = finite_or(bounds[0], DEFAULT_CROP_MARGIN);
    let y0 = finite_or(bounds[1], DEFAULT_CROP_MARGIN);
    let x1 = finite_or(bounds[2], 1.0 - DEFAULT_CROP_MARGIN);
    let y1 = finite_or(bounds[3], 1.0 - DEFAULT_CROP_MARGIN);
    let left = x0.min(x1).clamp(0.0, 1.0);
    let top = y0.min(y1).clamp(0.0, 1.0);
    let right = x0.max(x1).clamp(left, 1.0);
    let bottom = y0.max(y1).clamp(top, 1.0);
    [left, top, right, bottom]
}

pub(crate) fn fit_crop_rect_to_ratio(
    bounds: [f32; 4],
    image_size: (u32, u32),
    ratio: CropRatio,
) -> [f32; 4] {
    let [left, top, right, bottom] = sanitize_crop_bounds(bounds);
    let Some(aspect) = crop_uv_aspect(image_size, ratio) else {
        return [left, top, right, bottom];
    };
    let available_width = right - left;
    let available_height = bottom - top;
    if available_width <= 0.0 || available_height <= 0.0 {
        return [left, top, right, bottom];
    }

    let (width, height) = if available_width / available_height > aspect {
        (available_height * aspect, available_height)
    } else {
        (available_width, available_width / aspect)
    };
    let center_x = f32::midpoint(left, right);
    let center_y = f32::midpoint(top, bottom);
    [
        center_x - width * 0.5,
        center_y - height * 0.5,
        center_x + width * 0.5,
        center_y + height * 0.5,
    ]
}

/// Compute a normalized crop rectangle from a pointer drag between `start` and `end`.
///
/// Returns `None` for non-finite inputs, zero-sized images, or zero-area drags
/// (such as dragging purely inside the letterbox margin outside `[0.0, 1.0]`).
/// When a locked aspect ratio is active, pure horizontal or vertical drags
/// derive the missing axis from the target ratio while staying inside `[0.0, 1.0]`.
pub(crate) fn crop_drag_rect(
    start: (f32, f32),
    end: (f32, f32),
    image_size: (u32, u32),
    ratio: CropRatio,
) -> Option<[f32; 4]> {
    if !start.0.is_finite()
        || !start.1.is_finite()
        || !end.0.is_finite()
        || !end.1.is_finite()
        || image_size.0 == 0
        || image_size.1 == 0
    {
        return None;
    }
    let sx = start.0.clamp(0.0, 1.0);
    let sy = start.1.clamp(0.0, 1.0);
    let ex = end.0.clamp(0.0, 1.0);
    let ey = end.1.clamp(0.0, 1.0);

    let mut u_min = sx.min(ex);
    let mut v_min = sy.min(ey);
    let mut u_max = sx.max(ex);
    let mut v_max = sy.max(ey);

    let img_w = image_size.0 as f32;
    let img_h = image_size.1 as f32;

    if let Some(target_ratio) = crop_pixel_aspect(image_size, ratio) {
        let width = (u_max - u_min) * img_w;
        let height = (v_max - v_min) * img_h;
        if width <= 0.0 && height <= 0.0 {
            return None;
        }
        if height <= 0.0 {
            let v_diff = (width / target_ratio) / img_h;
            if ey >= sy {
                v_max = (v_min + v_diff).min(1.0);
                if v_max - v_min < v_diff {
                    v_min = (v_max - v_diff).max(0.0);
                }
            } else {
                v_min = (v_max - v_diff).max(0.0);
                if v_max - v_min < v_diff {
                    v_max = (v_min + v_diff).min(1.0);
                }
            }
            let actual_height = (v_max - v_min) * img_h;
            let fitted_u = (actual_height * target_ratio) / img_w;
            if ex >= sx {
                u_max = (u_min + fitted_u).min(1.0);
            } else {
                u_min = (u_max - fitted_u).max(0.0);
            }
        } else if width <= 0.0 {
            let u_diff = (height * target_ratio) / img_w;
            if ex >= sx {
                u_max = (u_min + u_diff).min(1.0);
                if u_max - u_min < u_diff {
                    u_min = (u_max - u_diff).max(0.0);
                }
            } else {
                u_min = (u_max - u_diff).max(0.0);
                if u_max - u_min < u_diff {
                    u_max = (u_min + u_diff).min(1.0);
                }
            }
            let actual_width = (u_max - u_min) * img_w;
            let fitted_v = (actual_width / target_ratio) / img_h;
            if ey >= sy {
                v_max = (v_min + fitted_v).min(1.0);
            } else {
                v_min = (v_max - fitted_v).max(0.0);
            }
        } else {
            let current_ratio = width / height;
            if current_ratio > target_ratio {
                let u_diff = (height * target_ratio) / img_w;
                if ex >= sx {
                    u_max = (u_min + u_diff).min(1.0);
                } else {
                    u_min = (u_max - u_diff).max(0.0);
                }
            } else {
                let v_diff = (width / target_ratio) / img_h;
                if ey >= sy {
                    v_max = (v_min + v_diff).min(1.0);
                } else {
                    v_min = (v_max - v_diff).max(0.0);
                }
            }
        }
    } else if u_max - u_min <= 0.0 || v_max - v_min <= 0.0 {
        return None;
    }

    let rect = [
        u_min.clamp(0.0, 1.0),
        v_min.clamp(0.0, 1.0),
        u_max.clamp(0.0, 1.0),
        v_max.clamp(0.0, 1.0),
    ];
    (rect[2] > rect[0] && rect[3] > rect[1]).then_some(rect)
}

pub(crate) fn crop_handle_from_uv(rect: [f32; 4], point: (f32, f32)) -> CropHandle {
    fn nearest_zone(value: f32, start: f32, end: f32) -> i8 {
        let center = f32::midpoint(start, end);
        let candidates = [
            ((value - start).abs(), -1),
            ((value - center).abs(), 0),
            ((value - end).abs(), 1),
        ];
        candidates
            .into_iter()
            .min_by(|left, right| left.0.total_cmp(&right.0))
            .map_or(0, |candidate| candidate.1)
    }

    let left = rect[0].min(rect[2]);
    let top = rect[1].min(rect[3]);
    let right = rect[0].max(rect[2]);
    let bottom = rect[1].max(rect[3]);
    match (
        nearest_zone(point.0, left, right),
        nearest_zone(point.1, top, bottom),
    ) {
        (-1, -1) => CropHandle::TopLeft,
        (0, -1) => CropHandle::Top,
        (1, -1) => CropHandle::TopRight,
        (1, 0) => CropHandle::Right,
        (1, 1) => CropHandle::BottomRight,
        (0, 1) => CropHandle::Bottom,
        (-1, 1) => CropHandle::BottomLeft,
        (-1, 0) => CropHandle::Left,
        // A handle center never maps to the middle, but choosing the nearest
        // horizontal edge is a deterministic fallback for malformed geometry.
        (0, 0) => {
            if (point.0 - left).abs() <= (right - point.0).abs() {
                CropHandle::Left
            } else {
                CropHandle::Right
            }
        }
        _ => CropHandle::Right,
    }
}

pub(crate) fn resize_crop_rect_from_pointer(
    rect: [f32; 4],
    image_size: (u32, u32),
    ratio: CropRatio,
    handle: CropHandle,
    pointer: (f32, f32),
) -> [f32; 4] {
    let normalized = sanitize_crop_bounds(rect);
    if !pointer.0.is_finite() || !pointer.1.is_finite() {
        return normalized;
    }
    let pointer = (pointer.0.clamp(0.0, 1.0), pointer.1.clamp(0.0, 1.0));
    crop_uv_aspect(image_size, ratio).map_or_else(
        || resize_free_crop_rect(normalized, handle, pointer),
        |aspect| resize_locked_crop_rect(normalized, handle, pointer, aspect),
    )
}

fn resize_free_crop_rect(
    [left, top, right, bottom]: [f32; 4],
    handle: CropHandle,
    pointer: (f32, f32),
) -> [f32; 4] {
    let max_left = (right - MINIMUM_CROP_SPAN).max(0.0).min(right);
    let min_right = (left + MINIMUM_CROP_SPAN).min(1.0).max(left);
    let max_top = (bottom - MINIMUM_CROP_SPAN).max(0.0).min(bottom);
    let min_bottom = (top + MINIMUM_CROP_SPAN).min(1.0).max(top);
    let next_left = pointer.0.clamp(0.0, max_left);
    let next_right = pointer.0.clamp(min_right, 1.0);
    let next_top = pointer.1.clamp(0.0, max_top);
    let next_bottom = pointer.1.clamp(min_bottom, 1.0);
    match handle {
        CropHandle::TopLeft => [next_left, next_top, right, bottom],
        CropHandle::Top => [left, next_top, right, bottom],
        CropHandle::TopRight => [left, next_top, next_right, bottom],
        CropHandle::Right => [left, top, next_right, bottom],
        CropHandle::BottomRight => [left, top, next_right, next_bottom],
        CropHandle::Bottom => [left, top, right, next_bottom],
        CropHandle::BottomLeft => [next_left, top, right, next_bottom],
        CropHandle::Left => [next_left, top, right, bottom],
    }
}

fn resize_locked_crop_rect(
    rect: [f32; 4],
    handle: CropHandle,
    pointer: (f32, f32),
    aspect: f32,
) -> [f32; 4] {
    match handle {
        CropHandle::TopLeft => {
            locked_corner_crop((rect[2], rect[3]), pointer, (-1.0, -1.0), aspect)
        }
        CropHandle::TopRight => {
            locked_corner_crop((rect[0], rect[3]), pointer, (1.0, -1.0), aspect)
        }
        CropHandle::BottomRight => {
            locked_corner_crop((rect[0], rect[1]), pointer, (1.0, 1.0), aspect)
        }
        CropHandle::BottomLeft => {
            locked_corner_crop((rect[2], rect[1]), pointer, (-1.0, 1.0), aspect)
        }
        CropHandle::Left | CropHandle::Right => {
            locked_horizontal_edge_crop(rect, handle, pointer.0, aspect)
        }
        CropHandle::Top | CropHandle::Bottom => {
            locked_vertical_edge_crop(rect, handle, pointer.1, aspect)
        }
    }
}

fn fit_locked_extent(
    desired_width: f32,
    desired_height: f32,
    maximum_width: f32,
    maximum_height: f32,
    aspect: f32,
) -> (f32, f32) {
    let mut width = desired_width
        .max(desired_height * aspect)
        .max(MINIMUM_CROP_SPAN)
        .max(MINIMUM_CROP_SPAN * aspect);
    let mut height = width / aspect;
    let scale = (maximum_width / width)
        .min(maximum_height / height)
        .clamp(0.0, 1.0);
    width *= scale;
    height *= scale;
    (width, height)
}

fn locked_corner_crop(
    anchor: (f32, f32),
    pointer: (f32, f32),
    direction: (f32, f32),
    aspect: f32,
) -> [f32; 4] {
    let maximum_width = if direction.0 < 0.0 {
        anchor.0
    } else {
        1.0 - anchor.0
    };
    let maximum_height = if direction.1 < 0.0 {
        anchor.1
    } else {
        1.0 - anchor.1
    };
    let (width, height) = fit_locked_extent(
        ((pointer.0 - anchor.0) * direction.0).max(0.0),
        ((pointer.1 - anchor.1) * direction.1).max(0.0),
        maximum_width,
        maximum_height,
        aspect,
    );
    let (left, right) = if direction.0 < 0.0 {
        (anchor.0 - width, anchor.0)
    } else {
        (anchor.0, anchor.0 + width)
    };
    let (top, bottom) = if direction.1 < 0.0 {
        (anchor.1 - height, anchor.1)
    } else {
        (anchor.1, anchor.1 + height)
    };
    [left, top, right, bottom]
}

fn locked_horizontal_edge_crop(
    [left, top, right, bottom]: [f32; 4],
    handle: CropHandle,
    pointer_x: f32,
    aspect: f32,
) -> [f32; 4] {
    let center_y = f32::midpoint(top, bottom);
    let (anchor_x, direction) = if handle == CropHandle::Left {
        (right, -1.0)
    } else {
        (left, 1.0)
    };
    let maximum_width = if direction < 0.0 {
        anchor_x
    } else {
        1.0 - anchor_x
    };
    let maximum_height = 2.0 * center_y.min(1.0 - center_y);
    let (width, height) = fit_locked_extent(
        ((pointer_x - anchor_x) * direction).max(0.0),
        0.0,
        maximum_width,
        maximum_height,
        aspect,
    );
    let (left, right) = if direction < 0.0 {
        (anchor_x - width, anchor_x)
    } else {
        (anchor_x, anchor_x + width)
    };
    [
        left,
        center_y - height * 0.5,
        right,
        center_y + height * 0.5,
    ]
}

fn locked_vertical_edge_crop(
    [left, top, right, bottom]: [f32; 4],
    handle: CropHandle,
    pointer_y: f32,
    aspect: f32,
) -> [f32; 4] {
    let center_x = f32::midpoint(left, right);
    let (anchor_y, direction) = if handle == CropHandle::Top {
        (bottom, -1.0)
    } else {
        (top, 1.0)
    };
    let maximum_width = 2.0 * center_x.min(1.0 - center_x);
    let maximum_height = if direction < 0.0 {
        anchor_y
    } else {
        1.0 - anchor_y
    };
    let (width, height) = fit_locked_extent(
        0.0,
        ((pointer_y - anchor_y) * direction).max(0.0),
        maximum_width,
        maximum_height,
        aspect,
    );
    let (top, bottom) = if direction < 0.0 {
        (anchor_y - height, anchor_y)
    } else {
        (anchor_y, anchor_y + height)
    };
    [center_x - width * 0.5, top, center_x + width * 0.5, bottom]
}

pub(crate) fn adjust_crop_rect(
    rect: [f32; 4],
    image_size: (u32, u32),
    ratio: CropRatio,
    horizontal: f32,
    vertical: f32,
    resize: bool,
) -> [f32; 4] {
    let [left, top, right, bottom] = sanitize_crop_bounds(rect);
    let horizontal = if horizontal.is_finite() {
        horizontal
    } else {
        0.0
    };
    let vertical = if vertical.is_finite() { vertical } else { 0.0 };

    if !resize {
        let exact_width = (right - left).clamp(0.0, 1.0);
        let exact_height = (bottom - top).clamp(0.0, 1.0);
        let next_left = (left + horizontal).clamp(0.0, 1.0 - exact_width);
        let next_top = (top + vertical).clamp(0.0, 1.0 - exact_height);
        return [
            next_left,
            next_top,
            next_left + exact_width,
            next_top + exact_height,
        ];
    }

    let width = (right - left).clamp(MINIMUM_CROP_SPAN, 1.0);
    let height = (bottom - top).clamp(MINIMUM_CROP_SPAN, 1.0);

    let mut next_width = (width + horizontal).clamp(MINIMUM_CROP_SPAN, 1.0);
    let mut next_height = (height + vertical).clamp(MINIMUM_CROP_SPAN, 1.0);
    if let Some(aspect) = crop_uv_aspect(image_size, ratio) {
        if horizontal.abs() >= vertical.abs() {
            next_height = next_width / aspect;
        } else {
            next_width = next_height * aspect;
        }
        if next_width < MINIMUM_CROP_SPAN {
            next_width = MINIMUM_CROP_SPAN;
            next_height = next_width / aspect;
        }
        if next_height < MINIMUM_CROP_SPAN {
            next_height = MINIMUM_CROP_SPAN;
            next_width = next_height * aspect;
        }
        let fit_scale = (1.0 / next_width).min(1.0 / next_height).min(1.0);
        next_width *= fit_scale;
        next_height *= fit_scale;
    }

    let center_x = f32::midpoint(left, right);
    let center_y = f32::midpoint(top, bottom);
    let next_left = (center_x - next_width * 0.5).clamp(0.0, 1.0 - next_width);
    let next_top = (center_y - next_height * 0.5).clamp(0.0, 1.0 - next_height);
    [
        next_left,
        next_top,
        next_left + next_width,
        next_top + next_height,
    ]
}

pub(crate) fn crop_keyboard_delta(
    horizontal: f32,
    vertical: f32,
    uv_matrix: [f32; 4],
    resize: bool,
) -> (f32, f32) {
    if !resize {
        return (
            uv_matrix[0] * horizontal + uv_matrix[2] * vertical,
            uv_matrix[1] * horizontal + uv_matrix[3] * vertical,
        );
    }

    // Resize is centered: right/down always grow and left/up always shrink.
    // Rotation selects the source axis, while flips must not reverse growth.
    if horizontal.abs() > f32::EPSILON {
        if uv_matrix[0].abs() >= uv_matrix[1].abs() {
            (horizontal, 0.0)
        } else {
            (0.0, horizontal)
        }
    } else if uv_matrix[2].abs() >= uv_matrix[3].abs() {
        (vertical, 0.0)
    } else {
        (0.0, vertical)
    }
}
fn nonnegative_floor_u32(value: f64) -> u32 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    if value >= f64::from(u32::MAX) {
        return u32::MAX;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        value.floor() as u32
    }
}

fn nonnegative_ceil_u32(value: f64) -> u32 {
    nonnegative_floor_u32(value.ceil())
}

fn centered_crop_origin(center: f64, extent: u32, bound: u32) -> u32 {
    let maximum = bound.saturating_sub(extent);
    let origin = (center - f64::from(extent) * 0.5)
        .round()
        .clamp(0.0, f64::from(maximum));
    nonnegative_floor_u32(origin)
}

fn pixel_rect_fits_straightened(
    rect: crate::edit::Rect,
    width: u32,
    height: u32,
    cos_t: f64,
    sin_t: f64,
) -> bool {
    if rect.width == 0 || rect.height == 0 {
        return false;
    }
    let Some(right_px) = rect.x.checked_add(rect.width).map(|v| v.saturating_sub(1)) else {
        return false;
    };
    let Some(bottom_px) = rect.y.checked_add(rect.height).map(|v| v.saturating_sub(1)) else {
        return false;
    };
    if right_px >= width || bottom_px >= height {
        return false;
    }
    let center_x = f64::from(width) * 0.5;
    let center_y = f64::from(height) * 0.5;
    let max_x = f64::from(width) - 0.5;
    let max_y = f64::from(height) - 0.5;
    for px in [rect.x, right_px] {
        for py in [rect.y, bottom_px] {
            let dx = (f64::from(px) + 0.5) - center_x;
            let dy = (f64::from(py) + 0.5) - center_y;
            let sx = dx * cos_t + dy * sin_t + center_x - 0.5;
            let sy = -dx * sin_t + dy * cos_t + center_y - 0.5;
            if sx < -0.5 || sx > max_x || sy < -0.5 || sy > max_y {
                return false;
            }
        }
    }
    true
}

fn shrink_straightened_rect_inward(
    rect: crate::edit::Rect,
    width: u32,
    height: u32,
    cos_t: f64,
    sin_t: f64,
) -> Option<crate::edit::Rect> {
    if pixel_rect_fits_straightened(rect, width, height, cos_t, sin_t) {
        return Some(rect);
    }
    let max_inset = rect.width.min(rect.height).saturating_sub(1) / 2;
    if max_inset > 0 {
        let mut lo = 1_u32;
        let mut hi = max_inset;
        let mut best = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let candidate = crate::edit::Rect {
                x: rect.x.saturating_add(mid),
                y: rect.y.saturating_add(mid),
                width: rect.width.saturating_sub(mid.saturating_mul(2)),
                height: rect.height.saturating_sub(mid.saturating_mul(2)),
            };
            if pixel_rect_fits_straightened(candidate, width, height, cos_t, sin_t) {
                best = Some(candidate);
                hi = mid - 1;
            } else if mid == max_inset {
                break;
            } else {
                lo = mid + 1;
            }
        }
        if best.is_some() {
            return best;
        }
    }
    // Thin strip fallback: binary-search trimming along the longer axis.
    let mut trimmed = rect;
    let trim_x = trimmed.width >= trimmed.height;
    let max_trim = if trim_x {
        trimmed.width.saturating_sub(1) / 2
    } else {
        trimmed.height.saturating_sub(1) / 2
    };
    let mut lo = 1_u32;
    let mut hi = max_trim;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = if trim_x {
            crate::edit::Rect {
                x: rect.x.saturating_add(mid),
                y: rect.y,
                width: rect.width.saturating_sub(mid.saturating_mul(2)),
                height: rect.height,
            }
        } else {
            crate::edit::Rect {
                x: rect.x,
                y: rect.y.saturating_add(mid),
                width: rect.width,
                height: rect.height.saturating_sub(mid.saturating_mul(2)),
            }
        };
        if pixel_rect_fits_straightened(candidate, width, height, cos_t, sin_t) {
            trimmed = candidate;
            hi = mid - 1;
        } else {
            lo = mid + 1;
        }
    }
    pixel_rect_fits_straightened(trimmed, width, height, cos_t, sin_t).then_some(trimmed)
}

fn largest_fitting_straightened_rect(
    hi_start: u32,
    width: u32,
    height: u32,
    cos_t: f64,
    sin_t: f64,
    rect_for_step: impl Fn(u32) -> Option<crate::edit::Rect>,
) -> Option<crate::edit::Rect> {
    let mut lo = 1_u32;
    let mut hi = hi_start;
    let mut best = None;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let Some(candidate) = rect_for_step(mid) else {
            hi = mid.saturating_sub(1);
            continue;
        };
        if pixel_rect_fits_straightened(candidate, width, height, cos_t, sin_t) {
            best = Some(candidate);
            lo = mid.saturating_add(1);
        } else if mid == 1 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    best
}

/// Convert a UV crop rect into one bounded pixel rectangle for a straighten
/// angle. Unstraightened angles delegate to [`crop_pixel_rect`]. When rotated,
/// rounding stays inward and all four outer pixel centers must inverse-rotate
/// within the source pixel bounds.
#[must_use]
pub fn crop_pixel_rect_for_straighten(
    rect: [f32; 4],
    width: u32,
    height: u32,
    ratio: CropRatio,
    angle_degrees: f32,
) -> Option<crate::edit::Rect> {
    let clamped = clamp_straighten_degrees(angle_degrees);
    if clamped == 0.0 {
        return crop_pixel_rect(rect, width, height, ratio);
    }
    if width == 0 || height == 0 || rect.iter().any(|coordinate| !coordinate.is_finite()) {
        return None;
    }
    let theta = clamped.to_radians();
    let cos_t = f64::from(theta.cos());
    let sin_t = f64::from(theta.sin());
    let left = f64::from(rect[0].min(rect[2]).clamp(0.0, 1.0));
    let top = f64::from(rect[1].min(rect[3]).clamp(0.0, 1.0));
    let right = f64::from(rect[0].max(rect[2]).clamp(0.0, 1.0));
    let bottom = f64::from(rect[1].max(rect[3]).clamp(0.0, 1.0));
    let selected_width = (right - left) * f64::from(width);
    let selected_height = (bottom - top) * f64::from(height);
    let center_x = f64::midpoint(left, right) * f64::from(width);
    let center_y = f64::midpoint(top, bottom) * f64::from(height);

    if let Some((ratio_width, ratio_height)) = crop_integer_ratio(ratio) {
        let maximum_scale = (width / ratio_width).min(height / ratio_height);
        let desired_scale = (selected_width / f64::from(ratio_width))
            .min(selected_height / f64::from(ratio_height))
            .floor();
        let hi_start = nonnegative_floor_u32(desired_scale).min(maximum_scale);
        if hi_start == 0 {
            return None;
        }
        return largest_fitting_straightened_rect(hi_start, width, height, cos_t, sin_t, |scale| {
            let crop_width = ratio_width.checked_mul(scale)?;
            let crop_height = ratio_height.checked_mul(scale)?;
            Some(crate::edit::Rect {
                x: centered_crop_origin(center_x, crop_width, width),
                y: centered_crop_origin(center_y, crop_height, height),
                width: crop_width,
                height: crop_height,
            })
        });
    }

    if matches!(ratio, CropRatio::Original) {
        let scale = (selected_width / f64::from(width))
            .min(selected_height / f64::from(height))
            .clamp(0.0, 1.0);
        let denom = f64::from(width.max(height));
        let max_long = nonnegative_floor_u32(scale * denom).min(width.max(height));
        if max_long == 0 {
            return None;
        }
        return largest_fitting_straightened_rect(max_long, width, height, cos_t, sin_t, |step| {
            let s = f64::from(step) / denom;
            let crop_width = nonnegative_floor_u32(s * f64::from(width)).min(width);
            let crop_height = nonnegative_floor_u32(s * f64::from(height)).min(height);
            (crop_width != 0 && crop_height != 0).then(|| crate::edit::Rect {
                x: centered_crop_origin(center_x, crop_width, width),
                y: centered_crop_origin(center_y, crop_height, height),
                width: crop_width,
                height: crop_height,
            })
        });
    }

    let x = nonnegative_ceil_u32(left * f64::from(width)).min(width);
    let y = nonnegative_ceil_u32(top * f64::from(height)).min(height);
    let r = nonnegative_floor_u32(right * f64::from(width)).min(width);
    let b = nonnegative_floor_u32(bottom * f64::from(height)).min(height);
    let crop_width = r.saturating_sub(x);
    let crop_height = b.saturating_sub(y);
    if crop_width == 0 || crop_height == 0 {
        return None;
    }
    let candidate = crate::edit::Rect {
        x,
        y,
        width: crop_width,
        height: crop_height,
    };
    shrink_straightened_rect_inward(candidate, width, height, cos_t, sin_t)
}

/// Convert a UV crop rect into one bounded pixel rectangle. Fixed ratios are
/// quantized as whole multiples of their reduced integer components;
/// `CropRatio::Original` quantizes directly against `width / height` around
/// the selection center so coprime dimensions do not snap back to full frame.
#[must_use]
pub fn crop_pixel_rect(
    rect: [f32; 4],
    width: u32,
    height: u32,
    ratio: CropRatio,
) -> Option<crate::edit::Rect> {
    if width == 0 || height == 0 || rect.iter().any(|coordinate| !coordinate.is_finite()) {
        return None;
    }
    let left = f64::from(rect[0].min(rect[2]).clamp(0.0, 1.0));
    let top = f64::from(rect[1].min(rect[3]).clamp(0.0, 1.0));
    let right = f64::from(rect[0].max(rect[2]).clamp(0.0, 1.0));
    let bottom = f64::from(rect[1].max(rect[3]).clamp(0.0, 1.0));

    if matches!(ratio, CropRatio::Original) {
        let selected_width = (right - left) * f64::from(width);
        let selected_height = (bottom - top) * f64::from(height);
        if selected_width <= 0.0 || selected_height <= 0.0 {
            return None;
        }
        let scale = (selected_width / f64::from(width))
            .min(selected_height / f64::from(height))
            .clamp(0.0, 1.0);
        let crop_width = nonnegative_floor_u32((scale * f64::from(width)).round()).clamp(1, width);
        let crop_height =
            nonnegative_floor_u32((scale * f64::from(height)).round()).clamp(1, height);
        let center_x = f64::midpoint(left, right) * f64::from(width);
        let center_y = f64::midpoint(top, bottom) * f64::from(height);
        return Some(crate::edit::Rect {
            x: centered_crop_origin(center_x, crop_width, width),
            y: centered_crop_origin(center_y, crop_height, height),
            width: crop_width,
            height: crop_height,
        });
    }

    let Some((ratio_width, ratio_height)) = crop_integer_ratio(ratio) else {
        let x = nonnegative_floor_u32(left * f64::from(width)).min(width);
        let y = nonnegative_floor_u32(top * f64::from(height)).min(height);
        let right = nonnegative_ceil_u32(right * f64::from(width)).min(width);
        let bottom = nonnegative_ceil_u32(bottom * f64::from(height)).min(height);
        let crop_width = right.saturating_sub(x);
        let crop_height = bottom.saturating_sub(y);
        return (crop_width != 0 && crop_height != 0).then_some(crate::edit::Rect {
            x,
            y,
            width: crop_width,
            height: crop_height,
        });
    };

    let maximum_scale = (width / ratio_width).min(height / ratio_height);
    if maximum_scale == 0 {
        return None;
    }
    let selected_width = (right - left) * f64::from(width);
    let selected_height = (bottom - top) * f64::from(height);
    let desired_scale = (selected_width / f64::from(ratio_width))
        .min(selected_height / f64::from(ratio_height))
        .round()
        .clamp(1.0, f64::from(maximum_scale));
    let scale = nonnegative_floor_u32(desired_scale).clamp(1, maximum_scale);
    let crop_width = ratio_width.checked_mul(scale)?;
    let crop_height = ratio_height.checked_mul(scale)?;
    let center_x = f64::midpoint(left, right) * f64::from(width);
    let center_y = f64::midpoint(top, bottom) * f64::from(height);
    let x = centered_crop_origin(center_x, crop_width, width);
    let y = centered_crop_origin(center_y, crop_height, height);
    Some(crate::edit::Rect {
        x,
        y,
        width: crop_width,
        height: crop_height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rect_close(actual: [f32; 4], expected: [f32; 4]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 1e-5,
                "expected {expected}, got {actual}"
            );
        }
    }

    fn assert_pair_close(actual: (f32, f32), expected: (f32, f32)) {
        assert!((actual.0 - expected.0).abs() < 1e-5);
        assert!((actual.1 - expected.1).abs() < 1e-5);
    }

    #[test]
    fn default_free_crop_has_predictable_ten_percent_margins() {
        assert_rect_close(
            default_crop_rect((400, 200), CropRatio::Free),
            [0.1, 0.1, 0.9, 0.9],
        );
    }

    #[test]
    fn default_square_crop_accounts_for_non_square_pixels_in_uv_space() {
        assert_rect_close(
            default_crop_rect((400, 200), CropRatio::SQUARE),
            [0.3, 0.1, 0.7, 0.9],
        );
    }

    #[test]
    fn all_standard_crop_presets_hold_their_pixel_aspect() {
        let presets = [
            CropRatio::SQUARE,
            CropRatio::THREE_TWO,
            CropRatio::TWO_THREE,
            CropRatio::FOUR_THREE,
            CropRatio::THREE_FOUR,
            CropRatio::FIVE_FOUR,
            CropRatio::FOUR_FIVE,
            CropRatio::FIVE_THREE,
            CropRatio::THREE_FIVE,
            CropRatio::SIXTEEN_NINE,
            CropRatio::NINE_SIXTEEN,
        ];
        for image_size in [(4032, 3024), (3024, 4032), (1001, 667)] {
            for ratio in presets {
                let rect = default_crop_rect(image_size, ratio);
                let pixel_width = (rect[2] - rect[0]) * image_size.0 as f32;
                let pixel_height = (rect[3] - rect[1]) * image_size.1 as f32;
                let expected = crop_pixel_aspect(image_size, ratio).unwrap();
                assert!(
                    (pixel_width / pixel_height - expected).abs() < 1e-4,
                    "{} did not hold for {image_size:?}",
                    ratio.label()
                );
            }
        }
    }

    #[test]
    fn locked_crop_exports_exact_integer_ratios_on_odd_dimensions() {
        let presets = [
            CropRatio::SQUARE,
            CropRatio::THREE_TWO,
            CropRatio::TWO_THREE,
            CropRatio::FOUR_THREE,
            CropRatio::THREE_FOUR,
            CropRatio::FIVE_FOUR,
            CropRatio::FOUR_FIVE,
            CropRatio::FIVE_THREE,
            CropRatio::THREE_FIVE,
            CropRatio::SIXTEEN_NINE,
            CropRatio::NINE_SIXTEEN,
            CropRatio::fixed(7, 11),
        ];
        for image_size in [(101, 101), (1001, 667), (4031, 3023)] {
            for ratio in presets {
                let uv = default_crop_rect(image_size, ratio);
                let pixel = crop_pixel_rect(uv, image_size.0, image_size.1, ratio)
                    .unwrap_or_else(|| panic!("{} did not fit {image_size:?}", ratio.label()));
                let (ratio_width, ratio_height) = crop_integer_ratio(ratio).unwrap();
                assert_eq!(
                    u64::from(pixel.width) * u64::from(ratio_height),
                    u64::from(pixel.height) * u64::from(ratio_width),
                    "{} did not quantize exactly for {image_size:?}",
                    ratio.label()
                );
                assert!(pixel.x + pixel.width <= image_size.0);
                assert!(pixel.y + pixel.height <= image_size.1);
            }
        }

        let rect = default_crop_rect((101, 101), CropRatio::SIXTEEN_NINE);
        let pixel = crop_pixel_rect(rect, 101, 101, CropRatio::SIXTEEN_NINE).unwrap();
        assert_eq!((pixel.width, pixel.height), (80, 45));
    }

    #[test]
    fn crop_pixel_quantization_handles_free_edges_rotation_and_tiny_images() {
        let free = crop_pixel_rect([0.8, 0.8, 1.0, 1.0], 101, 101, CropRatio::Free).unwrap();
        assert_eq!(
            free,
            crate::edit::Rect {
                x: 80,
                y: 80,
                width: 21,
                height: 21
            }
        );

        let source_ratio = crop_ratio_for_source(CropRatio::SIXTEEN_NINE, 1);
        let rect = default_crop_rect((101, 151), source_ratio);
        let rotated = crop_pixel_rect(rect, 101, 151, source_ratio).unwrap();
        assert_eq!(u64::from(rotated.width) * 16, u64::from(rotated.height) * 9);
        assert!(crop_pixel_rect([0.0, 0.0, 1.0, 1.0], 15, 8, CropRatio::SIXTEEN_NINE).is_none());
    }

    #[test]
    fn crop_pixel_quantization_rejects_every_non_finite_coordinate() {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for index in 0..4 {
                let mut rect = [0.1, 0.2, 0.8, 0.9];
                rect[index] = value;
                assert!(crop_pixel_rect(rect, 800, 600, CropRatio::Free).is_none());
                assert!(crop_pixel_rect(rect, 800, 600, CropRatio::SQUARE).is_none());
            }
        }
    }

    #[test]
    fn fixed_crop_ratio_tracks_the_visible_orientation() {
        let image_size = (4_000, 3_000);
        let source_ratio = crop_ratio_for_source(CropRatio::SIXTEEN_NINE, 1);
        assert_eq!(source_ratio, CropRatio::NINE_SIXTEEN);
        let rect = default_crop_rect(image_size, source_ratio);
        let source_width = (rect[2] - rect[0]) * image_size.0 as f32;
        let source_height = (rect[3] - rect[1]) * image_size.1 as f32;
        assert!((source_height / source_width - 16.0 / 9.0).abs() < 1e-4);
        assert_eq!(
            crop_ratio_for_source(CropRatio::Original, 1),
            CropRatio::Original
        );
        assert_eq!(
            crop_ratio_for_source(CropRatio::FOUR_FIVE, 2),
            CropRatio::FOUR_FIVE
        );
    }

    #[test]
    fn original_crop_ratio_does_not_snap_back_on_coprime_dimensions() {
        let pixel =
            crop_pixel_rect([0.25, 0.25, 0.75, 0.75], 4_001, 3_000, CropRatio::Original).unwrap();
        assert!((i64::from(pixel.width) - 2_000).abs() <= 1);
        assert!((i64::from(pixel.height) - 1_500).abs() <= 1);
        assert!(pixel.x + pixel.width <= 4_001);
        assert!(pixel.y + pixel.height <= 3_000);
        assert!(crop_pixel_rect([0.5, 0.5, 0.5, 0.5], 4_001, 3_000, CropRatio::Original).is_none());
    }

    #[test]
    fn straightened_crop_pixel_rect_rounds_inward_and_stays_in_bounds() {
        let (width, height) = (400_u32, 300_u32);
        let angle = 15.0_f32;
        let theta = clamp_straighten_degrees(angle).to_radians();
        let cos_t = f64::from(theta.cos());
        let sin_t = f64::from(theta.sin());
        for ratio in [CropRatio::Free, CropRatio::Original, CropRatio::THREE_TWO] {
            let uv = inscribed_crop_rect((width, height), angle, ratio);
            let rect = crop_pixel_rect_for_straighten(uv, width, height, ratio, angle).unwrap();
            assert!(
                pixel_rect_fits_straightened(rect, width, height, cos_t, sin_t),
                "straightened {ratio:?} rect {rect:?} escaped rotated source bounds"
            );
        }
        // Zero straighten delegates directly to crop_pixel_rect.
        assert_eq!(
            crop_pixel_rect_for_straighten([0.8, 0.8, 1.0, 1.0], 101, 101, CropRatio::Free, 0.02),
            crop_pixel_rect([0.8, 0.8, 1.0, 1.0], 101, 101, CropRatio::Free)
        );
        // Tiny fixed straightened selection does not force scale=1 outside bounds.
        assert!(
            crop_pixel_rect_for_straighten(
                [0.0, 0.0, 0.02, 0.02],
                100,
                100,
                CropRatio::SIXTEEN_NINE,
                25.0
            )
            .is_none()
        );
        // Huge u32::MAX inputs converge in logarithmic time.
        let max_theta = clamp_straighten_degrees(45.0).to_radians();
        let max_cos = f64::from(max_theta.cos());
        let max_sin = f64::from(max_theta.sin());
        for ratio in [CropRatio::Free, CropRatio::Original, CropRatio::SQUARE] {
            let huge = crop_pixel_rect_for_straighten(
                [0.0, 0.0, 1.0, 1.0],
                u32::MAX,
                u32::MAX,
                ratio,
                45.0,
            )
            .unwrap();
            assert!(pixel_rect_fits_straightened(
                huge,
                u32::MAX,
                u32::MAX,
                max_cos,
                max_sin
            ));
        }
        // Thin strips stay valid when trimmed along the longer axis.
        for bottom_uv in [513.0 / 1024.0, 514.0 / 1024.0] {
            let strip = crop_pixel_rect_for_straighten(
                [0.0, 0.5, 1.0, bottom_uv],
                1024,
                1024,
                CropRatio::Free,
                45.0,
            )
            .unwrap();
            assert!(pixel_rect_fits_straightened(
                strip, 1024, 1024, max_cos, max_sin
            ));
        }
    }

    #[test]
    fn original_crop_ratio_tracks_each_image() {
        for image_size in [(4032, 3024), (3024, 4032), (1001, 667)] {
            let rect = default_crop_rect(image_size, CropRatio::Original);
            let pixel_width = (rect[2] - rect[0]) * image_size.0 as f32;
            let pixel_height = (rect[3] - rect[1]) * image_size.1 as f32;
            assert!(
                (pixel_width / pixel_height - image_size.0 as f32 / image_size.1 as f32).abs()
                    < 1e-4
            );
        }
    }

    #[test]
    fn image_dimensions_reduce_to_a_stable_custom_ratio() {
        assert_eq!(reduced_crop_ratio(4032, 3024), Some((4, 3)));
        assert_eq!(reduced_crop_ratio(3024, 4032), Some((3, 4)));
        assert_eq!(reduced_crop_ratio(0, 10), None);
    }

    #[test]
    fn crop_handle_hit_mapping_uses_source_geometry() {
        let rect = [0.2, 0.3, 0.8, 0.9];
        assert_eq!(crop_handle_from_uv(rect, (0.2, 0.3)), CropHandle::TopLeft);
        assert_eq!(crop_handle_from_uv(rect, (0.5, 0.3)), CropHandle::Top);
        assert_eq!(crop_handle_from_uv(rect, (0.8, 0.6)), CropHandle::Right);
        assert_eq!(
            crop_handle_from_uv(rect, (0.2, 0.9)),
            CropHandle::BottomLeft
        );
    }

    #[test]
    fn free_crop_handles_move_only_the_expected_edges() {
        let rect = [0.2, 0.2, 0.8, 0.8];
        assert_rect_close(
            resize_crop_rect_from_pointer(
                rect,
                (400, 300),
                CropRatio::Free,
                CropHandle::TopLeft,
                (0.1, 0.15),
            ),
            [0.1, 0.15, 0.8, 0.8],
        );
        assert_rect_close(
            resize_crop_rect_from_pointer(
                rect,
                (400, 300),
                CropRatio::Free,
                CropHandle::Right,
                (0.9, 0.4),
            ),
            [0.2, 0.2, 0.9, 0.8],
        );
    }

    #[test]
    fn every_locked_crop_handle_preserves_ratio_and_bounds() {
        let handles = [
            CropHandle::TopLeft,
            CropHandle::Top,
            CropHandle::TopRight,
            CropHandle::Right,
            CropHandle::BottomRight,
            CropHandle::Bottom,
            CropHandle::BottomLeft,
            CropHandle::Left,
        ];
        let image_size = (400, 300);
        let ratio = CropRatio::SIXTEEN_NINE;
        let initial = default_crop_rect(image_size, ratio);
        let expected = crop_pixel_aspect(image_size, ratio).unwrap();
        for handle in handles {
            for pointer in [(-0.2, -0.1), (0.15, 0.25), (0.95, 0.85), (1.2, 1.1)] {
                let rect =
                    resize_crop_rect_from_pointer(initial, image_size, ratio, handle, pointer);
                assert!(rect[0] >= -1e-6 && rect[1] >= -1e-6);
                assert!(rect[2] <= 1.0 + 1e-6 && rect[3] <= 1.0 + 1e-6);
                assert!(rect[2] > rect[0] && rect[3] > rect[1]);
                let pixel_width = (rect[2] - rect[0]) * image_size.0 as f32;
                let pixel_height = (rect[3] - rect[1]) * image_size.1 as f32;
                assert!(
                    (pixel_width / pixel_height - expected).abs() < 1e-4,
                    "{handle:?} produced {rect:?}"
                );
            }
        }
    }

    #[test]
    fn keyboard_crop_move_preserves_size_and_clamps_at_image_edge() {
        let moved = adjust_crop_rect(
            [0.1, 0.2, 0.5, 0.6],
            (400, 200),
            CropRatio::Free,
            -0.5,
            0.8,
            false,
        );
        assert_rect_close(moved, [0.0, 0.6, 0.4, 1.0]);
    }

    #[test]
    fn keyboard_crop_resize_preserves_locked_pixel_aspect() {
        let resized = adjust_crop_rect(
            [0.3, 0.1, 0.7, 0.9],
            (400, 200),
            CropRatio::SQUARE,
            0.1,
            0.0,
            true,
        );
        let pixel_width = (resized[2] - resized[0]) * 400.0;
        let pixel_height = (resized[3] - resized[1]) * 200.0;
        assert!((pixel_width / pixel_height - 1.0).abs() < 1e-5);
    }

    #[test]
    fn keyboard_crop_direction_tracks_rotation_and_flip_on_screen() {
        assert_pair_close(
            crop_keyboard_delta(1.0, 0.0, crate::view::uv_transform(1, false, false), false),
            (0.0, -1.0),
        );
        assert_pair_close(
            crop_keyboard_delta(1.0, 0.0, crate::view::uv_transform(0, true, false), false),
            (-1.0, 0.0),
        );
        assert_pair_close(
            crop_keyboard_delta(1.0, 0.0, crate::view::uv_transform(0, true, false), true),
            (1.0, 0.0),
        );
    }

    #[test]
    fn non_finite_crop_inputs_do_not_panic_and_extreme_aspect_move_preserves_ratio() {
        let recovered = fit_crop_rect_to_ratio([f32::NAN; 4], (400, 200), CropRatio::SQUARE);
        assert!(recovered.iter().all(|value| value.is_finite()));

        let adjusted = adjust_crop_rect(
            [f32::NAN, 0.1, 0.5, f32::INFINITY],
            (400, 200),
            CropRatio::Free,
            f32::NAN,
            0.05,
            false,
        );
        assert!(adjusted.iter().all(|value| value.is_finite()));

        // On an extreme 4000x50 image, a 1:1 locked crop has UV width 0.01 (< 0.02).
        // Moving it must preserve its exact width without inflating to MINIMUM_CROP_SPAN.
        let extreme = [0.2, 0.1, 0.21, 0.9];
        let moved = adjust_crop_rect(extreme, (4000, 50), CropRatio::SQUARE, 0.05, 0.0, false);
        assert!(((moved[2] - moved[0]) - 0.01).abs() < 1e-6);

        // Free resize near edge stays within [0.0, 1.0].
        let tiny = [0.0, 0.0, 0.005, 0.005];
        let resized = resize_crop_rect_from_pointer(
            tiny,
            (400, 400),
            CropRatio::Free,
            CropHandle::TopLeft,
            (0.0, 0.0),
        );
        assert!(resized.iter().all(|value| (0.0..=1.0).contains(value)));
        assert!(resized[0] <= resized[2] && resized[1] <= resized[3]);
    }

    #[test]
    fn crop_drag_rect_rejects_zero_area_and_enforces_locked_ratio_on_axis_drags() {
        assert!(crop_drag_rect((1.2, 0.2), (1.5, 0.8), (400, 200), CropRatio::Free).is_none());
        assert!(crop_drag_rect((0.5, 0.5), (0.5, 0.5), (400, 200), CropRatio::SQUARE).is_none());
        assert!(crop_drag_rect((f32::NAN, 0.2), (0.5, 0.5), (400, 200), CropRatio::Free).is_none());

        let horiz = crop_drag_rect((0.2, 0.3), (0.4, 0.3), (400, 200), CropRatio::SQUARE).unwrap();
        let w = (horiz[2] - horiz[0]) * 400.0;
        let h = (horiz[3] - horiz[1]) * 200.0;
        assert!((w - 80.0).abs() < 1e-4);
        assert!((h - 80.0).abs() < 1e-4);

        let vert = crop_drag_rect((0.2, 0.1), (0.2, 0.5), (400, 200), CropRatio::SQUARE).unwrap();
        let vw = (vert[2] - vert[0]) * 400.0;
        let vh = (vert[3] - vert[1]) * 200.0;
        assert!((vw - 80.0).abs() < 1e-4);
        assert!((vh - 80.0).abs() < 1e-4);
    }

    #[test]
    fn locked_aspect_resize_past_opposite_edge_clamps_to_minimum_without_expanding() {
        let initial = [0.25, 0.25, 0.75, 0.75];

        // Dragging Left edge past Right anchor (0.75 -> 0.95) must stay at minimum span.
        let left_past = resize_crop_rect_from_pointer(
            initial,
            (400, 400),
            CropRatio::SQUARE,
            CropHandle::Left,
            (0.95, 0.5),
        );
        assert!((left_past[2] - 0.75).abs() < 1e-6);
        assert!((left_past[2] - left_past[0]) <= 0.05);

        // Dragging Top edge past Bottom anchor (0.75 -> 0.95) must stay at minimum span.
        let top_past = resize_crop_rect_from_pointer(
            initial,
            (400, 400),
            CropRatio::SQUARE,
            CropHandle::Top,
            (0.5, 0.95),
        );
        assert!((top_past[3] - 0.75).abs() < 1e-6);
        assert!((top_past[3] - top_past[1]) <= 0.05);

        // Dragging TopLeft corner past BottomRight anchor ((0.75, 0.75) -> (0.95, 0.95))
        // must clamp to minimum span instead of expanding leftward/upward.
        let corner_past = resize_crop_rect_from_pointer(
            initial,
            (400, 400),
            CropRatio::SQUARE,
            CropHandle::TopLeft,
            (0.95, 0.95),
        );
        assert!((corner_past[2] - 0.75).abs() < 1e-6);
        assert!((corner_past[3] - 0.75).abs() < 1e-6);
        assert!((corner_past[2] - corner_past[0]) <= 0.05);
        assert!((corner_past[3] - corner_past[1]) <= 0.05);
    }

    #[test]
    fn horizon_straighten_inscribed_rect_fits_across_angles_and_ratios() {
        assert_eq!(super::clamp_straighten_degrees(f32::NAN), 0.0);
        assert_eq!(super::clamp_straighten_degrees(0.02), 0.0);
        assert_eq!(super::clamp_straighten_degrees(60.0), 45.0);
        assert_eq!(super::clamp_straighten_degrees(-60.0), -45.0);

        for size in [(1600, 900), (900, 1600), (1000, 1000)] {
            for ratio in [
                CropRatio::Free,
                CropRatio::Original,
                CropRatio::SQUARE,
                CropRatio::SIXTEEN_NINE,
                CropRatio::THREE_FOUR,
            ] {
                for angle in [-45.0_f32, -15.0, -5.0, 5.0, 15.0, 45.0] {
                    let rect = super::inscribed_crop_rect(size, angle, ratio);
                    assert!(rect[2] > rect[0] && rect[3] > rect[1]);
                    assert!(
                        super::crop_rect_fits_straightened(rect, size, angle),
                        "inscribed rect {rect:?} overflowed {size:?} at {angle} deg ({ratio:?})"
                    );
                }
            }
        }

        // Full [0, 1]^2 overflows at 10 deg, so constrain shrinks to inscribed; at 0 deg it stays.
        let full = [0.0, 0.0, 1.0, 1.0];
        assert_rect_close(
            super::constrain_crop_rect_for_straighten(full, (800, 600), 0.0, CropRatio::Free),
            full,
        );
        let constrained =
            super::constrain_crop_rect_for_straighten(full, (800, 600), 10.0, CropRatio::Original);
        assert!(super::crop_rect_fits_straightened(
            constrained,
            (800, 600),
            10.0
        ));
        assert!(constrained[0] > 0.0 && constrained[2] < 1.0);

        // Smooth boundary clamp stops candidate at valid tilted boundary while keeping previous valid.
        let prev = super::inscribed_crop_rect((800, 600), 12.0, CropRatio::SQUARE);
        let moved_past =
            super::clamp_crop_change_to_straighten(prev, full, (800, 600), 12.0, CropRatio::SQUARE);
        assert!(super::crop_rect_fits_straightened(
            moved_past,
            (800, 600),
            12.0
        ));

        // Extreme panorama aspect ratios must never expand outside the rotated frame.
        for size in [(10_000, 10), (10, 10_000)] {
            for angle in [-45.0, -15.0, 15.0, 45.0] {
                let rect = super::inscribed_crop_rect(size, angle, CropRatio::Original);
                assert!(rect[0] >= 0.0 && rect[1] >= 0.0 && rect[2] <= 1.0 && rect[3] <= 1.0);
                assert!(rect[2] > rect[0] && rect[3] > rect[1]);
                assert!(
                    super::crop_rect_fits_straightened(rect, size, angle),
                    "extreme panorama {size:?} at {angle} deg overflowed: {rect:?}"
                );
            }
        }
    }
}

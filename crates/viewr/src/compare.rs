//! Pure policy, state transitions, and linked-zoom geometry for two-up compare.
//!
//! Two-up compare is a transient side-by-side view over the active playlist
//! projection for inspecting near-duplicate photos at linked zoom and pan. It
//! creates no catalog, cache files, or persistent state, and shares the
//! existing 640 MiB cache budget with collage.

use std::path::{Path, PathBuf};

use crate::mosaic::{MAX_CACHE_BYTES, MosaicPage};
use crate::view::{FitLimit, PhysicalViewport, Placement, actual_size_zoom, zoom_after_step};

/// Which side of the two-up compare view is active or targeted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompareSide {
    /// Left pane (GPU slot 0).
    Left,
    /// Right pane (GPU slot 1).
    Right,
}

impl CompareSide {
    /// Both sides in left-to-right display order.
    pub(crate) const BOTH: [Self; 2] = [Self::Left, Self::Right];

    /// Opposite pane.
    #[must_use]
    pub(crate) const fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    /// Renderer slot index backing this pane.
    #[must_use]
    pub(crate) const fn slot(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

/// Where leaving two-up compare should return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CompareReturn {
    /// Return to single-image view.
    SinglePhoto,
    /// Return to the collage group that entered compare.
    Collage(MosaicPage),
}

/// Whether the two compared photos share identical pixel dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AlignmentMode {
    /// Identical dimensions: 100% and all zooms show the exact same pixel region.
    PixelAligned,
    /// Different dimensions: zoom and pan align by relative normalized position.
    Relative,
}

/// Load and memory summary for the two-up compare view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompareLoadState {
    /// One or both compared photos are still decoding or uploading.
    Loading,
    /// Both compared photos are presented.
    Ready,
    /// The 640 MiB cache budget prevented retaining a compared photo.
    MemoryLimited,
    /// GPU texture limits prevented presenting a compared photo.
    DisplayLimited,
    /// One or both compared photos failed to decode.
    Incomplete,
}

/// Two compared catalog entries, active focus side, and exit destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComparePair {
    /// Catalog index shown in the left pane.
    pub(crate) left: usize,
    /// Catalog index shown in the right pane.
    pub(crate) right: usize,
    /// Pane that receives Tab-switched focus, rating keys, stepping, and Trash.
    pub(crate) focused: CompareSide,
    /// View to restore on Escape.
    pub(crate) return_to: CompareReturn,
}

impl ComparePair {
    /// Enter two-up compare around `anchor` within `projection`.
    ///
    /// Requires at least two visible photos. When `anchor` has a following
    /// photo, `anchor` takes the left pane and stays focused; when `anchor` is
    /// the final visible photo, it pairs with its predecessor and stays focused
    /// on the right.
    #[must_use]
    pub(crate) fn enter_from(
        projection: &[usize],
        anchor: usize,
        return_to: CompareReturn,
    ) -> Option<Self> {
        if projection.len() < 2 {
            return None;
        }
        let pos = projection_position(projection, anchor);
        if pos + 1 < projection.len() {
            Some(Self {
                left: projection[pos],
                right: projection[pos + 1],
                focused: CompareSide::Left,
                return_to,
            })
        } else {
            Some(Self {
                left: projection[pos - 1],
                right: projection[pos],
                focused: CompareSide::Right,
                return_to,
            })
        }
    }

    /// Catalog indices in `[left, right]` slot order.
    #[must_use]
    pub(crate) const fn indices(&self) -> [usize; 2] {
        [self.left, self.right]
    }

    /// Catalog index for `side`.
    #[must_use]
    pub(crate) const fn index_for(&self, side: CompareSide) -> usize {
        match side {
            CompareSide::Left => self.left,
            CompareSide::Right => self.right,
        }
    }

    /// Catalog index of the focused pane.
    #[must_use]
    pub(crate) const fn focused_index(&self) -> usize {
        self.index_for(self.focused)
    }

    /// Catalog index of the unfocused pane.
    #[must_use]
    pub(crate) const fn other_index(&self) -> usize {
        self.index_for(self.focused.other())
    }

    /// Focus an explicit side. Returns whether focus changed.
    pub(crate) fn set_focus(&mut self, side: CompareSide) -> bool {
        if self.focused == side {
            false
        } else {
            self.focused = side;
            true
        }
    }

    /// Step the focused pane forward or backward in `projection`.
    ///
    /// Skips the opposite pane's photo when at least three visible photos exist
    /// so both sides remain distinct without wrapping. Returns `true` when the
    /// focused pane moved to a new catalog index.
    pub(crate) fn step_focused(&mut self, projection: &[usize], delta: isize) -> bool {
        if projection.len() < 2 || delta == 0 {
            return false;
        }
        let current = self.focused_index();
        let other = self.other_index();
        let start = projection_position(projection, current);
        let step = delta.signum();
        let mut cursor = start;
        loop {
            let next = if step > 0 {
                cursor.checked_add(1).filter(|idx| *idx < projection.len())
            } else {
                cursor.checked_sub(1)
            };
            let Some(next) = next else {
                return false;
            };
            let candidate = projection[next];
            if candidate != other {
                self.set_focused_index(candidate);
                return candidate != current;
            }
            cursor = next;
        }
    }

    /// Jump the focused pane to the first or last distinct photo in `projection`.
    pub(crate) fn jump_focused(&mut self, projection: &[usize], to_end: bool) -> bool {
        if projection.len() < 2 {
            return false;
        }
        let current = self.focused_index();
        let other = self.other_index();
        let candidate = if to_end {
            projection.iter().rev().copied().find(|idx| *idx != other)
        } else {
            projection.iter().copied().find(|idx| *idx != other)
        };
        let Some(candidate) = candidate else {
            return false;
        };
        if candidate == current {
            return false;
        }
        self.set_focused_index(candidate);
        true
    }

    /// Reconcile the compared pair by remapping previously displayed paths to
    /// their current catalog indices before falling back to nearest neighbors.
    ///
    /// Keeps both panes bound to the exact photos on screen across folder
    /// insertions, deletions, and Trash removals. Returns `false` when fewer
    /// than two visible photos remain and compare mode should exit.
    pub(crate) fn reconcile_paths(
        &mut self,
        previous_paths: [Option<&Path>; 2],
        files: &[PathBuf],
        projection: &[usize],
    ) -> bool {
        if projection.len() < 2 {
            return false;
        }
        let find_path = |path: &Path| {
            files
                .iter()
                .position(|candidate| candidate.as_path() == path)
                .or_else(|| {
                    files
                        .iter()
                        .position(|candidate| crate::fs::catalog_paths_match(candidate, path))
                })
        };
        let remapped_left = previous_paths[0]
            .and_then(find_path)
            .filter(|index| projection.binary_search(index).is_ok());
        let remapped_right = previous_paths[1]
            .and_then(find_path)
            .filter(|index| projection.binary_search(index).is_ok());
        match (remapped_left, remapped_right) {
            (Some(left), Some(right)) if left != right => {
                self.left = left;
                self.right = right;
                true
            }
            (Some(left), _) => {
                self.left = left;
                let pos = projection_position(projection, left);
                self.right = distinct_neighbor(projection, pos);
                // Focus stays on the same slot. A rating that drops the
                // focused photo from the filter refills that slot with the
                // next candidate, and the next rating key must hit that
                // candidate rather than the anchor that remained.
                true
            }
            (None, Some(right)) => {
                self.right = right;
                let pos = projection_position(projection, right);
                self.left = distinct_neighbor(projection, pos);
                true
            }
            (None, None) => {
                let pos = projection_position(projection, self.focused_index());
                if pos + 1 < projection.len() {
                    self.left = projection[pos];
                    self.right = projection[pos + 1];
                    self.focused = CompareSide::Left;
                } else {
                    self.left = projection[pos - 1];
                    self.right = projection[pos];
                    self.focused = CompareSide::Right;
                }
                true
            }
        }
    }

    const fn set_focused_index(&mut self, index: usize) {
        match self.focused {
            CompareSide::Left => self.left = index,
            CompareSide::Right => self.right = index,
        }
    }
}

/// Choose the catalog index to present when fewer than two matching photos
/// remain and two-up compare must exit.
///
/// Prefers a remaining photo that was already displayed in compare (focused
/// side first, then opposite side) before falling back to the first visible
/// entry. Returns `None` when no matching photos remain.
#[must_use]
pub(crate) fn exit_target_after_shortfall(
    previous_paths: [Option<&Path>; 2],
    files: &[PathBuf],
    projection: &[usize],
    focused: CompareSide,
) -> Option<usize> {
    if projection.is_empty() {
        return None;
    }
    let find_visible = |path: &Path| {
        files
            .iter()
            .position(|candidate| candidate.as_path() == path)
            .or_else(|| {
                files
                    .iter()
                    .position(|candidate| crate::fs::catalog_paths_match(candidate, path))
            })
            .filter(|index| projection.binary_search(index).is_ok())
    };
    previous_paths[focused.slot()]
        .and_then(find_visible)
        .or_else(|| previous_paths[focused.other().slot()].and_then(find_visible))
        .or_else(|| projection.first().copied())
}

/// Linked zoom and pan camera shared by both compare panes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CompareCamera {
    /// Multiplier relative to Fit (`1.0` equals Fit).
    pub(crate) zoom: f32,
    /// When true, resize keeps both images fitted to their panes.
    pub(crate) is_fit: bool,
    /// Shared normalized image center `[0.0..=1.0, 0.0..=1.0]`.
    pub(crate) focus: [f32; 2],
}

impl Default for CompareCamera {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            is_fit: true,
            focus: [0.5, 0.5],
        }
    }
}

impl CompareCamera {
    /// Reset both panes to Fit, centered.
    pub(crate) const fn reset_fit(&mut self) {
        self.zoom = 1.0;
        self.is_fit = true;
        self.focus = [0.5, 0.5];
    }

    /// Set linked zoom to 100% (actual size) for the reference fit scale.
    pub(crate) fn set_actual_size(&mut self, reference_fit_scale: f32) {
        if !reference_fit_scale.is_finite() || reference_fit_scale <= 0.0 {
            return;
        }
        self.zoom = actual_size_zoom(reference_fit_scale);
        self.is_fit = false;
    }

    /// Toggle between Fit and 100% (actual size), preserving pan center when zooming in.
    pub(crate) fn toggle_fit_or_actual(&mut self, reference_fit_scale: f32) {
        if self.is_fit {
            self.set_actual_size(reference_fit_scale);
        } else {
            self.reset_fit();
        }
    }

    /// Multiply linked zoom by `factor`, keeping the shared normalized focus fixed.
    pub(crate) fn step_zoom(&mut self, factor: f32, reference_fit_scale: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let fit = if reference_fit_scale.is_finite() && reference_fit_scale > 0.0 {
            reference_fit_scale
        } else {
            1.0
        };
        let current = if self.is_fit { 1.0 } else { self.zoom };
        self.zoom = zoom_after_step(current, factor, fit);
        self.is_fit = false;
    }

    /// Zoom around a physical pointer point inside one pane, preserving the
    /// normalized image coordinate under that pointer in both panes.
    pub(crate) fn zoom_at_pane_point(
        &mut self,
        factor: f32,
        pane: PhysicalViewport,
        image_size: (u32, u32),
        fit_limit: FitLimit,
        pointer_phys: (f32, f32),
    ) {
        if !pointer_phys.0.is_finite() || !pointer_phys.1.is_finite() {
            return;
        }
        let fit_scale = pane_fit_scale(pane, image_size, fit_limit);
        if fit_scale <= 0.0 || !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let old_zoom = if self.is_fit { 1.0 } else { self.zoom };
        let new_zoom = zoom_after_step(old_zoom, factor, fit_scale);
        if (new_zoom - old_zoom).abs() < f32::EPSILON {
            return;
        }
        let old_scale = fit_scale * old_zoom;
        let new_scale = fit_scale * new_zoom;
        let img_w = image_size.0 as f32;
        let img_h = image_size.1 as f32;
        let center_x = pane.x as f32 + pane.width as f32 * 0.5;
        let center_y = pane.y as f32 + pane.height as f32 * 0.5;
        let rel_x = pointer_phys.0 - center_x;
        let rel_y = pointer_phys.1 - center_y;

        // Normalized image coordinate currently under the pointer.
        let u = self.focus[0] + rel_x / (img_w * old_scale);
        let v = self.focus[1] + rel_y / (img_h * old_scale);

        // Shift focus so (u, v) remains under the pointer at new_scale.
        self.focus = [
            (u - rel_x / (img_w * new_scale)).clamp(0.0, 1.0),
            (v - rel_y / (img_h * new_scale)).clamp(0.0, 1.0),
        ];
        self.zoom = new_zoom;
        self.is_fit = false;
    }

    /// Pan both panes by a physical drag delta measured in one pane.
    pub(crate) fn pan_by_physical_delta(
        &mut self,
        delta_x: f32,
        delta_y: f32,
        pane: PhysicalViewport,
        image_size: (u32, u32),
        fit_limit: FitLimit,
    ) {
        if !delta_x.is_finite() || !delta_y.is_finite() {
            return;
        }
        let fit_scale = pane_fit_scale(pane, image_size, fit_limit);
        if fit_scale <= 0.0 {
            return;
        }
        let pixel_scale = fit_scale * if self.is_fit { 1.0 } else { self.zoom };
        let displayed_w = image_size.0 as f32 * pixel_scale;
        let displayed_h = image_size.1 as f32 * pixel_scale;
        if displayed_w <= 0.0 || displayed_h <= 0.0 {
            return;
        }
        self.focus = [
            (self.focus[0] - delta_x / displayed_w).clamp(0.0, 1.0),
            (self.focus[1] - delta_y / displayed_h).clamp(0.0, 1.0),
        ];
        self.is_fit = false;
    }

    /// Effective zoom percentage for the reference fit scale (`100` = actual size).
    #[must_use]
    #[allow(
        clippy::cast_sign_loss,
        reason = "effective zoom percentage is clamped to positive values before rounding"
    )]
    pub(crate) fn zoom_percent(self, reference_fit_scale: f32) -> u32 {
        if !reference_fit_scale.is_finite() || reference_fit_scale <= 0.0 {
            return 100;
        }
        let zoom = if self.is_fit { 1.0 } else { self.zoom };
        // The zoom limit is relative to Fit, which can enlarge small images.
        (reference_fit_scale * zoom * 100.0).round().max(1.0) as u32
    }
}

/// Split an image-safe viewport into two equal-width side-by-side panes.
///
/// Any 1-pixel odd remainder is absorbed into the center divider so left and
/// right panes have identical dimensions, keeping same-dimension photos
/// bit-for-bit pixel-aligned at every zoom level.
#[must_use]
pub(crate) fn split_panes(
    viewport: PhysicalViewport,
    min_gap: u32,
) -> Option<[PhysicalViewport; 2]> {
    if viewport.height == 0 || viewport.width <= min_gap.saturating_add(1) {
        return None;
    }
    let pane_width = (viewport.width - min_gap) / 2;
    if pane_width == 0 {
        return None;
    }
    let actual_gap = viewport.width - pane_width * 2;
    let left = PhysicalViewport {
        x: viewport.x,
        y: viewport.y,
        width: pane_width,
        height: viewport.height,
    };
    let right = PhysicalViewport {
        x: viewport
            .x
            .saturating_add(pane_width)
            .saturating_add(actual_gap),
        y: viewport.y,
        width: pane_width,
        height: viewport.height,
    };
    Some([left, right])
}

/// Physical display pixels per source pixel when fitting `image_size` in `pane`.
#[must_use]
pub(crate) fn pane_fit_scale(
    pane: PhysicalViewport,
    image_size: (u32, u32),
    limit: FitLimit,
) -> f32 {
    if pane.width == 0 || pane.height == 0 || image_size.0 == 0 || image_size.1 == 0 {
        return 0.0;
    }
    let raw =
        (pane.width as f32 / image_size.0 as f32).min(pane.height as f32 / image_size.1 as f32);
    match limit {
        FitLimit::Fill => raw,
        FitLimit::ActualSize => raw.min(1.0),
    }
}

/// Compute the full-target GPU placement for one compare pane.
///
/// The renderer clips each draw to `pane`, so zoomed images never bleed across
/// the center divider into the opposite pane.
#[must_use]
pub(crate) fn pane_placement(
    target: (u32, u32),
    pane: PhysicalViewport,
    image_size: (u32, u32),
    camera: CompareCamera,
    fit_limit: FitLimit,
) -> Placement {
    let (vw, vh) = (target.0 as f32, target.1 as f32);
    let fit_scale = pane_fit_scale(pane, image_size, fit_limit);
    if vw <= 0.0 || vh <= 0.0 || fit_scale <= 0.0 {
        return Placement {
            scale: [0.0, 0.0],
            offset: [0.0, 0.0],
            uv_matrix: [1.0, 0.0, 0.0, 1.0],
            crop_rect: [0.0, 0.0, 0.0, 0.0],
            inspect_params: [0.0, 0.0, 0.0, 0.0],
        };
    }
    let pixel_scale = fit_scale * if camera.is_fit { 1.0 } else { camera.zoom };
    let displayed_w = image_size.0 as f32 * pixel_scale;
    let displayed_h = image_size.1 as f32 * pixel_scale;

    let center_x = pane.x as f32 + pane.width as f32 * 0.5;
    let center_y = pane.y as f32 + pane.height as f32 * 0.5;
    let image_center_x = center_x + (0.5 - camera.focus[0]) * displayed_w;
    let image_center_y = center_y + (0.5 - camera.focus[1]) * displayed_h;

    Placement {
        scale: [displayed_w / vw, displayed_h / vh],
        offset: [
            image_center_x / vw * 2.0 - 1.0,
            1.0 - image_center_y / vh * 2.0,
        ],
        uv_matrix: [1.0, 0.0, 0.0, 1.0],
        crop_rect: [0.0, 0.0, 0.0, 0.0],
        inspect_params: [0.0, 0.0, 0.0, 0.0],
    }
}

/// Whether both loaded images share exact pixel dimensions.
#[must_use]
pub(crate) const fn alignment_mode(
    left_size: Option<(u32, u32)>,
    right_size: Option<(u32, u32)>,
) -> AlignmentMode {
    match (left_size, right_size) {
        (Some(left), Some(right)) if left.0 != right.0 || left.1 != right.1 => {
            AlignmentMode::Relative
        }
        _ => AlignmentMode::PixelAligned,
    }
}

/// Which compare pane contains physical cursor coordinate `pointer_phys`.
#[must_use]
pub(crate) fn hit_test_pane(
    panes: [PhysicalViewport; 2],
    pointer_phys: (f32, f32),
) -> Option<CompareSide> {
    if !pointer_phys.0.is_finite() || !pointer_phys.1.is_finite() {
        return None;
    }
    for side in CompareSide::BOTH {
        let pane = panes[side.slot()];
        let x0 = pane.x as f32;
        let y0 = pane.y as f32;
        let x1 = pane.x.saturating_add(pane.width) as f32;
        let y1 = pane.y.saturating_add(pane.height) as f32;
        if pointer_phys.0 >= x0
            && pointer_phys.0 < x1
            && pointer_phys.1 >= y0
            && pointer_phys.1 < y1
        {
            return Some(side);
        }
    }
    None
}

/// A close pair of presses straddling the divider is two focus changes.
pub(crate) fn pane_press(
    panes: [PhysicalViewport; 2],
    previous: Option<(f64, f64)>,
    current: (f64, f64),
) -> Option<(CompareSide, bool)> {
    let hit = |(x, y): (f64, f64)| hit_test_pane(panes, (x as f32, y as f32));
    let side = hit(current)?;
    let double = previous.is_some_and(|start| {
        hit(start) == Some(side) && crate::edit_state::within_click_distance(start, current)
    });
    Some((side, double))
}

/// Ignore click jitter until a drag starts, then include the entire first
/// movement so a slow drag and one large motion pan by the same amount.
pub(crate) fn drag_delta(
    pending_click: Option<(f64, f64)>,
    previous: (f64, f64),
    current: (f64, f64),
) -> Option<(f64, f64)> {
    if pending_click.is_some_and(|start| crate::edit_state::within_click_distance(start, current)) {
        return None;
    }
    let origin = pending_click.unwrap_or(previous);
    Some((current.0 - origin.0, current.1 - origin.1))
}

/// Remaining byte budget for non-presented compare slots inside the 640 MiB cap.
#[must_use]
pub(crate) const fn compare_neighbor_budget(current_bytes: usize) -> usize {
    MAX_CACHE_BYTES.saturating_sub(current_bytes)
}

/// Resolve the focused compare pane's catalog path, if valid.
#[must_use]
pub(crate) fn focused_catalog_path<'a>(
    pair: &ComparePair,
    files: &'a [PathBuf],
) -> Option<&'a Path> {
    files.get(pair.focused_index()).map(PathBuf::as_path)
}

/// Resolve a fail-closed source witness for a presented compare pane.
///
/// Requires that `target` is currently uploaded in its compare pane before any
/// destructive or rating write can use `current` or `prefetch`.
#[must_use]
pub(crate) fn compare_verified_source<'a, T>(
    target: Option<&Path>,
    uploaded: Option<&Path>,
    presented: Option<&Path>,
    current: Option<&'a T>,
    prefetch: Option<&'a T>,
) -> Option<&'a T> {
    let target = target?;
    if uploaded != Some(target) {
        return None;
    }
    if presented == Some(target) {
        current
    } else {
        prefetch
    }
}

fn projection_position(projection: &[usize], current: usize) -> usize {
    projection
        .binary_search(&current)
        .unwrap_or_else(|insertion| insertion.min(projection.len().saturating_sub(1)))
}

fn distinct_neighbor(projection: &[usize], pos: usize) -> usize {
    if pos + 1 < projection.len() {
        projection[pos + 1]
    } else {
        projection[pos - 1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport(width: u32, height: u32) -> PhysicalViewport {
        PhysicalViewport {
            x: 0,
            y: 40,
            width,
            height,
        }
    }

    #[test]
    fn enter_requires_at_least_two_visible_photos_and_pairs_cleanly() {
        assert!(ComparePair::enter_from(&[], 0, CompareReturn::SinglePhoto).is_none());
        assert!(ComparePair::enter_from(&[3], 3, CompareReturn::SinglePhoto).is_none());

        let first = ComparePair::enter_from(&[2, 5, 9], 2, CompareReturn::SinglePhoto)
            .expect("pair from first");
        assert_eq!(first.left, 2);
        assert_eq!(first.right, 5);
        assert_eq!(first.focused, CompareSide::Left);

        let last = ComparePair::enter_from(&[2, 5, 9], 9, CompareReturn::SinglePhoto)
            .expect("pair from last");
        assert_eq!(last.left, 5);
        assert_eq!(last.right, 9);
        assert_eq!(last.focused, CompareSide::Right);
        assert_eq!(last.focused_index(), 9);
        assert_eq!(last.other_index(), 5);
    }

    #[test]
    fn focus_stepping_and_jumping_keep_panes_distinct() {
        let projection = [0, 1, 2, 3];
        let mut pair =
            ComparePair::enter_from(&projection, 0, CompareReturn::SinglePhoto).expect("pair");
        assert_eq!(pair.indices(), [0, 1]);

        // Stepping Left forward skips Right (1) and lands on 2.
        assert!(pair.step_focused(&projection, 1));
        assert_eq!(pair.indices(), [2, 1]);
        assert!(pair.step_focused(&projection, 1));
        assert_eq!(pair.indices(), [3, 1]);
        assert!(!pair.step_focused(&projection, 1));

        // Tab moves focus to Right (1); stepping back reaches 0.
        assert!(pair.set_focus(pair.focused.other()));
        assert_eq!(pair.focused, CompareSide::Right);
        assert!(!pair.set_focus(CompareSide::Right));
        assert!(pair.step_focused(&projection, -1));
        assert_eq!(pair.indices(), [3, 0]);

        // End jumps Right to 2 (skipping Left=3).
        assert!(pair.jump_focused(&projection, true));
        assert_eq!(pair.indices(), [3, 2]);
        assert!(!pair.jump_focused(&projection, true));

        // Home jumps Right to 0.
        assert!(pair.jump_focused(&projection, false));
        assert_eq!(pair.indices(), [3, 0]);
        assert!(pair.set_focus(CompareSide::Left));
        assert_eq!(pair.focused, CompareSide::Left);
    }

    #[test]
    fn reconcile_paths_tracks_shifted_indices_and_exits_below_two() {
        let a = PathBuf::from("a.jpg");
        let b = PathBuf::from("b.jpg");
        let c = PathBuf::from("c.jpg");
        let d = PathBuf::from("d.jpg");
        let mut pair =
            ComparePair::enter_from(&[0, 1, 2], 1, CompareReturn::SinglePhoto).expect("pair");
        assert_eq!(pair.indices(), [1, 2]); // b.jpg and c.jpg

        // Inserting d.jpg at index 0 shifts b.jpg -> 2 and c.jpg -> 3.
        let shifted = [d.clone(), a.clone(), b.clone(), c.clone()];
        assert!(pair.reconcile_paths(
            [Some(b.as_path()), Some(c.as_path())],
            &shifted,
            &[0, 1, 2, 3],
        ));
        assert_eq!(pair.indices(), [2, 3]);

        // Removing c.jpg keeps b.jpg at index 1 and replaces right with a distinct neighbor.
        let after_remove = [d.clone(), b.clone(), a.clone()];
        assert!(pair.reconcile_paths(
            [Some(b.as_path()), Some(c.as_path())],
            &after_remove,
            &[0, 1, 2],
        ));
        assert_eq!(pair.left, 1);
        assert_eq!(pair.right, 2);

        // Removing Left while keeping Right preserves Right at its shifted index.
        let keep_right = [a.clone(), d.clone()];
        assert!(
            pair.reconcile_paths([Some(b.as_path()), Some(a.as_path())], &keep_right, &[0, 1],)
        );
        assert_eq!(pair.right, 0);
        assert_eq!(pair.left, 1);

        // Removing both re-pairs within remaining projection; < 2 exits compare.
        assert!(
            pair.reconcile_paths([Some(b.as_path()), Some(c.as_path())], &keep_right, &[0, 1],)
        );
        assert_eq!(pair.indices(), [0, 1]);
        assert!(!pair.reconcile_paths(
            [Some(a.as_path()), Some(d.as_path())],
            std::slice::from_ref(&a),
            &[0],
        ));
    }

    #[test]
    fn reconcile_paths_keeps_the_decision_slot_focused_when_its_photo_leaves() {
        let a = PathBuf::from("a.jpg");
        let b = PathBuf::from("b.jpg");
        let c = PathBuf::from("c.jpg");
        let projection = [0, 1, 2];

        // The focused left photo leaves the filter. The left slot is refilled
        // with the next candidate and stays focused.
        let mut focused_left =
            ComparePair::enter_from(&projection, 0, CompareReturn::SinglePhoto).expect("pair");
        assert_eq!(focused_left.focused, CompareSide::Left);
        let without_left = [b.clone(), c.clone()];
        assert!(focused_left.reconcile_paths(
            [Some(a.as_path()), Some(b.as_path())],
            &without_left,
            &[0, 1],
        ));
        assert_eq!(focused_left.focused, CompareSide::Left);
        assert_eq!(without_left[focused_left.focused_index()], c);
        assert_eq!(without_left[focused_left.right], b);

        // The focused right photo leaves. The right slot is refilled and stays
        // focused. The left anchor remains unfocused.
        let mut focused_right =
            ComparePair::enter_from(&projection, 2, CompareReturn::SinglePhoto).expect("pair");
        assert_eq!(focused_right.focused, CompareSide::Right);
        let without_right = [a.clone(), b.clone()];
        assert!(focused_right.reconcile_paths(
            [Some(b.as_path()), Some(c.as_path())],
            &without_right,
            &[0, 1],
        ));
        assert_eq!(focused_right.focused, CompareSide::Right);
        assert_eq!(without_right[focused_right.focused_index()], a);
        assert_eq!(without_right[focused_right.left], b);
    }

    #[test]
    fn split_panes_produces_equal_widths_even_for_odd_viewports() {
        assert!(split_panes(viewport(2, 100), 2).is_none());
        assert!(split_panes(viewport(100, 0), 2).is_none());

        let [left, right] = split_panes(viewport(1001, 600), 2).expect("odd viewport panes");
        assert_eq!(left.width, right.width);
        assert_eq!(left.height, right.height);
        assert_eq!(left.width, 499);
        assert_eq!(right.x - (left.x + left.width), 3);

        assert_eq!(
            hit_test_pane([left, right], (10.0, 50.0)),
            Some(CompareSide::Left)
        );
        assert_eq!(
            hit_test_pane([left, right], (500.0, 50.0)),
            None,
            "divider gap belongs to neither pane"
        );
        assert_eq!(
            hit_test_pane([left, right], (600.0, 50.0)),
            Some(CompareSide::Right)
        );
        assert_eq!(hit_test_pane([left, right], (f32::NAN, 50.0)), None);
    }

    #[test]
    fn identical_dimensions_stay_pixel_aligned_at_100_percent_and_after_pan() {
        let [left, right] = split_panes(viewport(1200, 800), 4).expect("panes");
        let target = (1200, 840);
        let img = (4000, 3000);
        let fit_scale = pane_fit_scale(left, img, FitLimit::Fill);
        assert_eq!(fit_scale, pane_fit_scale(right, img, FitLimit::Fill));
        assert_eq!(
            alignment_mode(Some(img), Some(img)),
            AlignmentMode::PixelAligned
        );

        let mut camera = CompareCamera::default();
        camera.set_actual_size(fit_scale);
        assert_eq!(camera.zoom_percent(fit_scale), 100);

        camera.pan_by_physical_delta(-120.0, 80.0, left, img, FitLimit::Fill);
        let p_left = pane_placement(target, left, img, camera, FitLimit::Fill);
        let p_right = pane_placement(target, right, img, camera, FitLimit::Fill);

        // Identical displayed pixel scale (exact 1:1 source-to-display).
        assert!((p_left.scale[0] * target.0 as f32 - img.0 as f32).abs() < 1e-3);
        assert!((p_left.scale[1] * target.1 as f32 - img.1 as f32).abs() < 1e-3);
        assert_eq!(p_left.scale, p_right.scale);

        // Identical pixel offset relative to each pane's center.
        let left_cx = f32::midpoint(p_left.offset[0], 1.0) * target.0 as f32;
        let right_cx = f32::midpoint(p_right.offset[0], 1.0) * target.0 as f32;
        let left_rel_x = left_cx - (left.x as f32 + left.width as f32 * 0.5);
        let right_rel_x = right_cx - (right.x as f32 + right.width as f32 * 0.5);
        assert!((left_rel_x - right_rel_x).abs() < 1e-3);
        assert!((p_left.offset[1] - p_right.offset[1]).abs() < 1e-5);
    }

    #[test]
    fn different_dimensions_report_relative_alignment_and_share_normalized_focus() {
        let [left, right] = split_panes(viewport(1200, 800), 4).expect("panes");
        let target = (1200, 840);
        let img_a = (4000, 3000);
        let img_b = (2000, 1500);
        assert_eq!(
            alignment_mode(Some(img_a), Some(img_b)),
            AlignmentMode::Relative
        );

        let mut camera = CompareCamera::default();
        let fit_a = pane_fit_scale(left, img_a, FitLimit::Fill);
        camera.step_zoom(2.0, fit_a);
        camera.focus = [0.25, 0.75];

        let p_left = pane_placement(target, left, img_a, camera, FitLimit::Fill);
        let p_right = pane_placement(target, right, img_b, camera, FitLimit::Fill);
        // Same aspect ratio -> same displayed size in their respective panes at 2x Fit.
        assert!((p_left.scale[0] - p_right.scale[0]).abs() < 1e-4);
        assert!((p_left.offset[1] - p_right.offset[1]).abs() < 1e-4);
    }

    #[test]
    fn switching_to_a_larger_photo_never_turns_zoom_out_into_zoom_in() {
        let pane = viewport(1024, 1024);
        let tiny_fit = pane_fit_scale(pane, (16, 16), FitLimit::Fill);
        let large = (4096, 4096);
        let large_fit = pane_fit_scale(pane, large, FitLimit::Fill);
        let mut camera = CompareCamera::default();
        camera.set_actual_size(tiny_fit);
        let original = camera;

        // Tab changes the reference pane without changing linked zoom.
        camera.step_zoom(1.0 / 1.15, large_fit);
        assert_eq!(camera, original);
        camera.zoom_at_pane_point(0.5, pane, large, FitLimit::Fill, (100.0, 200.0));
        assert_eq!(camera, original);
        camera.step_zoom(1.15, large_fit);
        assert!((camera.zoom / original.zoom - 1.15).abs() < 1e-6);
    }

    #[test]
    fn compare_zoom_status_reports_pixel_scale_above_64_times_actual_size() {
        let fit = pane_fit_scale(viewport(1024, 1024), (8, 8), FitLimit::Fill);
        let mut camera = CompareCamera::default();
        assert_eq!(camera.zoom_percent(fit), 12_800);
        camera.step_zoom(2.0, fit);
        assert_eq!(camera.zoom_percent(fit), 25_600);
    }

    #[test]
    fn nearby_clicks_must_share_a_pane_to_toggle_zoom() {
        let panes = split_panes(viewport(203, 100), 3).unwrap();
        let left = Some((99.0, 60.0));
        assert_eq!(
            pane_press(panes, left, (98.0, 61.0)),
            Some((CompareSide::Left, true))
        );
        assert_eq!(pane_press(panes, left, (101.0, 60.0)), None);
        assert_eq!(
            pane_press(panes, left, (103.0, 60.0)),
            Some((CompareSide::Right, false))
        );
        assert_eq!(
            pane_press(panes, None, (99.0, 60.0)),
            Some((CompareSide::Left, false))
        );
    }

    #[test]
    fn click_jitter_preserves_fit_and_drag_keeps_the_first_few_pixels() {
        let start = (100.0, 50.0);
        let near = (103.0, 54.0);
        let far = (106.0, 54.0);
        assert_eq!(drag_delta(Some(start), start, near), None);
        assert_eq!(drag_delta(Some(start), near, far), Some((6.0, 4.0)));
        assert_eq!(drag_delta(None, far, near), Some((-3.0, 0.0)));
    }

    #[test]
    fn pointer_anchored_zoom_preserves_image_point_under_cursor() {
        let [left, _right] = split_panes(viewport(1200, 800), 4).expect("panes");
        let img = (2400, 1600);
        let pointer = (left.x as f32 + 120.0, left.y as f32 + 200.0);
        let fit = pane_fit_scale(left, img, FitLimit::Fill);

        let mut camera = CompareCamera::default();
        let center_x = left.x as f32 + left.width as f32 * 0.5;
        let center_y = left.y as f32 + left.height as f32 * 0.5;
        let u_before = camera.focus[0] + (pointer.0 - center_x) / (img.0 as f32 * fit);
        let v_before = camera.focus[1] + (pointer.1 - center_y) / (img.1 as f32 * fit);

        camera.zoom_at_pane_point(2.5, left, img, FitLimit::Fill, pointer);
        let new_scale = fit * camera.zoom;
        let u_after = camera.focus[0] + (pointer.0 - center_x) / (img.0 as f32 * new_scale);
        let v_after = camera.focus[1] + (pointer.1 - center_y) / (img.1 as f32 * new_scale);

        assert!((u_before - u_after).abs() < 1e-4);
        assert!((v_before - v_after).abs() < 1e-4);

        // Non-finite pointer coordinates must not poison focus with NaN.
        let saved_focus = camera.focus;
        let saved_zoom = camera.zoom;
        camera.zoom_at_pane_point(2.0, left, img, FitLimit::Fill, (f32::NAN, 100.0));
        assert_eq!(camera.focus, saved_focus);
        assert_eq!(camera.zoom, saved_zoom);

        // Tiny image enlarged past 20x under FitLimit::Fill still reaches exact 100%.
        let tiny_fit = pane_fit_scale(left, (16, 16), FitLimit::Fill);
        assert!(tiny_fit > 20.0);
        let mut tiny_cam = CompareCamera::default();
        tiny_cam.set_actual_size(tiny_fit);
        assert_eq!(tiny_cam.zoom_percent(tiny_fit), 100);

        camera.toggle_fit_or_actual(fit);
        assert!(camera.is_fit);
        assert_eq!(camera.focus, [0.5, 0.5]);
        camera.toggle_fit_or_actual(fit);
        assert!(!camera.is_fit);
        assert_eq!(camera.zoom_percent(fit), 100);
    }

    #[test]
    fn compare_budget_stays_within_640_mib_and_witness_fails_closed() {
        // Two 24 MP images (96 MiB each) easily fit full-resolution in 640 MiB.
        let one_24mp_bytes = 6000 * 4000 * 4;
        let remaining_bytes = compare_neighbor_budget(one_24mp_bytes);
        assert!(remaining_bytes >= one_24mp_bytes);
        assert_eq!(remaining_bytes + one_24mp_bytes, MAX_CACHE_BYTES);

        // Exhausted budget saturates cleanly to 0 without underflow.
        assert_eq!(compare_neighbor_budget(MAX_CACHE_BYTES + 1024), 0);

        let left_path = PathBuf::from("a.jpg");
        let right_path = PathBuf::from("b.jpg");
        let pair = ComparePair::enter_from(&[0, 1], 0, CompareReturn::SinglePhoto).expect("pair");
        assert_eq!(
            focused_catalog_path(&pair, &[left_path.clone(), right_path.clone()]),
            Some(left_path.as_path())
        );

        // Unloaded pane fails closed.
        assert_eq!(
            compare_verified_source(
                Some(right_path.as_path()),
                None,
                Some(left_path.as_path()),
                Some(&"current"),
                Some(&"prefetch"),
            ),
            None
        );
        // Uploaded current pane returns current witness; uploaded neighbor returns prefetch witness.
        assert_eq!(
            compare_verified_source(
                Some(left_path.as_path()),
                Some(left_path.as_path()),
                Some(left_path.as_path()),
                Some(&"current"),
                Some(&"prefetch"),
            ),
            Some(&"current")
        );
        assert_eq!(
            compare_verified_source(
                Some(right_path.as_path()),
                Some(right_path.as_path()),
                Some(left_path.as_path()),
                Some(&"current"),
                Some(&"prefetch"),
            ),
            Some(&"prefetch")
        );
    }

    #[test]
    fn exit_target_after_shortfall_selects_remaining_visible_compare_photo() {
        let files = vec![
            PathBuf::from("a.jpg"),
            PathBuf::from("b.jpg"),
            PathBuf::from("c.jpg"),
        ];
        // Focused left photo (b.jpg) was rated out of Unrated; right photo (c.jpg) remains.
        assert_eq!(
            exit_target_after_shortfall(
                [Some(files[1].as_path()), Some(files[2].as_path())],
                &files,
                &[2],
                CompareSide::Left,
            ),
            Some(2)
        );
        // Focused side stays visible while opposite photo left the projection.
        assert_eq!(
            exit_target_after_shortfall(
                [Some(files[1].as_path()), Some(files[2].as_path())],
                &files,
                &[1],
                CompareSide::Left,
            ),
            Some(1)
        );
        // Neither previously displayed pane matches; fall back to first visible photo.
        assert_eq!(
            exit_target_after_shortfall(
                [Some(files[0].as_path()), Some(files[1].as_path())],
                &files,
                &[2],
                CompareSide::Right,
            ),
            Some(2)
        );
        // No visible photos remain -> None.
        assert_eq!(
            exit_target_after_shortfall(
                [Some(files[0].as_path()), Some(files[1].as_path())],
                &files,
                &[],
                CompareSide::Left,
            ),
            None
        );
    }
}

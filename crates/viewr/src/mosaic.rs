//! Pure policy and geometry for the full-image mosaic.
//!
//! The mosaic is a transient view over the active playlist projection. It does
//! not create thumbnails, a catalog, or any durable state. The event loop owns
//! decoded-image admission and the GPU owns the corresponding full-image
//! textures.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::decode::DecodedImage;
use crate::error::Error;
use crate::view::PhysicalViewport;

/// Maximum number of complete photos admitted to one collage group.
pub(crate) const MAX_IMAGES: usize = 12;
/// Collage densities on Up, from the first group through the proven 12-photo page.
pub(crate) const COLLAGE_LEVELS: [usize; 3] = [4, 9, MAX_IMAGES];
/// Page size used when the collage opens from a single photo.
pub(crate) const ENTRY_PAGE_SIZE: usize = COLLAGE_LEVELS[0];

/// Next denser page size, if this level is not already the largest.
#[must_use]
pub(crate) fn denser_page_size(page_size: usize) -> Option<usize> {
    COLLAGE_LEVELS.into_iter().find(|level| *level > page_size)
}

/// Next sparser page size. `None` means Down should open the focused photo.
#[must_use]
pub(crate) fn sparser_page_size(page_size: usize) -> Option<usize> {
    COLLAGE_LEVELS
        .into_iter()
        .rev()
        .find(|level| *level < page_size)
}

/// What Up or Down does to an open collage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CollageStep {
    /// Replace the group with this page, keeping the focused photo visible.
    Show(MosaicPage),
    /// Down from the sparsest level opens the focused photo.
    OpenFocused,
    /// Up on the densest level stays put.
    Stay,
}

/// Step one density level. The focused catalog index stays selected.
#[must_use]
pub(crate) fn step_density(projection: &[usize], page: &MosaicPage, denser: bool) -> CollageStep {
    let Some(focused) = page.indices.get(page.focused).copied() else {
        return CollageStep::Stay;
    };
    let next_size = if denser {
        denser_page_size(page.page_size)
    } else {
        sparser_page_size(page.page_size)
    };
    match next_size {
        Some(size) => MosaicPage::around(projection, focused, size)
            .map_or(CollageStep::Stay, CollageStep::Show),
        None if denser => CollageStep::Stay,
        None => CollageStep::OpenFocused,
    }
}
fn projection_position(projection: &[usize], current: usize) -> usize {
    projection
        .binary_search(&current)
        .unwrap_or_else(|insertion| insertion.min(projection.len().saturating_sub(1)))
}

/// Aligned group start, or the last full window when that group is a short tail.
fn filled_start(len: usize, position: usize, page_size: usize) -> usize {
    if len <= page_size {
        return 0;
    }
    let aligned = position / page_size * page_size;
    let count = aligned.saturating_add(page_size).min(len) - aligned;
    if count >= page_size {
        aligned
    } else {
        len - page_size
    }
}

/// Bound the current full decode and all transient collage display images.
pub(crate) const MAX_CACHE_BYTES: usize = 640 * 1024 * 1024;
/// A collage tile needs display detail, not a second full-resolution decode.
const MAX_DISPLAY_PIXELS: u64 = 4 * 1024 * 1024;
const MAX_DISPLAY_EDGE: u32 = 4096;

/// Largest display image each remaining slot may retain while all slots fit.
#[must_use]
pub(crate) fn display_pixel_budget(current_bytes: usize, remaining_slots: usize) -> u64 {
    if remaining_slots == 0 {
        return MAX_DISPLAY_PIXELS;
    }
    let bytes_per_slot = MAX_CACHE_BYTES
        .saturating_sub(current_bytes)
        .checked_div(remaining_slots)
        .unwrap_or(0);
    u64::try_from(bytes_per_slot / 4)
        .unwrap_or(u64::MAX)
        .clamp(1, MAX_DISPLAY_PIXELS)
}

/// Preserve the complete frame at a bounded display resolution off the UI thread.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "convenience wrapper used by unit tests; production uses prepare_display_image_for_limits"
    )
)]
pub(crate) fn prepare_display_image(
    image: Arc<DecodedImage>,
    max_pixels: u64,
    is_cancelled: impl Fn() -> bool,
) -> Result<Option<Arc<DecodedImage>>, Error> {
    prepare_display_image_for_limits(image, MAX_DISPLAY_EDGE, max_pixels, is_cancelled)
}

/// Preserve the complete frame off the UI thread while honoring both the collage
/// tile ceiling and the active GPU adapter's texture/pixel limits.
pub(crate) fn prepare_display_image_for_limits(
    image: Arc<DecodedImage>,
    max_edge: u32,
    max_pixels: u64,
    is_cancelled: impl Fn() -> bool,
) -> Result<Option<Arc<DecodedImage>>, Error> {
    if is_cancelled() {
        return Ok(None);
    }
    let effective_edge = MAX_DISPLAY_EDGE.min(max_edge.max(1));
    let effective_pixels = max_pixels.clamp(1, MAX_DISPLAY_PIXELS);
    let Some(spec) = crate::gpu_image::preview_spec(
        (image.width, image.height),
        effective_edge,
        effective_pixels,
    ) else {
        return Ok(Some(image));
    };
    Ok(
        crate::gpu_image::prepare_image_preview(&image, spec, is_cancelled)?
            .map(|preview| Arc::new(preview.into_decoded_image(image.color_profile))),
    )
}

/// One page in the active playlist projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MosaicPage {
    /// Projection offset of the first image in this page.
    pub(crate) start: usize,
    /// Canonical catalog indices, in projection order.
    pub(crate) indices: Vec<usize>,
    /// Focused slot within `indices`.
    pub(crate) focused: usize,
    /// Group stride for this density. The last group may contain fewer photos.
    pub(crate) page_size: usize,
}

impl MosaicPage {
    /// Build the page containing `current`, or the closest page when the current
    /// image is outside the active rating projection.
    #[must_use]
    pub(crate) fn containing(
        projection: &[usize],
        current: usize,
        page_size: usize,
    ) -> Option<Self> {
        if projection.is_empty() || page_size == 0 {
            return None;
        }
        let position = projection_position(projection, current);
        let start = position / page_size * page_size;
        Self::at(projection, start, page_size, position)
    }

    /// Build a density page around `current`. A full aligned group stays put.
    /// A short tail slides back so the level still fills when earlier photos
    /// exist. Paging from an aligned group keeps the short final partition.
    #[must_use]
    pub(crate) fn around(projection: &[usize], current: usize, page_size: usize) -> Option<Self> {
        if projection.is_empty() || page_size == 0 {
            return None;
        }
        let position = projection_position(projection, current);
        let start = filled_start(projection.len(), position, page_size);
        let aligned = position / page_size * page_size;
        if start == aligned {
            return Self::containing(projection, current, page_size);
        }
        Self::window(projection, start, page_size, position)
    }

    /// Build a page at a projection offset and focus the closest requested
    /// projection position.
    #[must_use]
    pub(crate) fn at(
        projection: &[usize],
        requested_start: usize,
        page_size: usize,
        requested_focus: usize,
    ) -> Option<Self> {
        if projection.is_empty() || page_size == 0 {
            return None;
        }
        let last_start = projection.len().saturating_sub(1) / page_size * page_size;
        let start = requested_start.min(last_start) / page_size * page_size;
        let end = start.saturating_add(page_size).min(projection.len());
        let focused_position = requested_focus.clamp(start, end.saturating_sub(1));
        Some(Self {
            start,
            indices: projection[start..end].to_vec(),
            focused: focused_position.saturating_sub(start),
            page_size,
        })
    }

    /// Build the requested window without snapping it back onto a partition.
    #[must_use]
    fn window(
        projection: &[usize],
        requested_start: usize,
        page_size: usize,
        requested_focus: usize,
    ) -> Option<Self> {
        if projection.is_empty() || page_size == 0 {
            return None;
        }
        let max_start = projection
            .len()
            .saturating_sub(page_size.min(projection.len()));
        let start = requested_start.min(max_start);
        let end = start.saturating_add(page_size).min(projection.len());
        let focused_position = requested_focus.clamp(start, end.saturating_sub(1));
        Some(Self {
            start,
            indices: projection[start..end].to_vec(),
            focused: focused_position.saturating_sub(start),
            page_size,
        })
    }

    /// Move to the adjacent page without wrapping.
    #[must_use]
    pub(crate) fn adjacent(&self, projection: &[usize], delta: isize) -> Option<Self> {
        let next_start = match delta.cmp(&0) {
            std::cmp::Ordering::Less => self.start.saturating_sub(self.page_size),
            std::cmp::Ordering::Greater => self.start.saturating_add(self.page_size),
            std::cmp::Ordering::Equal => self.start,
        };
        if next_start == self.start && delta != 0 {
            return None;
        }
        let next = if self.start.is_multiple_of(self.page_size) {
            Self::at(projection, next_start, self.page_size, next_start)?
        } else {
            let max_start = projection.len().saturating_sub(self.page_size);
            let start = next_start.min(max_start);
            if start == self.start {
                return None;
            }
            Self::window(projection, start, self.page_size, start)?
        };
        (next.start != self.start).then_some(next)
    }

    /// Move keyboard focus through the collage order without wrapping.
    pub(crate) fn move_focus(&mut self, direction: FocusDirection) {
        if self.indices.is_empty() {
            self.focused = 0;
            return;
        }
        self.focused = match direction {
            FocusDirection::Previous => self.focused.saturating_sub(1),
            FocusDirection::Next => self
                .focused
                .saturating_add(1)
                .min(self.indices.len().saturating_sub(1)),
            FocusDirection::First => 0,
            FocusDirection::Last => self.indices.len().saturating_sub(1),
        };
    }
}

/// Keyboard focus movement within one mosaic page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusDirection {
    Previous,
    Next,
    First,
    Last,
}

/// Catalog path of the focused collage slot, if that slot still exists.
#[must_use]
pub(crate) fn focused_catalog_path<'a>(
    page: &MosaicPage,
    files: &'a [PathBuf],
) -> Option<&'a Path> {
    page.indices
        .get(page.focused)
        .and_then(|index| files.get(*index))
        .map(PathBuf::as_path)
}

/// Retained source a collage deletion may use.
///
/// The session current handle is valid only when the focused photo is the
/// presented source. A neighbor must already have a prefetch handle. A
/// still-loading focused tile is not a candidate.
#[must_use]
pub(crate) fn collage_removal_source<'a, T>(
    focused: Option<&Path>,
    presented: Option<&Path>,
    current: Option<&'a T>,
    prefetch: Option<&'a T>,
) -> Option<&'a T> {
    let focused = focused?;
    if presented == Some(focused) {
        current
    } else {
        prefetch
    }
}

/// Collage keeps the group on screen after a removal. Session decode of the
/// successor waits until the user leaves or opens a photo.
#[must_use]
pub(crate) const fn removal_presents_successor(mosaic_active: bool) -> bool {
    !mosaic_active
}

/// Dense, aspect-ratio-preserving collage geometry for one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MosaicGrid {
    pub(crate) rows: usize,
    pub(crate) cells: Vec<PhysicalViewport>,
}

/// Pack complete photos into justified rows using their actual aspect ratios.
///
/// Every settled row fills the available width when its resulting height fits
/// the viewport. Row breaks minimize both unused vertical space and abrupt row
/// height changes. A pathological group that cannot fit even as one row is
/// uniformly reduced and centered instead of cropping or distorting a photo.
#[must_use]
pub(crate) fn dense_collage(
    viewport: PhysicalViewport,
    image_sizes: &[(u32, u32)],
    requested_gap: u32,
) -> MosaicGrid {
    let pixel_capacity = usize::try_from(u64::from(viewport.width) * u64::from(viewport.height))
        .unwrap_or(usize::MAX);
    let count = image_sizes.len().min(MAX_IMAGES).min(pixel_capacity);
    if count == 0 {
        return MosaicGrid {
            rows: 0,
            cells: Vec::new(),
        };
    }
    let gap = bounded_gap(viewport, count, requested_gap);
    let aspects = image_sizes[..count]
        .iter()
        .map(|&(width, height)| {
            if width == 0 || height == 0 {
                1.0
            } else {
                f64::from(width) / f64::from(height)
            }
        })
        .collect::<Vec<_>>();
    let row_ends = best_row_ends(viewport, &aspects, gap);
    let rows = row_ends.len();
    let available_image_height = viewport
        .height
        .saturating_sub(gap.saturating_mul(rows.saturating_sub(1) as u32));
    let mut start = 0;
    let natural_heights = row_ends
        .iter()
        .map(|&end| {
            let height = justified_row_height(viewport.width, &aspects[start..end], gap);
            start = end;
            height
        })
        .collect::<Vec<_>>();
    let natural_total = natural_heights.iter().sum::<f64>();
    let scale = if natural_total > f64::from(available_image_height) && natural_total > 0.0 {
        f64::from(available_image_height) / natural_total
    } else {
        1.0
    };
    let quantized_image_height =
        rounded_positive_u32(natural_total * scale, available_image_height.max(1));
    let row_heights = proportional_lengths(&natural_heights, quantized_image_height);
    let collage_height = row_heights
        .iter()
        .copied()
        .sum::<u32>()
        .saturating_add(gap.saturating_mul(rows.saturating_sub(1) as u32));
    let mut y = viewport
        .y
        .saturating_add(viewport.height.saturating_sub(collage_height) / 2);
    let mut cells = Vec::with_capacity(count);
    start = 0;
    for ((end, natural_height), height) in
        row_ends.into_iter().zip(natural_heights).zip(row_heights)
    {
        let row_aspects = &aspects[start..end];
        let natural_width = viewport
            .width
            .saturating_sub(gap.saturating_mul(row_aspects.len().saturating_sub(1) as u32));
        let width_scale = if natural_height > 0.0 {
            f64::from(height) / natural_height
        } else {
            1.0
        };
        let image_width =
            rounded_positive_u32(f64::from(natural_width) * width_scale, natural_width);
        let widths = proportional_lengths(row_aspects, image_width);
        let row_width = widths
            .iter()
            .copied()
            .sum::<u32>()
            .saturating_add(gap.saturating_mul(widths.len().saturating_sub(1) as u32));
        let mut x = viewport
            .x
            .saturating_add(viewport.width.saturating_sub(row_width) / 2);
        for width in widths {
            cells.push(PhysicalViewport {
                x,
                y,
                width,
                height,
            });
            x = x.saturating_add(width).saturating_add(gap);
        }
        y = y.saturating_add(height).saturating_add(gap);
        start = end;
    }
    MosaicGrid { rows, cells }
}

fn best_row_ends(viewport: PhysicalViewport, aspects: &[f64], gap: u32) -> Vec<usize> {
    let mut best = None::<(f64, Vec<usize>)>;
    let max_columns = usize::try_from(viewport.width).unwrap_or(usize::MAX).max(1);
    let min_rows = aspects.len().div_ceil(max_columns);
    let max_rows = aspects.len().min(
        usize::try_from(viewport.height)
            .unwrap_or(usize::MAX)
            .max(1),
    );
    for rows in min_rows..=max_rows {
        let available_height = viewport
            .height
            .saturating_sub(gap.saturating_mul(rows.saturating_sub(1) as u32));
        let target_height = f64::from(available_height.max(1)) / rows as f64;
        let Some((variance, ends)) =
            partition_rows(aspects, rows, viewport.width, gap, target_height)
        else {
            continue;
        };
        let mut start = 0;
        let total_height = ends
            .iter()
            .map(|&end| {
                let height = justified_row_height(viewport.width, &aspects[start..end], gap);
                start = end;
                height
            })
            .sum::<f64>()
            + f64::from(gap.saturating_mul(rows.saturating_sub(1) as u32));
        let fill_error =
            (total_height - f64::from(viewport.height)) / f64::from(viewport.height.max(1));
        let overflow_weight = if fill_error > 0.0 { 4.0 } else { 2.0 };
        let score = variance / rows as f64 + fill_error * fill_error * overflow_weight;
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score < *best_score)
        {
            best = Some((score, ends));
        }
    }
    best.map_or_else(|| vec![aspects.len()], |(_, ends)| ends)
}

fn partition_rows(
    aspects: &[f64],
    rows: usize,
    width: u32,
    gap: u32,
    target_height: f64,
) -> Option<(f64, Vec<usize>)> {
    let count = aspects.len();
    let mut cost = vec![vec![f64::INFINITY; count + 1]; rows + 1];
    let mut previous = vec![vec![usize::MAX; count + 1]; rows + 1];
    cost[0][0] = 0.0;
    for row in 1..=rows {
        for end in row..=count.saturating_sub(rows - row) {
            for start in (row - 1)..end {
                if !cost[row - 1][start].is_finite() {
                    continue;
                }
                if end - start > usize::try_from(width).unwrap_or(usize::MAX) {
                    continue;
                }
                let height = justified_row_height(width, &aspects[start..end], gap);
                let delta = (height - target_height) / target_height.max(1.0);
                let candidate = cost[row - 1][start] + delta * delta;
                if candidate < cost[row][end] {
                    cost[row][end] = candidate;
                    previous[row][end] = start;
                }
            }
        }
    }
    if !cost[rows][count].is_finite() {
        return None;
    }
    let mut ends = vec![0; rows];
    let mut end = count;
    for row in (1..=rows).rev() {
        ends[row - 1] = end;
        end = previous[row][end];
    }
    Some((cost[rows][count], ends))
}

fn justified_row_height(width: u32, aspects: &[f64], gap: u32) -> f64 {
    let available = width
        .saturating_sub(gap.saturating_mul(aspects.len().saturating_sub(1) as u32))
        .max(1);
    f64::from(available) / aspects.iter().sum::<f64>().max(f64::EPSILON)
}

fn proportional_lengths(weights: &[f64], total: u32) -> Vec<u32> {
    if weights.is_empty() {
        return Vec::new();
    }
    if total < weights.len() as u32 {
        return vec![1; weights.len()];
    }
    let mut remaining_total = total;
    let mut remaining_weight = weights.iter().sum::<f64>();
    let mut lengths = Vec::with_capacity(weights.len());
    for (index, weight) in weights.iter().enumerate() {
        let remaining_items = weights.len() - index;
        let length = if remaining_items == 1 {
            remaining_total
        } else {
            let reserved = remaining_items.saturating_sub(1) as u32;
            rounded_positive_u32(
                f64::from(remaining_total) * *weight / remaining_weight.max(f64::EPSILON),
                remaining_total.saturating_sub(reserved),
            )
        };
        lengths.push(length);
        remaining_total = remaining_total.saturating_sub(length);
        remaining_weight -= *weight;
    }
    lengths
}

fn rounded_positive_u32(value: f64, upper: u32) -> u32 {
    // Geometry values are finite, positive, and explicitly bounded before this
    // final physical-pixel quantization.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        value.round().clamp(1.0, f64::from(upper.max(1))) as u32
    }
}

fn bounded_gap(viewport: PhysicalViewport, count: usize, requested: u32) -> u32 {
    if count <= 1 {
        return requested.min(viewport.width).min(viewport.height);
    }
    let separators = count.saturating_sub(1) as u32;
    requested
        .min(viewport.width.saturating_sub(count as u32) / separators.max(1))
        .min(viewport.height.saturating_sub(count as u32) / separators.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::WorkingColorEncoding;
    use crate::decode::ColorProfileStatus;
    use crate::prefetch::PrefetchCache;

    fn large_photo() -> Arc<DecodedImage> {
        Arc::new(DecodedImage {
            rgba: [180, 90, 30, 255].repeat(600 * 400),
            width: 600,
            height: 400,
            color_profile: ColorProfileStatus::TaggedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        })
    }

    #[test]
    fn twelve_complete_display_images_fit_where_full_decodes_do_not() {
        let full = large_photo();
        let per_photo_pixels = 10_000;
        let cache_bytes = 12 * per_photo_pixels * 4;
        assert!(full.rgba.len() > cache_bytes);
        let mut cache = PrefetchCache::with_limits(MAX_IMAGES, cache_bytes);
        for slot in 0..MAX_IMAGES {
            let displayed =
                prepare_display_image(Arc::clone(&full), per_photo_pixels as u64, || false)
                    .unwrap()
                    .unwrap();
            assert!(
                u64::from(displayed.width) * u64::from(displayed.height) <= per_photo_pixels as u64
            );
            assert!((f64::from(displayed.width) / f64::from(displayed.height) - 1.5).abs() < 0.01);
            assert_eq!(displayed.color_profile, full.color_profile);
            assert_eq!(&displayed.rgba[..4], &[180, 90, 30, 255]);
            assert!(cache.insert_if_fits(PathBuf::from(format!("{slot}.png")), displayed));
        }
        assert_eq!(cache.len(), MAX_IMAGES);
        assert_eq!((full.width, full.height), (600, 400));
        assert!(
            prepare_display_image(full, per_photo_pixels as u64, || true)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn collage_budget_reserves_room_for_every_slot_after_the_largest_current_decode() {
        let current_bytes = usize::try_from(viewr_protocol::MAX_RGBA_BYTES).unwrap();
        let pixels = display_pixel_budget(current_bytes, MAX_IMAGES - 1);
        assert!(pixels > 0);
        assert!(pixels <= MAX_DISPLAY_PIXELS);
        assert!(
            current_bytes + (MAX_IMAGES - 1) * usize::try_from(pixels).unwrap() * 4
                <= MAX_CACHE_BYTES
        );
    }

    fn projection() -> Vec<usize> {
        (0..30).map(|index| index * 2).collect()
    }

    #[test]
    fn page_contains_current_and_respects_filtered_projection() {
        let first = MosaicPage::containing(&projection(), 6, MAX_IMAGES).unwrap();
        assert_eq!(first.start, 0);
        assert_eq!(first.indices.len(), MAX_IMAGES);
        assert_eq!(first.indices.first(), Some(&0));
        assert_eq!(first.indices.last(), Some(&22));
        assert_eq!(first.focused, 3);

        let last = MosaicPage::containing(&projection(), 58, MAX_IMAGES).unwrap();
        assert_eq!(last.start, 24);
        assert_eq!(last.indices, [48, 50, 52, 54, 56, 58]);
        assert_eq!(last.focused, 5);
    }

    #[test]
    fn current_outside_filter_uses_the_closest_projected_photo() {
        let page = MosaicPage::containing(&projection(), 7, MAX_IMAGES).unwrap();
        assert_eq!(page.focused, 4);
        assert_eq!(page.indices[page.focused], 8);
        assert!(MosaicPage::containing(&[], 0, MAX_IMAGES).is_none());
        assert!(MosaicPage::containing(&projection(), 0, 0).is_none());
    }

    #[test]
    fn collage_removal_uses_the_focused_ready_source() {
        let files = [PathBuf::from("a.png"), PathBuf::from("b.png")];
        let page = MosaicPage {
            start: 0,
            indices: vec![0, 1],
            focused: 1,
            page_size: ENTRY_PAGE_SIZE,
        };
        let focused = focused_catalog_path(&page, &files).unwrap();
        assert_eq!(focused, Path::new("b.png"));
        assert_eq!(
            collage_removal_source(
                Some(focused),
                Some(Path::new("a.png")),
                Some(&"current"),
                Some(&"prefetch"),
            ),
            Some(&"prefetch")
        );
        assert_eq!(
            collage_removal_source(
                Some(Path::new("a.png")),
                Some(Path::new("a.png")),
                Some(&"current"),
                Some(&"prefetch"),
            ),
            Some(&"current")
        );
        assert_eq!(
            collage_removal_source(
                Some(Path::new("b.png")),
                Some(Path::new("a.png")),
                Some(&1),
                None,
            ),
            None
        );
        assert!(!removal_presents_successor(true));
        assert!(removal_presents_successor(false));
    }

    #[test]
    fn page_navigation_is_bounded_and_focus_follows_collage_order() {
        let first = MosaicPage::containing(&projection(), 0, MAX_IMAGES).unwrap();
        assert!(first.adjacent(&projection(), -1).is_none());
        let middle = first.adjacent(&projection(), 1).unwrap();
        assert_eq!(
            middle.indices,
            [24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44, 46]
        );
        let mut last = middle.adjacent(&projection(), 1).unwrap();
        assert_eq!(last.indices, [48, 50, 52, 54, 56, 58]);
        assert!(last.adjacent(&projection(), 1).is_none());
        last.move_focus(FocusDirection::Last);
        assert_eq!(last.focused, 5);
        last.move_focus(FocusDirection::First);
        last.move_focus(FocusDirection::Previous);
        assert_eq!(last.focused, 0);
        last.move_focus(FocusDirection::Next);
        assert_eq!(last.focused, 1);
    }

    #[test]
    fn density_steps_from_four_to_nine_to_twelve_and_back() {
        let projection: Vec<usize> = (0..30).collect();
        let four = MosaicPage::containing(&projection, 10, ENTRY_PAGE_SIZE).unwrap();
        assert_eq!(four.page_size, 4);
        assert_eq!(four.indices, [8, 9, 10, 11]);
        assert_eq!(four.indices[four.focused], 10);
        let next_group = four.adjacent(&projection, 1).unwrap();
        assert_eq!(next_group.start, 12);
        assert_eq!(next_group.page_size, 4);

        let CollageStep::Show(nine) = step_density(&projection, &four, true) else {
            panic!("second Up must show nine");
        };
        assert_eq!(nine.page_size, 9);
        assert_eq!(nine.indices.len(), 9);
        assert_eq!(nine.indices[nine.focused], 10);

        let CollageStep::Show(twelve) = step_density(&projection, &nine, true) else {
            panic!("third Up must show twelve");
        };
        assert_eq!(twelve.page_size, MAX_IMAGES);
        assert_eq!(twelve.indices.len(), MAX_IMAGES);
        assert_eq!(twelve.indices[twelve.focused], 10);
        assert_eq!(step_density(&projection, &twelve, true), CollageStep::Stay);

        let CollageStep::Show(back_to_nine) = step_density(&projection, &twelve, false) else {
            panic!("Down must return to nine");
        };
        assert_eq!(back_to_nine.page_size, 9);
        assert_eq!(back_to_nine.indices[back_to_nine.focused], 10);
        let CollageStep::Show(back_to_four) = step_density(&projection, &back_to_nine, false)
        else {
            panic!("Down must return to four");
        };
        assert_eq!(back_to_four.page_size, 4);
        assert_eq!(back_to_four.indices[back_to_four.focused], 10);
        assert_eq!(
            step_density(&projection, &back_to_four, false),
            CollageStep::OpenFocused
        );

        // The last two photos of a 26-photo folder sit in a short 12-photo
        // partition. Density still fills each level from the photos before them.
        let tail: Vec<usize> = (0..26).collect();
        let four = MosaicPage::around(&tail, 25, 4).unwrap();
        assert_eq!(four.indices, [22, 23, 24, 25]);
        assert_eq!(four.indices[four.focused], 25);
        let CollageStep::Show(nine) = step_density(&tail, &four, true) else {
            panic!("Up near the end must fill nine");
        };
        assert_eq!(nine.indices.len(), 9);
        assert_eq!(nine.indices[nine.focused], 25);
        let CollageStep::Show(twelve) = step_density(&tail, &nine, true) else {
            panic!("Up near the end must fill twelve");
        };
        assert_eq!(twelve.indices.len(), MAX_IMAGES);
        assert_eq!(twelve.indices[twelve.focused], 25);
        assert!(twelve.adjacent(&tail, 1).is_none());
        let previous = twelve.adjacent(&tail, -1).unwrap();
        assert_eq!(previous.indices.len(), MAX_IMAGES);
        assert_ne!(previous.start, twelve.start);
    }

    #[test]
    fn twelve_landscape_photos_fill_the_screen_in_justified_rows() {
        let sizes = vec![(4, 3); 12];
        let collage = dense_collage(
            PhysicalViewport {
                x: 0,
                y: 0,
                width: 1600,
                height: 900,
            },
            &sizes,
            6,
        );
        assert_eq!(collage.rows, 3);
        assert_eq!(collage.cells.len(), 12);
        let top = collage.cells.iter().map(|cell| cell.y).min().unwrap();
        let bottom = collage
            .cells
            .iter()
            .map(|cell| cell.y + cell.height)
            .max()
            .unwrap();
        assert!(top <= 8, "unexpected top margin: {top}");
        assert!(bottom >= 892, "unexpected bottom margin: {bottom}");
    }

    #[test]
    fn source_aspects_define_tiles_without_equal_cell_letterboxing() {
        let sizes = [(3, 4), (16, 9), (1, 1), (4, 3), (9, 16), (2, 1)];
        let collage = dense_collage(
            PhysicalViewport {
                x: 10,
                y: 20,
                width: 1400,
                height: 800,
            },
            &sizes,
            5,
        );
        assert_eq!(collage.cells.len(), sizes.len());
        for (cell, &(width, height)) in collage.cells.iter().zip(&sizes) {
            let actual = f64::from(cell.width) / f64::from(cell.height);
            let expected = f64::from(width) / f64::from(height);
            assert!(
                (actual - expected).abs() < 0.02,
                "{width}:{height} photo received {actual:.3} tile"
            );
        }
        assert_ne!(collage.cells[0].width, collage.cells[1].width);
        assert_ne!(collage.cells[0].height, collage.cells[4].height);
    }

    #[test]
    fn collage_accepts_twelve_photos_and_tiny_views_stay_safe() {
        let sizes = vec![(3, 4); MAX_IMAGES + 4];
        let full = dense_collage(
            PhysicalViewport {
                x: 0,
                y: 0,
                width: 1200,
                height: 800,
            },
            &sizes,
            4,
        );
        assert_eq!(full.cells.len(), MAX_IMAGES);
        assert!(full.rows > 1);

        let tiny = dense_collage(
            PhysicalViewport {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            &sizes[..8],
            20,
        );
        assert_eq!(tiny.cells.len(), 4);
        assert!(tiny.cells.iter().all(|cell| cell.width > 0
            && cell.height > 0
            && cell.x + cell.width <= 2
            && cell.y + cell.height <= 2));
        for (index, cell) in tiny.cells.iter().enumerate() {
            for other in &tiny.cells[index + 1..] {
                assert!(
                    cell.x + cell.width <= other.x
                        || other.x + other.width <= cell.x
                        || cell.y + cell.height <= other.y
                        || other.y + other.height <= cell.y
                );
            }
        }
        assert_eq!(
            dense_collage(
                PhysicalViewport {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10
                },
                &[],
                8
            )
            .cells,
            [] as [PhysicalViewport; 0]
        );
    }

    #[test]
    fn varied_collages_stay_ordered_bounded_and_aspect_correct() {
        let sizes = [
            (3, 4),
            (16, 9),
            (1, 1),
            (4, 3),
            (9, 16),
            (2, 1),
            (5, 4),
            (4, 5),
        ]
        .into_iter()
        .cycle()
        .take(MAX_IMAGES)
        .collect::<Vec<_>>();
        for viewport in [
            PhysicalViewport {
                x: 13,
                y: 17,
                width: 1600,
                height: 900,
            },
            PhysicalViewport {
                x: 7,
                y: 11,
                width: 900,
                height: 1600,
            },
            PhysicalViewport {
                x: 3,
                y: 5,
                width: 640,
                height: 480,
            },
        ] {
            for count in 1..=MAX_IMAGES {
                let collage = dense_collage(viewport, &sizes[..count], 4);
                assert_eq!(collage.cells.len(), count);
                for (cell, &(width, height)) in collage.cells.iter().zip(&sizes) {
                    assert!(cell.x >= viewport.x && cell.y >= viewport.y);
                    assert!(cell.x + cell.width <= viewport.x + viewport.width);
                    assert!(cell.y + cell.height <= viewport.y + viewport.height);
                    let expected_width =
                        f64::from(cell.height) * f64::from(width) / f64::from(height);
                    assert!((f64::from(cell.width) - expected_width).abs() <= 3.0);
                }
                for (index, cell) in collage.cells.iter().enumerate() {
                    for other in &collage.cells[index + 1..] {
                        assert!(
                            cell.x + cell.width <= other.x
                                || other.x + other.width <= cell.x
                                || cell.y + cell.height <= other.y
                                || other.y + other.height <= cell.y
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn prepare_display_image_for_limits_clamps_to_smaller_adapter_edge_and_pixels() {
        let image = Arc::new(DecodedImage {
            rgba: vec![0_u8; 2048 * 512 * 4],
            width: 2048,
            height: 512,
            color_profile: ColorProfileStatus::TaggedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        });
        let scaled = prepare_display_image_for_limits(Arc::clone(&image), 512, 4_000_000, || false)
            .unwrap()
            .unwrap();
        assert!(scaled.width <= 512 && scaled.height <= 512);

        let pixel_capped = prepare_display_image_for_limits(image, 4096, 16_384, || false)
            .unwrap()
            .unwrap();
        assert!(u64::from(pixel_capped.width) * u64::from(pixel_capped.height) <= 16_384);
    }
}

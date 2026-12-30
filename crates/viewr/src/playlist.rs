//! Playlist management and scanning logic.

use crate::fs::{ScanProvenance, ScannedImage};
use crate::ratings::{RatingFilter, RatingState};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Exact same-folder RAW+JPEG stem pairs computed purely from filenames.
///
/// A pair exists only when a folder contains exactly one `.jpg`/`.jpeg` file
/// and exactly one camera RAW file sharing the exact stem (case-insensitive on
/// Windows, case-sensitive on Unix). Ambiguous stems with multiple JPEGs or
/// multiple RAWs stay unpaired so nothing is silently hidden.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawJpegPairing {
    jpeg_to_raw: HashMap<usize, usize>,
    raw_to_jpeg: HashMap<usize, usize>,
}

impl RawJpegPairing {
    #[must_use]
    pub(crate) fn is_hidden_raw(&self, index: usize) -> bool {
        self.raw_to_jpeg.contains_key(&index)
    }

    #[must_use]
    pub(crate) fn paired_raw_index(&self, jpeg_index: usize) -> Option<usize> {
        self.jpeg_to_raw.get(&jpeg_index).copied()
    }

    #[must_use]
    pub(crate) fn paired_jpeg_index(&self, raw_index: usize) -> Option<usize> {
        self.raw_to_jpeg.get(&raw_index).copied()
    }

    #[must_use]
    pub(crate) fn hidden_count(&self) -> usize {
        self.raw_to_jpeg.len()
    }
}

#[must_use]
fn is_jpeg_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg"))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PairStemKey<'a> {
    parent: Cow<'a, OsStr>,
    stem: Cow<'a, OsStr>,
}

fn pair_key_part(value: &OsStr, case_insensitive: bool) -> Cow<'_, OsStr> {
    if case_insensitive && let Some(text) = value.to_str() {
        return Cow::Owned(text.to_lowercase().into());
    }
    Cow::Borrowed(value)
}

fn pair_stem_key(path: &Path, case_insensitive: bool) -> Option<PairStemKey<'_>> {
    let stem = path.file_stem().filter(|stem| !stem.is_empty())?;
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    Some(PairStemKey {
        parent: pair_key_part(parent.as_os_str(), case_insensitive),
        stem: pair_key_part(stem, case_insensitive),
    })
}

/// Compute exact 1-to-1 same-folder RAW+JPEG pairs from catalog paths alone.
#[must_use]
pub(crate) fn compute_raw_jpeg_pairs(files: &[PathBuf]) -> RawJpegPairing {
    compute_raw_jpeg_pairs_with_case(files, cfg!(windows))
}

#[must_use]
fn compute_raw_jpeg_pairs_with_case(files: &[PathBuf], case_insensitive: bool) -> RawJpegPairing {
    #[derive(Default)]
    struct StemGroup {
        jpeg: Option<usize>,
        raw: Option<usize>,
        ambiguous: bool,
    }

    let mut groups: HashMap<PairStemKey<'_>, StemGroup> = HashMap::new();
    for (index, path) in files.iter().enumerate() {
        let is_jpeg = is_jpeg_extension(path);
        let is_raw = !is_jpeg && crate::fs::is_deferred_camera_raw(path);
        if !is_jpeg && !is_raw {
            continue;
        }
        let Some(key) = pair_stem_key(path, case_insensitive) else {
            continue;
        };
        let entry = groups.entry(key).or_default();
        let slot = if is_jpeg {
            &mut entry.jpeg
        } else {
            &mut entry.raw
        };
        if slot.replace(index).is_some() {
            entry.ambiguous = true;
        }
    }

    let mut pairing = RawJpegPairing::default();
    for group in groups.into_values() {
        if !group.ambiguous
            && let (Some(jpeg_index), Some(raw_index)) = (group.jpeg, group.raw)
        {
            pairing.jpeg_to_raw.insert(jpeg_index, raw_index);
            pairing.raw_to_jpeg.insert(raw_index, jpeg_index);
        }
    }
    pairing
}

pub(crate) struct Playlist {
    pub(crate) files: Vec<PathBuf>,
    provenance: Vec<Option<ScanProvenance>>,
    pub(crate) index: usize,
    ratings: Vec<RatingState>,
    filter: RatingFilter,
    pair_raw_jpeg: bool,
    pairing: RawJpegPairing,
    visible_indices: Vec<usize>,
    // Rebuilt with the projection, independent of the active rating filter.
    hidden_indices: Vec<usize>,
    rated_count: usize,
    empty_anchor: usize,
    outside_filter: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterSelection {
    Stay,
    Select(usize),
    Empty,
}

/// Index a newly opened folder should select.
///
/// Deferred camera RAW stays in the catalog. A folder that also contains a
/// showable photo does not start on the RAW file. An empty catalog and a
/// catalog of only deferred RAW both return 0.
#[must_use]
pub(crate) fn initial_folder_index<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> usize {
    paths
        .into_iter()
        .position(|path| !crate::fs::is_deferred_camera_raw(path.as_ref()))
        .unwrap_or(0)
}

/// True when applying the filter selection must clear or replace the current image.
#[must_use]
pub(crate) const fn filter_selection_changes_source(
    selection: FilterSelection,
    has_current_image: bool,
) -> bool {
    match selection {
        FilterSelection::Stay => !has_current_image,
        FilterSelection::Select(_) | FilterSelection::Empty => true,
    }
}

/// Membership update from a later scan of an already-open folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaylistReconcile {
    /// Catalog paths that left the folder, excluding a followed rename source.
    pub removed: Vec<PathBuf>,
    /// Newly seen paths that were not a followed-rename target.
    pub added: usize,
    /// Path now selected after the refresh.
    pub selected_path: Option<PathBuf>,
    /// True when the selected object is still present under a new pathname.
    pub followed_rename: bool,
    /// True when RAW+JPEG pair collapse redirected selection to a paired JPEG.
    pub paired_redirect: bool,
}

impl Playlist {
    pub(crate) fn new(files: Vec<PathBuf>, index: usize) -> Self {
        let provenance = vec![None; files.len()];
        Self::from_parts(files, provenance, index)
    }

    pub(crate) fn from_scan(entries: Vec<ScannedImage>, index: usize) -> Self {
        let (files, provenance) = entries
            .into_iter()
            .map(ScannedImage::into_parts)
            .map(|(path, provenance)| (path, Some(provenance)))
            .unzip();
        Self::from_parts(files, provenance, index)
    }

    fn from_parts(
        files: Vec<PathBuf>,
        provenance: Vec<Option<ScanProvenance>>,
        index: usize,
    ) -> Self {
        let index = index.min(files.len().saturating_sub(1));
        let ratings = vec![RatingState::Loading; files.len()];
        let visible_indices = (0..files.len()).collect();
        Self {
            files,
            provenance,
            index,
            ratings,
            filter: RatingFilter::All,
            pair_raw_jpeg: false,
            pairing: RawJpegPairing::default(),
            visible_indices,
            hidden_indices: Vec::new(),
            rated_count: 0,
            empty_anchor: index,
            outside_filter: false,
        }
    }

    /// Number of camera RAW twins currently hidden behind paired JPEGs.
    #[must_use]
    pub(crate) fn hidden_raw_twin_count(&self) -> usize {
        if self.pair_raw_jpeg {
            self.pairing.hidden_count()
        } else {
            0
        }
    }

    /// Return the paired camera RAW path for `index` when pairing is active.
    #[must_use]
    pub(crate) fn raw_twin_for_catalog_index(&self, index: usize) -> Option<&Path> {
        if !self.pair_raw_jpeg {
            return None;
        }
        let raw_index = self.pairing.paired_raw_index(index)?;
        self.files.get(raw_index).map(PathBuf::as_path)
    }

    /// Return the paired camera RAW path for `path` when pairing is active.
    #[must_use]
    pub(crate) fn raw_twin_for_path(&self, path: &Path) -> Option<&Path> {
        if self.hidden_raw_twin_count() == 0 {
            return None;
        }
        // During a load the previous photo can still be on screen.
        let index = if self
            .files
            .get(self.index)
            .is_some_and(|selected| selected == path)
        {
            self.index
        } else {
            self.catalog_index_of(path)?
        };
        self.raw_twin_for_catalog_index(index)
    }

    /// Number of folder entries visible before rating filtering (excluding hidden RAW twins).
    #[must_use]
    pub(crate) fn catalog_len_for_display(&self) -> usize {
        self.files
            .len()
            .saturating_sub(self.hidden_raw_twin_count())
    }

    #[must_use]
    pub(crate) fn is_hidden_raw_twin(&self, index: usize) -> bool {
        self.pair_raw_jpeg && self.pairing.is_hidden_raw(index)
    }

    /// Return the paired JPEG catalog index when `index` is a hidden RAW twin.
    #[must_use]
    pub(crate) fn resolve_visible_pair_index(&self, index: usize) -> usize {
        if self.pair_raw_jpeg {
            self.pairing.paired_jpeg_index(index).unwrap_or(index)
        } else {
            index
        }
    }

    /// Redirect a hidden RAW twin to its paired JPEG, staying within the
    /// active rating filter projection when visible matches exist.
    #[must_use]
    pub(crate) fn resolve_active_pair_index(&self, index: usize) -> usize {
        if !self.is_hidden_raw_twin(index) {
            return index;
        }
        let paired_index = self.resolve_visible_pair_index(index);
        if matches!(self.filter, RatingFilter::All)
            || self.visible_indices.is_empty()
            || self.visible_indices.contains(&paired_index)
        {
            return paired_index;
        }
        self.visible_indices
            .iter()
            .copied()
            .find(|candidate| *candidate > paired_index)
            .or_else(|| {
                self.visible_indices
                    .iter()
                    .rev()
                    .copied()
                    .find(|candidate| *candidate < paired_index)
            })
            .unwrap_or(paired_index)
    }

    /// Toggle session-only RAW+JPEG pair collapse without losing ratings or selection.
    ///
    /// Turning pairing on while positioned on a paired RAW twin selects its
    /// matching JPEG. Turning it off returns to the full catalog on the same photo.
    pub(crate) fn set_pair_raw_jpeg(&mut self, enabled: bool) -> FilterSelection {
        if self.pair_raw_jpeg == enabled {
            return FilterSelection::Stay;
        }
        self.pair_raw_jpeg = enabled;
        self.refresh_pairing();
        self.rebuild_visible();
        if self.files.is_empty() {
            return FilterSelection::Stay;
        }
        if enabled && let Some(jpeg_index) = self.pairing.paired_jpeg_index(self.index) {
            if self.visible_indices.is_empty() {
                self.index = jpeg_index;
                self.outside_filter = false;
                return FilterSelection::Empty;
            }
            if self.visible_indices.contains(&jpeg_index) {
                self.outside_filter = false;
                return FilterSelection::Select(jpeg_index);
            }
            let selected = self
                .visible_indices
                .iter()
                .copied()
                .find(|index| *index > jpeg_index)
                .or_else(|| {
                    self.visible_indices
                        .iter()
                        .rev()
                        .copied()
                        .find(|index| *index < jpeg_index)
                })
                .unwrap_or(self.visible_indices[0]);
            self.outside_filter = false;
            return FilterSelection::Select(selected);
        }
        if !matches!(self.filter, RatingFilter::All) {
            if self.visible_indices.is_empty() && !self.outside_filter {
                return FilterSelection::Empty;
            }
            if !self.outside_filter && !self.visible_indices.contains(&self.index) {
                let selected = self
                    .visible_indices
                    .iter()
                    .copied()
                    .find(|index| *index > self.index)
                    .or_else(|| {
                        self.visible_indices
                            .iter()
                            .rev()
                            .copied()
                            .find(|index| *index < self.index)
                    })
                    .unwrap_or(self.visible_indices[0]);
                return FilterSelection::Select(selected);
            }
        }
        FilterSelection::Stay
    }

    pub(crate) fn scan_provenance(&self, path: &std::path::Path) -> Option<ScanProvenance> {
        self.catalog_index_of(path)
            .and_then(|index| self.provenance.get(index))
            .copied()
            .flatten()
    }

    pub(crate) fn files_with_provenance(
        &self,
    ) -> impl ExactSizeIterator<Item = (&std::path::Path, Option<ScanProvenance>)> + '_ {
        self.files
            .iter()
            .map(PathBuf::as_path)
            .zip(self.provenance.iter().copied())
    }

    pub(crate) fn set_scan_provenance(
        &mut self,
        path: &std::path::Path,
        provenance: Option<ScanProvenance>,
    ) -> bool {
        let Some(index) = self.catalog_index_of(path) else {
            return false;
        };
        self.provenance[index] = provenance;
        true
    }

    pub(crate) const fn filter(&self) -> RatingFilter {
        self.filter
    }

    /// An active filter with no matches can return to All without the Open card.
    #[must_use]
    pub(crate) fn empty_filter_can_show_all(&self) -> bool {
        !self.files.is_empty()
            && !matches!(self.filter, RatingFilter::All)
            && self.visible_indices.is_empty()
            && !self.outside_filter
    }

    pub(crate) fn current_rating(&self) -> RatingState {
        self.rating_at(self.index)
    }

    pub(crate) fn rating_at(&self, index: usize) -> RatingState {
        self.ratings
            .get(index)
            .copied()
            .unwrap_or(RatingState::Loading)
    }

    /// Return the canonical index only when it identifies a catalog entry.
    #[must_use]
    pub(crate) fn catalog_index(&self) -> Option<usize> {
        self.files.get(self.index).map(|_| self.index)
    }

    /// Return the one-based catalog position only when a catalog entry exists.
    ///
    /// When RAW+JPEG pair collapse is active, hidden RAW twins are excluded
    /// from both position and total so a paired shoot counts one entry per frame.
    #[must_use]
    pub(crate) fn catalog_position(&self) -> Option<(usize, usize)> {
        let index = self.catalog_index()?;
        let hidden = self.hidden_raw_twin_count();
        if hidden == 0 {
            return Some((index.saturating_add(1), self.files.len()));
        }
        let total = self.catalog_len_for_display();
        if total == 0 {
            return None;
        }
        let hidden_through_selection = self.hidden_indices.partition_point(|&raw| raw <= index);
        let position = (index + 1 - hidden_through_selection).clamp(1, total);
        Some((position, total))
    }

    pub(crate) fn rating_for_path(&self, path: &std::path::Path) -> RatingState {
        self.rating_for_known_path(path)
            .unwrap_or(RatingState::Loading)
    }

    pub(crate) fn rating_for_known_path(&self, path: &std::path::Path) -> Option<RatingState> {
        self.catalog_index_of(path)
            .and_then(|index| self.ratings.get(index))
            .copied()
    }

    pub(crate) const fn outside_filter(&self) -> bool {
        self.outside_filter
    }

    pub(crate) fn visible_len(&self) -> usize {
        self.visible_indices.len()
    }

    /// Numeric 1-to-5 ratings already read. Loading, rejected, conflict, and
    /// unrated entries are not counted.
    #[must_use]
    pub(crate) const fn rated_count(&self) -> usize {
        self.rated_count
    }

    /// Canonical catalog indices in the active rating-filter projection.
    #[must_use]
    pub(crate) fn visible_projection(&self) -> &[usize] {
        &self.visible_indices
    }

    pub(crate) fn has_loading_ratings(&self) -> bool {
        self.ratings.contains(&RatingState::Loading)
    }

    /// Folder-wide rating discovery runs only while a threshold rating filter
    /// is active and at least one entry still needs its rating read.
    #[must_use]
    pub(crate) fn needs_rating_discovery(&self) -> bool {
        !matches!(self.filter, RatingFilter::All) && self.has_loading_ratings()
    }

    /// Keep an existing overview in place while its ratings are reread.
    /// Changed slots, hidden twins and confirmed nonmatches need immediate
    /// reconciliation. Discovery applies the final projection on completion.
    pub(crate) fn overview_awaits_ratings<'a>(
        &self,
        slots: impl IntoIterator<Item = (usize, Option<&'a Path>)>,
    ) -> bool {
        if self.filter == RatingFilter::All {
            return false;
        }
        let mut pending = false;
        for (index, path) in slots {
            let Some(file) = self.files.get(index) else {
                return false;
            };
            if Some(file.as_path()) != path || self.is_hidden_raw_twin(index) {
                return false;
            }
            match self.ratings[index] {
                RatingState::Loading => pending = true,
                state if !state.matches(self.filter) => return false,
                _ => {}
            }
        }
        pending
    }

    pub(crate) fn visible_position(&self) -> Option<usize> {
        self.visible_position_for_catalog_index(self.index)
    }

    pub(crate) fn visible_position_for_catalog_index(&self, index: usize) -> Option<usize> {
        self.visible_indices.binary_search(&index).ok()
    }

    pub(crate) fn set_filter(&mut self, filter: RatingFilter) -> FilterSelection {
        if filter == self.filter && self.outside_filter {
            return FilterSelection::Stay;
        }
        let previous_index = self.index;
        self.empty_anchor = previous_index;
        self.filter = filter;
        self.rebuild_visible();
        self.outside_filter = false;
        if self.visible_indices.is_empty() {
            return FilterSelection::Empty;
        }
        if self.visible_indices.contains(&previous_index) {
            return FilterSelection::Stay;
        }
        let selected = self
            .visible_indices
            .iter()
            .copied()
            .find(|index| *index > previous_index)
            .or_else(|| {
                self.visible_indices
                    .iter()
                    .rev()
                    .copied()
                    .find(|index| *index < previous_index)
            })
            .unwrap_or(self.visible_indices[0]);
        FilterSelection::Select(selected)
    }

    pub(crate) fn show_all(&mut self) -> FilterSelection {
        let anchor = self
            .resolve_visible_pair_index(self.empty_anchor.min(self.files.len().saturating_sub(1)));
        self.empty_anchor = anchor;
        self.filter = RatingFilter::All;
        self.rebuild_visible();
        self.outside_filter = false;
        if self.files.is_empty() {
            FilterSelection::Empty
        } else if self.index == anchor {
            FilterSelection::Stay
        } else {
            FilterSelection::Select(anchor)
        }
    }

    pub(crate) fn set_rating(&mut self, path: &std::path::Path, state: RatingState) -> bool {
        let Some(index) = self.catalog_index_of(path) else {
            return false;
        };
        self.ratings[index] = state;
        self.rebuild_visible();
        self.outside_filter = !self.current_rating().matches(self.filter);
        true
    }

    pub(crate) fn set_discovered_ratings(&mut self, ratings: &[(PathBuf, RatingState)]) {
        let discovered = ratings
            .iter()
            .map(|(path, state)| (path.as_path(), *state))
            .collect::<HashMap<_, _>>();
        for (path, slot) in self.files.iter().zip(&mut self.ratings) {
            if *slot == RatingState::Loading
                && let Some(state) = discovered.get(path.as_path())
            {
                *slot = *state;
            }
        }
        self.rebuild_visible();
        // Discovery is not an explicit choice to keep the current photo.
        // Setting the flag here would make the following `set_filter` stay
        // on a photo that was only outside because its rating had not arrived.
        if self.current_rating().matches(self.filter) {
            self.outside_filter = false;
        }
    }

    pub(crate) fn navigation_target(&self, delta: isize) -> Option<usize> {
        if self.visible_indices.is_empty() || delta == 0 {
            return None;
        }
        if let Some(position) = self.visible_position() {
            let maximum = self.visible_indices.len().saturating_sub(1).cast_signed();
            let target = (position.cast_signed() + delta).clamp(0, maximum);
            return self.visible_indices.get(target.cast_unsigned()).copied();
        }
        if delta < -1 {
            return self.visible_indices.first().copied();
        }
        if delta > 1 {
            return self.visible_indices.last().copied();
        }
        if delta > 0 {
            self.visible_indices
                .iter()
                .copied()
                .find(|index| *index > self.index)
                .or_else(|| self.visible_indices.first().copied())
        } else {
            self.visible_indices
                .iter()
                .rev()
                .copied()
                .find(|index| *index < self.index)
                .or_else(|| self.visible_indices.last().copied())
        }
    }

    pub(crate) fn dismiss_outside_filter(&mut self) -> bool {
        let dismissed = self.outside_filter;
        self.outside_filter = false;
        dismissed
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        if index >= self.files.len() {
            return false;
        }
        self.index = index;
        if matches!(self.filter, RatingFilter::All) {
            self.empty_anchor = index;
        }
        self.outside_filter = !self.current_rating().matches(self.filter);
        true
    }

    pub(crate) fn sort(&mut self, sort: crate::fs::FolderSort) {
        let selected = self.files.get(self.index).cloned();
        let mut entries = self
            .files
            .drain(..)
            .zip(self.provenance.drain(..))
            .zip(self.ratings.drain(..))
            .map(|((path, provenance), rating)| (path, provenance, rating))
            .collect::<Vec<_>>();
        entries.sort_by(|left, right| {
            crate::fs::folder_entry_cmp(sort, &left.0, left.1, &right.0, right.1)
        });
        for (path, provenance, rating) in entries {
            self.files.push(path);
            self.provenance.push(provenance);
            self.ratings.push(rating);
        }
        self.index = selected
            .as_deref()
            .and_then(|selected| self.files.iter().position(|path| path == selected))
            .unwrap_or(0);
        self.empty_anchor = self.index;
        self.refresh_pairing();
        self.rebuild_visible();
        self.outside_filter = !self.current_rating().matches(self.filter);
    }

    pub(crate) fn visible_catalog_range(&self) -> Vec<usize> {
        if self.visible_indices.is_empty() {
            return Vec::new();
        }
        let center = self.visible_position().unwrap_or_else(|| {
            self.visible_indices
                .partition_point(|index| *index < self.index)
                .min(self.visible_indices.len().saturating_sub(1))
        });
        let range =
            center.saturating_sub(4)..center.saturating_add(5).min(self.visible_indices.len());
        range
            .map(|position| self.visible_indices[position])
            .collect()
    }

    /// Resolve paths and their scan evidence from the same visible rows.
    /// Avoid searching the whole catalog for every scheduled thumbnail.
    pub(crate) fn filmstrip_entries(
        &self,
        blocked: &HashSet<PathBuf>,
    ) -> Vec<(PathBuf, Option<ScanProvenance>)> {
        self.visible_catalog_range()
            .into_iter()
            .filter(|&i| !blocked.contains(&self.files[i]))
            .map(|i| (self.files[i].clone(), self.provenance[i]))
            .collect()
    }

    /// Visible neighbors to decode ahead of navigation, in priority order.
    ///
    /// When the selection is outside the filter, the matching entries on each
    /// side of its catalog position are its neighbors: `Next` lands on the one
    /// after it and `Previous` on the one before it.
    pub(crate) fn visible_neighbor_paths(
        &self,
        heading: crate::prefetch::Heading,
        ahead: usize,
        behind: usize,
    ) -> Vec<PathBuf> {
        use crate::prefetch::Heading;
        let len = self.visible_indices.len();
        let visible = if let Some(position) = self.visible_position() {
            crate::prefetch::neighbor_indices(position, len, heading, ahead, behind)
        } else {
            let insertion = self
                .visible_indices
                .partition_point(|index| *index < self.index);
            let (forward, backward) = match heading {
                Heading::Forward => (ahead, behind),
                Heading::Backward => (behind, ahead),
            };
            let after = (insertion..len).take(forward);
            let before = (0..insertion).rev().take(backward);
            match heading {
                Heading::Forward => after.chain(before).collect(),
                Heading::Backward => before.chain(after).collect(),
            }
        };
        visible
            .into_iter()
            .map(|position| self.files[self.visible_indices[position]].clone())
            .collect()
    }

    /// Update catalog membership from a later scan without dropping ratings or filter.
    ///
    /// The selected path is preserved when it still exists. A rename is followed
    /// only when scan provenance names the same filesystem object.
    #[must_use]
    pub(crate) fn reconcile_from_scan(
        &mut self,
        entries: Vec<ScannedImage>,
        preferred: Option<&Path>,
        fallback_index: usize,
    ) -> PlaylistReconcile {
        let (files, provenance) = entries
            .into_iter()
            .map(ScannedImage::into_parts)
            .map(|(path, provenance)| (path, Some(provenance)))
            .unzip();
        self.reconcile(files, provenance, preferred, fallback_index)
    }

    /// Replace catalog files with a later scan while preserving session state.
    #[must_use]
    pub(crate) fn reconcile(
        &mut self,
        files: Vec<PathBuf>,
        provenance: Vec<Option<ScanProvenance>>,
        preferred: Option<&Path>,
        fallback_index: usize,
    ) -> PlaylistReconcile {
        debug_assert_eq!(files.len(), provenance.len());
        if files.is_empty() {
            let removed = std::mem::take(&mut self.files);
            self.provenance.clear();
            self.ratings.clear();
            self.pairing = RawJpegPairing::default();
            self.rebuild_visible();
            self.index = 0;
            self.empty_anchor = 0;
            self.outside_filter = false;
            return PlaylistReconcile {
                removed,
                added: 0,
                selected_path: None,
                followed_rename: false,
                paired_redirect: false,
            };
        }

        let previous_selected = self.files.get(self.index).cloned();
        let previous_selected_provenance = self.provenance.get(self.index).copied().flatten();
        let previous_outside_filter = self.outside_filter;
        let by_path: HashMap<&Path, usize> = self
            .files
            .iter()
            .enumerate()
            .map(|(index, path)| (path.as_path(), index))
            .collect();
        let by_identity = self.identity_index_map();

        let inherited_catalog =
            inherit_reconciled_rows(&files, &provenance, self, &by_path, &by_identity);
        let (ratings, rename_sources, rename_targets, rename_pairs) =
            split_inherited_rows(&files, inherited_catalog.rows);

        let new_paths: HashSet<&Path> = files.iter().map(PathBuf::as_path).collect();
        let removed = self
            .files
            .iter()
            .filter(|path| {
                !new_paths.contains(path.as_path())
                    && !rename_sources.contains(*path)
                    && !inherited_catalog.spelled_from.contains(*path)
            })
            .cloned()
            .collect::<Vec<_>>();
        let added = files
            .iter()
            .filter(|path| {
                !by_path.contains_key(path.as_path())
                    && !rename_targets.contains(*path)
                    && !inherited_catalog.spelled_to.contains(*path)
            })
            .count();

        self.files = files;
        self.provenance = provenance;
        self.ratings = ratings;
        self.refresh_pairing();
        let (reconciled_index, paired_redirect) = self.select_reconciled_index(
            preferred,
            previous_selected.as_deref(),
            previous_selected_provenance,
            fallback_index,
        );
        self.index = reconciled_index;
        self.empty_anchor = self.index;
        self.rebuild_visible();
        let selected_path = self.files.get(self.index).cloned();
        let followed_rename = previous_selected
            .as_ref()
            .zip(selected_path.as_ref())
            .is_some_and(|(old, new)| rename_pairs.contains(&(old.clone(), new.clone())));
        let followed_spelling = previous_selected
            .as_ref()
            .zip(selected_path.as_ref())
            .is_some_and(|(old, new)| {
                inherited_catalog
                    .spelled_pairs
                    .contains(&(old.clone(), new.clone()))
            });
        let kept_previous = previous_selected.as_ref().is_some_and(|old| {
            selected_path.as_ref() == Some(old) || followed_rename || followed_spelling
        });
        // A pending reread is not a deliberate choice to keep a nonmatch.
        // Let discovery apply the filter once the replacement has a rating.
        self.outside_filter = (self.current_rating() != RatingState::Loading
            && !self.visible_indices.is_empty()
            && !self.visible_indices.contains(&self.index))
            || (previous_outside_filter
                && kept_previous
                && !self.current_rating().matches(self.filter));
        PlaylistReconcile {
            removed,
            added,
            selected_path,
            followed_rename,
            paired_redirect,
        }
    }

    fn identity_index_map(&self) -> HashMap<crate::fs::FileIdentity, usize> {
        self.provenance
            .iter()
            .enumerate()
            .filter_map(|(index, scanned)| Some((scanned.as_ref()?.identity(), index)))
            .collect()
    }

    fn select_reconciled_index(
        &self,
        preferred: Option<&Path>,
        previous_selected: Option<&Path>,
        previous_selected_provenance: Option<ScanProvenance>,
        fallback_index: usize,
    ) -> (usize, bool) {
        let resolved = preferred
            .and_then(|path| self.catalog_index_of(path))
            .or_else(|| {
                previous_selected_provenance.and_then(|old| {
                    self.provenance.iter().position(|candidate| {
                        candidate.is_some_and(|scanned| scanned.same_object(old))
                    })
                })
            })
            .or_else(|| previous_selected.and_then(|path| self.catalog_index_of(path)))
            .or_else(|| {
                preferred
                    .is_none()
                    .then_some(fallback_index)
                    .filter(|&index| index < self.files.len())
            })
            .unwrap_or_else(|| self.index.min(self.files.len().saturating_sub(1)));
        if self.pair_raw_jpeg {
            let paired = self.pairing.paired_jpeg_index(resolved).unwrap_or(resolved);
            (paired, paired != resolved)
        } else {
            (resolved, false)
        }
    }

    /// Find a catalog entry, accepting a Windows case difference after an exact miss.
    pub(crate) fn contains_catalog_path(&self, path: &Path) -> bool {
        self.catalog_index_of(path).is_some()
    }

    pub(crate) fn catalog_index_of(&self, path: &Path) -> Option<usize> {
        self.files
            .iter()
            .position(|candidate| candidate.as_path() == path)
            .or_else(|| {
                self.files
                    .iter()
                    .position(|candidate| crate::fs::catalog_paths_match(candidate, path))
            })
    }

    /// Choose the surviving visible entry that will occupy `removed_index`.
    ///
    /// This previews the selection made by [`Self::remove_paths`] without
    /// mutating the catalog.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn successor_after_removal(&self, removed_index: usize) -> Option<usize> {
        if removed_index >= self.files.len() || self.files.len() <= 1 {
            return None;
        }

        let post_removal_anchor = removed_index.min(self.files.len().saturating_sub(2));
        let post_removal_index =
            |index: usize| index.saturating_sub(usize::from(index > removed_index));
        self.visible_indices
            .iter()
            .copied()
            .filter(|index| *index != removed_index)
            .find(|index| post_removal_index(*index) >= post_removal_anchor)
            .or_else(|| {
                self.visible_indices
                    .iter()
                    .rev()
                    .copied()
                    .find(|index| *index != removed_index)
            })
    }

    pub(crate) fn remove_paths(&mut self, removed: &[PathBuf], old_index: usize) {
        let mut kept_files = Vec::with_capacity(self.files.len());
        let mut kept_ratings = Vec::with_capacity(self.ratings.len());
        let mut kept_provenance = Vec::with_capacity(self.provenance.len());
        for ((path, rating), provenance) in self
            .files
            .drain(..)
            .zip(self.ratings.drain(..))
            .zip(self.provenance.drain(..))
        {
            if !removed
                .iter()
                .any(|gone| crate::fs::catalog_paths_match(gone, &path))
            {
                kept_files.push(path);
                kept_ratings.push(rating);
                kept_provenance.push(provenance);
            }
        }
        self.files = kept_files;
        self.ratings = kept_ratings;
        self.provenance = kept_provenance;
        self.refresh_pairing();
        self.index = crate::curate::index_after_removals(&self.files, old_index, removed);
        self.empty_anchor = self.index;
        self.rebuild_visible();
        if !self.visible_indices.is_empty() && !self.visible_indices.contains(&self.index) {
            self.index = self
                .visible_indices
                .iter()
                .copied()
                .find(|index| *index >= self.index)
                .or_else(|| self.visible_indices.last().copied())
                .unwrap_or(self.index);
        }
        self.outside_filter = false;
    }

    pub(crate) fn insert_path(
        &mut self,
        index: usize,
        path: PathBuf,
        rating: RatingState,
        provenance: Option<ScanProvenance>,
    ) {
        let index = index.min(self.files.len());
        self.files.insert(index, path);
        self.ratings.insert(index, rating);
        self.provenance.insert(index, provenance);
        let shifts_existing_rows = self.files.len() > 1;
        if shifts_existing_rows && index <= self.empty_anchor {
            self.empty_anchor = self.empty_anchor.saturating_add(1);
        }
        if shifts_existing_rows && index <= self.index {
            self.index = self.index.saturating_add(1);
        }
        self.refresh_pairing();
        self.rebuild_visible();
    }

    // Reindex only when catalog positions or the pairing setting change.
    // Pairing is off by default. Rating changes only need visibility.
    fn refresh_pairing(&mut self) {
        self.pairing = if self.pair_raw_jpeg {
            compute_raw_jpeg_pairs(&self.files)
        } else {
            RawJpegPairing::default()
        };
    }

    fn rebuild_visible(&mut self) {
        self.visible_indices.clear();
        self.hidden_indices.clear();
        self.rated_count = 0;
        for (index, &state) in self.ratings.iter().enumerate() {
            if self.pair_raw_jpeg && self.pairing.is_hidden_raw(index) {
                self.hidden_indices.push(index);
                continue;
            }
            self.rated_count += usize::from(matches!(state, RatingState::Rated(_)));
            if state.matches(self.filter) {
                self.visible_indices.push(index);
            }
        }
    }
}

struct InheritedCatalog {
    rows: Vec<(RatingState, Option<PathBuf>)>,
    spelled_from: HashSet<PathBuf>,
    spelled_to: HashSet<PathBuf>,
    spelled_pairs: HashSet<(PathBuf, PathBuf)>,
}

type ReconciledRows = (
    Vec<RatingState>,
    HashSet<PathBuf>,
    HashSet<PathBuf>,
    HashSet<(PathBuf, PathBuf)>,
);

fn split_inherited_rows(
    files: &[PathBuf],
    rows: Vec<(RatingState, Option<PathBuf>)>,
) -> ReconciledRows {
    let mut rename_sources = HashSet::new();
    let mut rename_targets = HashSet::new();
    let mut rename_pairs = HashSet::new();
    let mut ratings = Vec::with_capacity(rows.len());
    for (path, (rating, renamed_from)) in files.iter().zip(rows) {
        if let Some(old_path) = renamed_from {
            rename_pairs.insert((old_path.clone(), path.clone()));
            rename_sources.insert(old_path);
            rename_targets.insert(path.clone());
        }
        ratings.push(rating);
    }
    (ratings, rename_sources, rename_targets, rename_pairs)
}

fn inherit_reconciled_rows(
    files: &[PathBuf],
    provenance: &[Option<ScanProvenance>],
    old: &Playlist,
    by_path: &HashMap<&Path, usize>,
    by_identity: &HashMap<crate::fs::FileIdentity, usize>,
) -> InheritedCatalog {
    let mut case_budget = crate::fs::MAX_FOLDER_IMAGES;
    let mut spelled_from = HashSet::new();
    let mut spelled_to = HashSet::new();
    let mut spelled_pairs = HashSet::new();
    let mut rows = Vec::with_capacity(files.len());
    for (path, scanned) in files.iter().zip(provenance) {
        let partner = if by_path.contains_key(path.as_path()) {
            None
        } else {
            case_partner(path, &old.files, &mut case_budget)
        };
        if let Some(old) = partner {
            spelled_from.insert(old.to_path_buf());
            spelled_to.insert(path.clone());
            spelled_pairs.insert((old.to_path_buf(), path.clone()));
        }
        let previous = by_path
            .get(partner.unwrap_or(path))
            .map(|&i| (i, None))
            .or_else(|| {
                let &i = by_identity.get(&scanned.as_ref()?.identity())?;
                Some((i, Some(old.files[i].clone())))
            });
        // A path can survive replacement, and a rename can accompany an
        // edit. Follow the selection independently of cached XMP validity.
        let row = previous.map_or((RatingState::Loading, None), |(i, renamed_from)| {
            let rating = if old.provenance[i] == *scanned {
                old.ratings[i]
            } else {
                RatingState::Loading
            };
            (rating, renamed_from)
        });
        rows.push(row);
    }
    InheritedCatalog {
        rows,
        spelled_from,
        spelled_to,
        spelled_pairs,
    }
}

/// Find an older catalog path that differs only by Windows case.
///
/// Exact matches are handled before this search. The budget keeps a full-folder
/// case rewrite from comparing every path with every other path.
fn case_partner<'a>(path: &Path, old_files: &'a [PathBuf], budget: &mut usize) -> Option<&'a Path> {
    #[cfg(not(windows))]
    {
        let _ = (path, old_files, budget);
        None
    }
    #[cfg(windows)]
    {
        for old in old_files {
            if *budget == 0 {
                return None;
            }
            *budget -= 1;
            if old.as_path() != path && crate::fs::catalog_paths_match(old, path) {
                return Some(old.as_path());
            }
        }
        None
    }
}

pub(crate) enum ScanPurpose {
    SelectedFile {
        path: PathBuf,
        missing_recovery: bool,
    },
    OpenFolder,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ephemeral::TempWorkspace;
    use crate::prefetch::Heading;
    use crate::ratings::Rating;

    fn path(index: usize) -> PathBuf {
        PathBuf::from(format!("{index}.jpg"))
    }

    fn rated_playlist(current: usize) -> Playlist {
        let mut playlist = Playlist::new((0..7).map(path).collect(), current);
        let states = [
            RatingState::Unrated,
            RatingState::Rated(Rating::new(1).unwrap()),
            RatingState::Rated(Rating::new(4).unwrap()),
            RatingState::Rejected,
            RatingState::Rated(Rating::new(5).unwrap()),
            RatingState::Conflict,
            RatingState::Rated(Rating::new(3).unwrap()),
        ];
        for (index, state) in states.into_iter().enumerate() {
            playlist.set_rating(&path(index), state);
        }
        playlist
    }

    #[test]
    fn initial_folder_index_skips_deferred_camera_raw() {
        let mixed = [
            "DSC_0000.ARW",
            "DSC_0000.dng",
            "DSC_0000.JPG",
            "DSC_0001.CR2",
        ];
        assert_eq!(initial_folder_index(mixed.iter().copied()), 2);
        assert_eq!(initial_folder_index(["only.nef"]), 0);
        assert_eq!(initial_folder_index(["only.dng", "also.DNG"]), 0);
        assert_eq!(initial_folder_index(["only.arw", "also.ARW"]), 0);
        assert_eq!(initial_folder_index(["first.png", "second.arw"]), 0);
        assert_eq!(initial_folder_index(["a.ARW", "b.avif", "c.heic"]), 1);
        assert_eq!(initial_folder_index(["a.HEIC", "b.jpg"]), 0);
        assert_eq!(initial_folder_index(std::iter::empty::<&str>()), 0);
    }

    #[test]
    fn threshold_projection_matches_only_numeric_ratings() {
        let expectations = [
            (1, vec![1, 2, 4, 6]),
            (2, vec![2, 4, 6]),
            (3, vec![2, 4, 6]),
            (4, vec![2, 4]),
            (5, vec![4]),
        ];
        for (threshold, expected) in expectations {
            let mut playlist = rated_playlist(0);
            playlist.set_filter(RatingFilter::AtLeast(Rating::new(threshold).unwrap()));
            assert_eq!(playlist.visible_indices, expected);
            assert!(!playlist.empty_filter_can_show_all());
        }
        let mut playlist = rated_playlist(0);
        assert_eq!(playlist.rated_count(), 4);
        playlist.set_filter(RatingFilter::Unrated);
        assert_eq!(playlist.visible_indices, [0]);
        assert_eq!(playlist.rated_count(), 4);
        let mut none = rated_playlist(0);
        for index in 0..7 {
            none.set_rating(&path(index), RatingState::Unrated);
        }
        assert_eq!(
            none.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap())),
            FilterSelection::Empty
        );
        assert!(none.empty_filter_can_show_all());
    }

    #[test]
    fn filter_selection_keeps_current_then_chooses_next_then_previous() {
        let mut matching = rated_playlist(2);
        assert_eq!(
            matching.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap())),
            FilterSelection::Stay
        );
        assert_eq!(matching.index, 2);

        let mut next = rated_playlist(1);
        assert_eq!(
            next.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap())),
            FilterSelection::Select(2)
        );
        assert_eq!(next.index, 1);

        let mut previous = rated_playlist(6);
        assert_eq!(
            previous.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap())),
            FilterSelection::Select(4)
        );
        assert_eq!(previous.index, 6);
    }

    #[test]
    fn empty_filter_retains_anchor_for_show_all() {
        let mut playlist = rated_playlist(3);
        assert_eq!(
            playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap())),
            FilterSelection::Select(4)
        );
        playlist.set_rating(&path(4), RatingState::Unrated);
        assert_eq!(playlist.visible_len(), 0);
        assert_eq!(playlist.show_all(), FilterSelection::Stay);
        assert_eq!(playlist.index, 3);
    }

    #[test]
    fn lowering_current_rating_keeps_it_as_explicit_outside_filter() {
        let mut playlist = rated_playlist(2);
        playlist.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap()));
        assert!(playlist.set_rating(&path(2), RatingState::Rated(Rating::new(3).unwrap())));
        assert_eq!(playlist.index, 2);
        assert!(playlist.outside_filter());
        assert_eq!(playlist.navigation_target(1), Some(4));
        assert_eq!(playlist.navigation_target(-1), Some(4));
        assert_eq!(
            playlist.visible_neighbor_paths(Heading::Forward, 2, 2),
            [path(4)]
        );

        let mut after_last_match = rated_playlist(4);
        after_last_match.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap()));
        after_last_match.set_rating(&path(4), RatingState::Unrated);
        assert_eq!(after_last_match.navigation_target(1), Some(2));
        assert_eq!(after_last_match.navigation_target(-1), Some(2));

        let mut between_matches = rated_playlist(3);
        between_matches.set_filter(RatingFilter::AtLeast(Rating::new(3).unwrap()));
        assert_eq!(between_matches.navigation_target(-999_999), Some(2));
        assert_eq!(between_matches.navigation_target(999_999), Some(6));
    }

    /// The app applies a discovery result only after an in-flight rating write
    /// settles. Applied first, the result re-evaluates the filter against the
    /// pre-write rating and moves the selection away from the image being rated.
    #[test]
    fn discovery_applied_after_a_write_keeps_the_rated_selection() {
        let at_least_four = RatingFilter::AtLeast(Rating::new(4).unwrap());
        let discovered = vec![
            (path(0), RatingState::Rated(Rating::new(5).unwrap())),
            (path(1), RatingState::Rated(Rating::new(2).unwrap())),
            (path(2), RatingState::Rated(Rating::new(1).unwrap())),
        ];
        let setup = || {
            let mut playlist = Playlist::new((0..3).map(path).collect(), 1);
            playlist.set_rating(&path(1), RatingState::Rated(Rating::new(2).unwrap()));
            playlist
        };

        let mut premature = setup();
        premature.set_discovered_ratings(&discovered);
        assert_eq!(
            premature.set_filter(at_least_four),
            FilterSelection::Select(0),
            "a result applied during the write moves away from the image being rated"
        );

        let mut settled = setup();
        settled.set_rating(&path(1), RatingState::Rated(Rating::new(5).unwrap()));
        settled.set_discovered_ratings(&discovered);
        assert_eq!(settled.set_filter(at_least_four), FilterSelection::Stay);
        assert_eq!(settled.index, 1);
        assert_eq!(
            settled.ratings[1],
            RatingState::Rated(Rating::new(5).unwrap()),
            "the stale discovery value does not replace the written rating"
        );
    }

    #[test]
    fn discovery_maps_by_path_across_order_removal_and_preserves_newer_states() {
        let discovered = vec![
            (path(0), RatingState::Unrated),
            (path(1), RatingState::Rated(Rating::new(2).unwrap())),
            (path(2), RatingState::Rejected),
        ];
        let out_of_order = vec![
            discovered[1].clone(),
            discovered[0].clone(),
            discovered[2].clone(),
        ];

        let mut reordered = Playlist::new((0..3).map(path).collect(), 1);
        reordered.set_discovered_ratings(&out_of_order);
        assert_eq!(reordered.ratings[0], RatingState::Unrated);
        assert_eq!(
            reordered.ratings[1],
            RatingState::Rated(Rating::new(2).unwrap())
        );
        assert_eq!(reordered.ratings[2], RatingState::Rejected);

        let mut newer = Playlist::new((0..3).map(path).collect(), 1);
        newer.set_rating(&path(1), RatingState::Rated(Rating::new(5).unwrap()));
        newer.set_discovered_ratings(&discovered);
        assert_eq!(
            newer.ratings[1],
            RatingState::Rated(Rating::new(5).unwrap())
        );

        let mut removed = Playlist::new((0..3).map(path).collect(), 1);
        removed.remove_paths(&[path(0)], 1);
        removed.set_discovered_ratings(&discovered);
        assert_eq!(removed.files, [path(1), path(2)]);
        assert_eq!(
            removed.ratings[0],
            RatingState::Rated(Rating::new(2).unwrap())
        );
        assert_eq!(removed.ratings[1], RatingState::Rejected);
    }

    #[test]
    fn outside_only_match_can_transition_to_the_no_match_state() {
        let mut playlist = rated_playlist(4);
        playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap()));
        playlist.set_rating(&path(4), RatingState::Unrated);
        assert!(playlist.outside_filter());
        assert_eq!(playlist.visible_len(), 0);
        assert!(playlist.dismiss_outside_filter());
        assert!(!playlist.outside_filter());
    }

    #[test]
    fn filtered_neighbors_and_filmstrip_exclude_hidden_entries() {
        let mut playlist = rated_playlist(2);
        playlist.set_filter(RatingFilter::AtLeast(Rating::new(3).unwrap()));
        assert_eq!(playlist.visible_indices, [2, 4, 6]);
        assert_eq!(
            playlist.visible_neighbor_paths(Heading::Forward, 2, 2),
            [path(4), path(6)]
        );
        assert_eq!(playlist.visible_catalog_range(), [2, 4, 6]);
        let entries = playlist.filmstrip_entries(&HashSet::from([path(4)]));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, path(2));
        assert_eq!(entries[1].0, path(6));
        assert_eq!(playlist.visible_position_for_catalog_index(2), Some(0));
        assert_eq!(playlist.visible_position_for_catalog_index(4), Some(1));
        assert_eq!(playlist.visible_position_for_catalog_index(6), Some(2));
        assert_eq!(playlist.visible_position_for_catalog_index(1), None);
    }

    #[test]
    fn undo_after_navigation_restores_the_photo_and_its_rating() {
        let mut playlist = Playlist::new((0..3).map(path).collect(), 1);
        let deleted = path(1);
        let rating = RatingState::Rated(Rating::new(4).unwrap());
        assert!(playlist.set_rating(&deleted, rating));
        let deleted_index = playlist.index;
        playlist.remove_paths(std::slice::from_ref(&deleted), deleted_index);
        assert!(playlist.select(0));
        assert_eq!(playlist.files[playlist.index], path(0));

        playlist.insert_path(deleted_index, deleted.clone(), rating, None);
        assert_eq!(playlist.files, vec![path(0), path(1), path(2)]);
        assert_eq!(playlist.rating_for_path(&deleted), rating);
        assert!(playlist.select(deleted_index));
        assert_eq!(playlist.files[playlist.index], deleted);
    }

    #[test]
    fn removal_successor_previews_the_post_commit_selection() {
        let playlist = Playlist::new((0..4).map(path).collect(), 0);
        assert_eq!(playlist.successor_after_removal(0), Some(1));
        assert_eq!(playlist.successor_after_removal(1), Some(2));
        assert_eq!(playlist.successor_after_removal(3), Some(2));
        assert_eq!(playlist.successor_after_removal(4), None);
        assert_eq!(
            Playlist::new(vec![path(0)], 0).successor_after_removal(0),
            None
        );
    }

    #[test]
    fn removal_successor_respects_the_active_rating_projection() {
        let mut playlist = rated_playlist(2);
        playlist.set_filter(RatingFilter::AtLeast(Rating::new(3).unwrap()));
        assert_eq!(playlist.visible_indices, [2, 4, 6]);
        assert_eq!(playlist.successor_after_removal(1), Some(2));
        assert_eq!(playlist.successor_after_removal(2), Some(4));
        assert_eq!(playlist.successor_after_removal(4), Some(6));
        assert_eq!(playlist.successor_after_removal(6), Some(4));

        playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap()));
        assert_eq!(playlist.visible_indices, [4]);
        assert_eq!(playlist.successor_after_removal(4), None);
    }

    #[test]
    fn membership_reconcile_keeps_ratings_filter_and_selection() {
        let mut playlist = rated_playlist(2);
        playlist.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap()));
        let result = playlist.reconcile(
            vec![path(0), path(2), path(4), path(5), path(6)],
            vec![None; 5],
            Some(&path(2)),
            0,
        );

        assert_eq!(
            playlist.files,
            vec![path(0), path(2), path(4), path(5), path(6)]
        );
        assert_eq!(playlist.index, 1);
        assert_eq!(
            playlist.filter(),
            RatingFilter::AtLeast(Rating::new(4).unwrap())
        );
        assert_eq!(
            playlist.rating_for_path(&path(2)),
            RatingState::Rated(Rating::new(4).unwrap())
        );
        assert_eq!(
            playlist.rating_for_path(&path(4)),
            RatingState::Rated(Rating::new(5).unwrap())
        );
        assert_eq!(playlist.visible_indices, [1, 2]);
        assert_eq!(result.removed, vec![path(1), path(3)]);
        assert_eq!(result.added, 0);
        assert_eq!(result.selected_path, Some(path(2)));
        assert!(!result.followed_rename);
    }

    #[test]
    fn refresh_rediscovers_ratings_for_replaced_and_edited_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let [kept, edited, replaced] = ["a.jpg", "b.jpg", "c.jpg"].map(|name| root.join(name));
        let scan = || crate::fs::scan_image_entries_while(&root, || true).unwrap();
        for file in [&kept, &edited, &replaced] {
            std::fs::write(file, b"before").unwrap();
        }
        let mut playlist = Playlist::from_scan(scan(), 0);
        let stars = Rating::new(4).unwrap();
        for file in [&kept, &edited, &replaced] {
            playlist.set_rating(file, RatingState::Rated(stars));
        }
        playlist.set_filter(RatingFilter::AtLeast(stars));

        std::fs::write(&edited, b"changed in place").unwrap();
        std::fs::rename(&replaced, root.join("old.tmp")).unwrap();
        std::fs::write(&replaced, b"after!").unwrap();
        assert!(playlist.select(1));
        let result = playlist.reconcile_from_scan(scan(), Some(&edited), 0);
        assert_eq!(result.selected_path.as_deref(), Some(edited.as_path()));
        assert!(!playlist.outside_filter());
        assert_eq!(playlist.rating_for_path(&edited), RatingState::Loading);
        assert_eq!(playlist.rating_for_path(&replaced), RatingState::Loading);
        assert_eq!(playlist.visible_projection(), &[0]);
        assert!(playlist.needs_rating_discovery());

        playlist.set_discovered_ratings(&[
            (edited, RatingState::Unrated),
            (replaced, RatingState::Rated(stars)),
        ]);
        assert_eq!(playlist.visible_projection(), &[0, 2]);
        assert!(!playlist.needs_rating_discovery());
        assert_eq!(
            playlist.set_filter(RatingFilter::AtLeast(stars)),
            FilterSelection::Select(2)
        );
    }

    #[test]
    fn membership_reconcile_marks_new_files_loading_and_follows_path() {
        let mut playlist = rated_playlist(4);
        let result = playlist.reconcile(vec![path(7), path(4), path(0)], vec![None; 3], None, 0);

        assert_eq!(playlist.index, 1);
        assert_eq!(playlist.rating_for_path(&path(7)), RatingState::Loading);
        assert_eq!(
            playlist.rating_for_path(&path(4)),
            RatingState::Rated(Rating::new(5).unwrap())
        );
        assert_eq!(result.added, 1);
        assert_eq!(
            result.removed,
            vec![path(1), path(2), path(3), path(5), path(6)]
        );
        assert_eq!(result.selected_path, Some(path(4)));
        assert!(!result.followed_rename);
    }

    #[test]
    fn membership_reconcile_keeps_nearby_selection_when_preferred_left() {
        let mut playlist = rated_playlist(4);
        let result = playlist.reconcile(
            vec![path(0), path(1), path(2), path(3), path(5), path(6)],
            vec![None; 6],
            Some(&path(4)),
            0,
        );
        assert_eq!(playlist.files[playlist.index], path(5));
        assert_eq!(result.removed, vec![path(4)]);
        assert!(!result.followed_rename);
        assert_eq!(result.selected_path, Some(path(5)));
    }

    #[cfg(windows)]
    #[test]
    fn membership_reconcile_keeps_a_windows_file_when_only_the_case_changes() {
        let opened = PathBuf::from(r"C:\Album\Photo.JPG");
        let listed = PathBuf::from(r"c:\album\photo.jpg");
        let mut playlist = Playlist::new(vec![opened.clone()], 0);
        let rated = RatingState::Rated(Rating::new(4).unwrap());
        assert!(playlist.set_rating(&opened, rated));
        let result = playlist.reconcile(vec![listed.clone()], vec![None], Some(&opened), 0);
        assert_eq!(playlist.index, 0);
        assert_eq!(playlist.files, vec![listed.clone()]);
        assert_eq!(playlist.rating_for_path(&listed), rated);
        assert_eq!(result.selected_path, Some(listed));
        assert_eq!(result.removed, [] as [std::path::PathBuf; 0]);
        assert_eq!(result.added, 0);
        assert!(!result.followed_rename);
        assert!(playlist.contains_catalog_path(&opened));
    }

    #[cfg(windows)]
    #[test]
    fn remove_paths_drops_a_windows_case_variant() {
        let opened = PathBuf::from(r"C:\Album\Photo.JPG");
        let listed = PathBuf::from(r"c:\album\photo.jpg");
        let other = PathBuf::from(r"c:\album\other.png");
        let mut playlist = Playlist::new(vec![listed.clone(), other.clone()], 0);
        let rated = RatingState::Rated(Rating::new(4).unwrap());
        assert!(playlist.set_rating(&opened, rated));
        assert_eq!(playlist.rating_for_path(&opened), rated);
        assert_eq!(playlist.catalog_index_of(&opened), Some(0));
        playlist.remove_paths(std::slice::from_ref(&opened), 0);
        assert_eq!(playlist.files, vec![other]);
    }

    #[test]
    fn membership_reconcile_empty_catalog_reports_every_removed_path() {
        let mut playlist = Playlist::new((0..3).map(path).collect(), 1);
        let result = playlist.reconcile(Vec::new(), Vec::new(), Some(&path(1)), 0);
        assert_eq!(playlist.files, [] as [std::path::PathBuf; 0]);
        assert_eq!(result.removed, vec![path(0), path(1), path(2)]);
        assert_eq!(result.added, 0);
        assert_eq!(result.selected_path, None);
    }

    #[test]
    fn membership_reconcile_fills_an_empty_catalog() {
        let mut playlist = Playlist::new(Vec::new(), 0);
        let result = playlist.reconcile(
            vec![path(0), path(1), path(2)],
            vec![None; 3],
            Some(&path(9)),
            0,
        );
        assert_eq!(playlist.files, vec![path(0), path(1), path(2)]);
        assert_eq!(playlist.index, 0);
        assert_eq!(result.added, 3);
        assert_eq!(result.removed, Vec::<PathBuf>::new());
        assert_eq!(result.selected_path, Some(path(0)));
        assert!(!result.followed_rename);
    }

    #[test]
    fn presented_path_rating_is_independent_of_selected_index() {
        let playlist = rated_playlist(4);
        assert_eq!(
            playlist.rating_for_path(&path(2)),
            RatingState::Rated(Rating::new(4).unwrap())
        );
        assert_eq!(
            playlist.current_rating(),
            RatingState::Rated(Rating::new(5).unwrap())
        );
        assert_eq!(
            playlist.rating_for_path(std::path::Path::new("missing.jpg")),
            RatingState::Loading
        );
        assert_eq!(
            playlist.rating_for_known_path(std::path::Path::new("missing.jpg")),
            None
        );
    }

    #[test]
    fn provenance_iteration_visits_a_maximum_size_playlist_once_in_order() {
        let files = (0..100_000)
            .map(|index| PathBuf::from(format!("image-{index}.jpg")))
            .collect::<Vec<_>>();
        let playlist = Playlist::new(files, 0);
        let mut expected = 0_usize;

        for (path, provenance) in playlist.files_with_provenance() {
            assert_eq!(path, PathBuf::from(format!("image-{expected}.jpg")));
            assert!(provenance.is_none());
            expected += 1;
        }

        assert_eq!(expected, 100_000);
    }

    #[test]
    fn scanned_playlist_preserves_provenance_and_clamps_its_selection() {
        let workspace = TempWorkspace::new("playlist_scan_provenance").unwrap();
        let first = workspace.path().join("image-2.jpg");
        let second = workspace.path().join("image-10.jpg");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        let entries = crate::fs::scan_image_entries_while(workspace.path(), || true).unwrap();

        let mut playlist = Playlist::from_scan(entries, usize::MAX);

        assert_eq!(
            playlist
                .files
                .iter()
                .filter_map(|path| path.file_name())
                .collect::<Vec<_>>(),
            ["image-2.jpg", "image-10.jpg"]
        );
        assert_eq!(playlist.index, 1);
        assert_eq!(playlist.filter(), RatingFilter::All);
        assert!(playlist.has_loading_ratings());
        let scanned_first = playlist.files[0].clone();
        let scanned_second = playlist.files[1].clone();
        assert!(playlist.scan_provenance(&scanned_first).is_some());
        assert!(playlist.scan_provenance(&scanned_second).is_some());
        assert!(!playlist.set_scan_provenance(PathBuf::from("missing.jpg").as_path(), None));
        assert!(playlist.set_scan_provenance(&scanned_first, None));
        let entries = playlist.filmstrip_entries(&HashSet::from([scanned_first.clone()]));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, scanned_second);
        assert!(entries[0].1 == playlist.scan_provenance(&scanned_second));
        assert!(playlist.scan_provenance(&scanned_first).is_none());
        assert!(playlist.scan_provenance(&scanned_second).is_some());
    }

    #[test]
    fn sorting_preserves_selection_ratings_and_filter_projection() {
        let workspace = TempWorkspace::new("playlist_sort").unwrap();
        let older = workspace.path().join("image-2.jpg");
        let newer = workspace.path().join("image-10.jpg");
        std::fs::write(&older, b"older").unwrap();
        std::fs::write(&newer, b"newer").unwrap();
        let now = std::time::SystemTime::now();
        std::fs::File::options()
            .write(true)
            .open(&older)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new().set_modified(now - std::time::Duration::from_mins(2)),
            )
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&newer)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(now))
            .unwrap();
        let entries = crate::fs::scan_image_entries_while(workspace.path(), || true).unwrap();
        let mut playlist = Playlist::from_scan(entries, 0);
        let scanned_older = playlist.files[0].clone();
        let scanned_newer = playlist.files[1].clone();
        playlist.set_rating(&scanned_older, RatingState::Unrated);
        playlist.set_rating(&scanned_newer, RatingState::Rated(Rating::new(5).unwrap()));
        playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap()));

        playlist.sort(crate::fs::FolderSort::Latest);

        assert_eq!(
            playlist.files,
            [scanned_newer.clone(), scanned_older.clone()]
        );
        assert_eq!(playlist.files[playlist.index], scanned_older);
        assert_eq!(playlist.visible_indices, [0]);
        assert_eq!(
            playlist.rating_for_path(&scanned_newer),
            RatingState::Rated(Rating::new(5).unwrap())
        );
    }

    #[test]
    fn empty_playlist_operations_are_total_and_non_mutating() {
        let mut playlist = Playlist::new(Vec::new(), usize::MAX);
        let threshold = RatingFilter::AtLeast(Rating::new(5).unwrap());

        assert_eq!(playlist.current_rating(), RatingState::Loading);
        assert_eq!(playlist.catalog_index(), None);
        assert_eq!(playlist.catalog_position(), None);
        assert!(!playlist.has_loading_ratings());
        assert_eq!(playlist.visible_position(), None);
        assert_eq!(playlist.set_filter(threshold), FilterSelection::Empty);
        assert!(!playlist.empty_filter_can_show_all());
        assert_eq!(playlist.show_all(), FilterSelection::Empty);
        assert!(!playlist.empty_filter_can_show_all());
        assert_eq!(playlist.navigation_target(1), None);
        assert_eq!(playlist.navigation_target(0), None);
        assert!(!playlist.dismiss_outside_filter());
        assert!(!playlist.select(0));
        assert!(!playlist.set_rating(PathBuf::from("missing.jpg").as_path(), RatingState::Unrated));
        assert_eq!(playlist.visible_catalog_range(), [] as [usize; 0]);
        assert_eq!(
            playlist.visible_neighbor_paths(Heading::Forward, 4, 4),
            [] as [std::path::PathBuf; 0]
        );
    }

    #[test]
    fn catalog_position_never_invents_an_entry() {
        assert_eq!(Playlist::new(vec![path(0)], 9).catalog_index(), Some(0));
        assert_eq!(Playlist::new(Vec::new(), 0).catalog_index(), None);
        assert_eq!(
            Playlist::new(vec![path(0)], 9).catalog_position(),
            Some((1, 1))
        );
        assert_eq!(
            Playlist::new(vec![path(0), path(1), path(2)], 1).catalog_position(),
            Some((2, 3))
        );
        assert_eq!(Playlist::new(Vec::new(), 0).catalog_position(), None);
    }

    #[test]
    fn removing_the_last_filtered_match_leaves_an_explicit_empty_projection() {
        let mut playlist = rated_playlist(4);
        playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap()));
        playlist.remove_paths(&[path(4)], 4);

        assert_eq!(playlist.visible_len(), 0);
        assert!(playlist.empty_filter_can_show_all());
        assert!(!playlist.files.contains(&path(4)));
    }

    #[test]
    fn insertion_removal_and_filter_recovery_keep_parallel_state_aligned() {
        let mut playlist = rated_playlist(1);
        let threshold = RatingFilter::AtLeast(Rating::new(4).unwrap());
        assert_eq!(playlist.set_filter(threshold), FilterSelection::Select(2));
        playlist.index = 2;
        assert_eq!(playlist.show_all(), FilterSelection::Select(1));
        assert!(playlist.select(1));

        assert_eq!(playlist.set_filter(threshold), FilterSelection::Select(2));
        assert!(playlist.select(2));
        playlist.insert_path(
            0,
            path(99),
            RatingState::Rated(Rating::new(5).unwrap()),
            None,
        );
        assert_eq!(playlist.index, 3);
        assert_eq!(playlist.files[playlist.index], path(2));
        assert_eq!(
            playlist.current_rating(),
            RatingState::Rated(Rating::new(4).unwrap())
        );

        playlist.index = 4;
        playlist.remove_paths(&[path(0), path(1)], 4);
        assert_eq!(
            playlist.files,
            [path(99), path(2), path(3), path(4), path(5), path(6)]
        );
        assert_eq!(playlist.files[playlist.index], path(4));
        assert_eq!(
            playlist.current_rating(),
            RatingState::Rated(Rating::new(5).unwrap())
        );
        assert_eq!(playlist.provenance.len(), playlist.files.len());
        assert_eq!(playlist.ratings.len(), playlist.files.len());
    }

    #[test]
    fn repeating_the_same_filter_keeps_an_explicit_outside_photo() {
        let mut playlist = rated_playlist(2);
        let filter = RatingFilter::AtLeast(Rating::new(4).unwrap());
        assert_eq!(playlist.set_filter(filter), FilterSelection::Stay);
        assert!(playlist.set_rating(&path(2), RatingState::Rated(Rating::new(3).unwrap())));
        assert!(playlist.outside_filter());
        assert_eq!(playlist.set_filter(filter), FilterSelection::Stay);
        assert!(playlist.outside_filter());
        assert_eq!(playlist.index, 2);
        assert!(playlist.set_rating(&path(0), RatingState::Unrated));
        assert!(playlist.outside_filter());
        assert_eq!(playlist.index, 2);
    }

    #[test]
    fn pending_overview_requires_unchanged_slots_and_no_confirmed_nonmatch() {
        let paths = [path(0), path(1), path(2)];
        let mut playlist = Playlist::new(paths.to_vec(), 0);
        let slots = || {
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| (i, Some(p.as_path())))
        };
        assert!(!playlist.overview_awaits_ratings(slots()));
        playlist.set_filter(RatingFilter::Unrated);
        assert!(playlist.overview_awaits_ratings(slots()));
        playlist.set_rating(&paths[0], RatingState::Unrated);
        assert!(playlist.overview_awaits_ratings(slots().take(2)));
        assert!(!playlist.overview_awaits_ratings([(1, Some(paths[0].as_path()))]));
        assert!(!playlist.overview_awaits_ratings([(1, None)]));
        playlist.set_rating(&paths[2], RatingState::Rated(Rating::new(4).unwrap()));
        assert!(!playlist.overview_awaits_ratings(slots()));
        playlist.set_rating(&paths[1], RatingState::Unrated);
        assert!(!playlist.overview_awaits_ratings(slots().take(2)));
    }

    #[test]
    fn discovery_applies_the_filter_after_ratings_leave_loading() {
        let filter = RatingFilter::AtLeast(Rating::new(4).unwrap());
        let mut playlist = Playlist::new((0..3).map(path).collect(), 1);
        assert_eq!(playlist.set_filter(filter), FilterSelection::Empty);
        assert!(!playlist.outside_filter());
        playlist.set_discovered_ratings(&[
            (path(0), RatingState::Rated(Rating::new(5).unwrap())),
            (path(1), RatingState::Rated(Rating::new(1).unwrap())),
            (path(2), RatingState::Rated(Rating::new(5).unwrap())),
        ]);
        assert!(!playlist.outside_filter());
        assert_eq!(playlist.set_filter(filter), FilterSelection::Select(2));

        let mut none = Playlist::new((0..3).map(path).collect(), 1);
        assert_eq!(none.set_filter(filter), FilterSelection::Empty);
        none.set_discovered_ratings(&[
            (path(0), RatingState::Unrated),
            (path(1), RatingState::Rated(Rating::new(2).unwrap())),
            (path(2), RatingState::Unrated),
        ]);
        assert_eq!(none.set_filter(filter), FilterSelection::Empty);
        assert!(none.empty_filter_can_show_all());
        assert!(!none.outside_filter());
    }

    #[test]
    fn filtered_selection_keeps_the_show_all_anchor() {
        let mut playlist = rated_playlist(1);
        let filter = RatingFilter::AtLeast(Rating::new(4).unwrap());
        assert_eq!(playlist.set_filter(filter), FilterSelection::Select(2));
        assert!(playlist.select(2));
        assert_eq!(playlist.show_all(), FilterSelection::Select(1));

        let mut browsing = rated_playlist(0);
        assert!(browsing.select(3));
        assert_eq!(browsing.show_all(), FilterSelection::Stay);
        assert_eq!(browsing.index, 3);
    }

    #[test]
    fn inserting_before_the_anchor_keeps_show_all_on_the_same_photo() {
        let mut playlist = rated_playlist(1);
        assert_eq!(
            playlist.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap())),
            FilterSelection::Select(2)
        );
        assert!(playlist.select(2));
        playlist.insert_path(0, path(99), RatingState::Unrated, None);
        assert_eq!(playlist.files[playlist.index], path(2));
        assert_eq!(playlist.show_all(), FilterSelection::Select(2));
        assert!(playlist.select(2));
        assert_eq!(playlist.files[playlist.index], path(1));
    }

    #[test]
    fn reconcile_preserves_outside_filter_when_no_entries_match_filter() {
        let mut playlist = Playlist::new(vec![path(0), path(1)], 0);
        playlist.set_rating(&path(0), RatingState::Rated(Rating::new(5).unwrap()));
        playlist.set_rating(&path(1), RatingState::Unrated);
        assert_eq!(
            playlist.set_filter(RatingFilter::AtLeast(Rating::new(4).unwrap())),
            FilterSelection::Stay
        );
        // Rating the last matching photo down leaves visible_indices empty with outside_filter=true.
        playlist.set_rating(&path(0), RatingState::Rated(Rating::new(1).unwrap()));
        assert_eq!(playlist.visible_indices, [] as [usize; 0]);
        assert!(playlist.outside_filter);
        assert!(!playlist.empty_filter_can_show_all());

        // An external folder reconcile adding an unrated file must keep outside_filter=true.
        let reconcile = playlist.reconcile(vec![path(0), path(1), path(2)], vec![None; 3], None, 0);
        assert_eq!(reconcile.selected_path, Some(path(0)));
        assert!(playlist.outside_filter);
        assert!(!playlist.empty_filter_can_show_all());
    }

    #[test]
    fn needs_rating_discovery_stays_false_when_filter_is_all() {
        let mut playlist = Playlist::new(vec![path(0), path(1)], 0);
        assert!(playlist.has_loading_ratings());
        assert!(!playlist.needs_rating_discovery());

        playlist.set_filter(RatingFilter::AtLeast(Rating::new(1).unwrap()));
        assert!(playlist.needs_rating_discovery());

        playlist.set_rating(&path(0), RatingState::Unrated);
        playlist.set_rating(&path(1), RatingState::Unrated);
        assert!(!playlist.needs_rating_discovery());
    }

    #[test]
    fn reconcile_followed_rename_requires_exact_source_target_pair() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let a_old = root.join("a_old.jpg");
        let b_old = root.join("b_old.jpg");
        std::fs::write(&a_old, b"photo-a").unwrap();
        std::fs::write(&b_old, b"photo-b").unwrap();

        let entries_before = crate::fs::scan_image_entries_while(&root, || true).unwrap();
        let mut playlist = Playlist::from_scan(entries_before.clone(), 0);
        let mut playlist_match = Playlist::from_scan(entries_before, 0);
        playlist_match.set_rating(&a_old, RatingState::Unrated);
        assert_eq!(playlist.files[playlist.index], a_old);

        let a_new = root.join("a_new.jpg");
        let b_new = root.join("b_new.jpg");
        std::fs::rename(&a_old, &a_new).unwrap();
        std::fs::write(&a_new, b"edited photo-a").unwrap();
        std::fs::rename(&b_old, &b_new).unwrap();
        let entries_after = crate::fs::scan_image_entries_while(&root, || true).unwrap();

        // Preferred explicitly picks b_new even though a_old was selected before:
        // a_old -> a_new and b_old -> b_new are distinct rename pairs, so
        // selecting b_new must NOT report followed_rename for a_old.
        let mismatch = playlist.reconcile_from_scan(entries_after.clone(), Some(&b_new), 0);
        assert_eq!(mismatch.selected_path.as_deref(), Some(b_new.as_path()));
        assert!(!mismatch.followed_rename);

        // When a_old follows its own renamed target a_new, followed_rename is true.
        let matched = playlist_match.reconcile_from_scan(entries_after, None, 0);
        assert_eq!(matched.selected_path.as_deref(), Some(a_new.as_path()));
        assert!(matched.followed_rename);
        assert_eq!(playlist_match.rating_for_path(&a_new), RatingState::Loading);
    }

    #[cfg(windows)]
    #[test]
    fn windows_case_only_rename_preserves_outside_filter_when_visible_is_empty() {
        let lower = PathBuf::from(r"C:\photos\photo.jpg");
        let upper = PathBuf::from(r"C:\photos\PHOTO.JPG");
        let mut playlist = Playlist::new(vec![lower.clone()], 0);
        playlist.set_rating(&lower, RatingState::Rated(Rating::new(5).unwrap()));
        assert_eq!(
            playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap())),
            FilterSelection::Stay
        );
        playlist.set_rating(&lower, RatingState::Rated(Rating::new(3).unwrap()));
        assert_eq!(playlist.visible_indices, [] as [usize; 0]);
        assert!(playlist.outside_filter);

        let reconcile = playlist.reconcile(vec![upper.clone()], vec![None], None, 0);
        assert_eq!(reconcile.selected_path.as_deref(), Some(upper.as_path()));
        assert!(playlist.outside_filter);
        assert!(!playlist.empty_filter_can_show_all());
    }

    #[test]
    fn raw_jpeg_pairing_matches_exact_stems_and_keeps_ambiguous_or_solo_files_visible() {
        let files = vec![
            PathBuf::from("/shoot/IMG_0001.JPG"),
            PathBuf::from("/shoot/IMG_0001.CR3"),
            PathBuf::from("/shoot/IMG_0002.jpeg"),
            PathBuf::from("/shoot/IMG_0002.arw"),
            PathBuf::from("/shoot/solo.jpg"),
            PathBuf::from("/shoot/raw_only.nef"),
            // Ambiguous: two RAW files share one stem with a JPEG -> keep all visible.
            PathBuf::from("/shoot/double_raw.jpg"),
            PathBuf::from("/shoot/double_raw.cr2"),
            PathBuf::from("/shoot/double_raw.dng"),
            // Ambiguous: two JPEGs share one stem with a RAW -> keep all visible.
            PathBuf::from("/shoot/double_jpg.jpg"),
            PathBuf::from("/shoot/double_jpg.jpeg"),
            PathBuf::from("/shoot/double_jpg.orf"),
            // Case difference in stem: distinct on Unix, paired on case-insensitive folders.
            PathBuf::from("/shoot/CaseShot.jpg"),
            PathBuf::from("/shoot/caseshot.raf"),
        ];

        let sensitive = compute_raw_jpeg_pairs_with_case(&files, false);
        assert_eq!(sensitive.hidden_count(), 2);
        assert_eq!(sensitive.paired_raw_index(0), Some(1));
        assert_eq!(sensitive.paired_jpeg_index(1), Some(0));
        assert_eq!(sensitive.paired_raw_index(2), Some(3));
        assert!(!sensitive.is_hidden_raw(5));
        assert!(!sensitive.is_hidden_raw(7));
        assert!(!sensitive.is_hidden_raw(8));
        assert!(!sensitive.is_hidden_raw(11));
        assert!(!sensitive.is_hidden_raw(13));

        let insensitive = compute_raw_jpeg_pairs_with_case(&files, true);
        assert_eq!(insensitive.hidden_count(), 3);
        assert_eq!(insensitive.paired_raw_index(12), Some(13));
    }

    #[test]
    fn disabling_pairs_drops_the_index_and_reenabling_uses_current_membership() {
        let paths = ["a.jpg", "a.arw", "a.raf", "b.jpg", "b.raf"].map(PathBuf::from);
        let mut playlist = Playlist::new(paths.to_vec(), 3);
        assert_eq!(playlist.pairing.hidden_count(), 0);
        playlist.set_pair_raw_jpeg(true);
        assert_eq!(playlist.visible_projection(), &[0, 1, 2, 3]);
        playlist.set_pair_raw_jpeg(false);
        assert_eq!(playlist.pairing.hidden_count(), 0);
        playlist.remove_paths(&paths[2..3], 2);
        playlist.insert_path(0, PathBuf::from("b.jpeg"), RatingState::Unrated, None);
        assert_eq!(playlist.pairing.hidden_count(), 0);
        assert_eq!(playlist.visible_projection(), &[0, 1, 2, 3, 4]);
        playlist.set_pair_raw_jpeg(true);
        assert_eq!(playlist.visible_projection(), &[0, 1, 3, 4]);
        assert_eq!(
            playlist.raw_twin_for_path(&paths[0]),
            Some(paths[1].as_path())
        );
        assert_eq!(playlist.raw_twin_for_path(&paths[3]), None);
    }

    #[test]
    fn redraw_metadata_follows_pairing_filters_and_membership_changes() {
        let paths = ["a.raf", "a.jpg", "b.raf", "b.jpg"].map(PathBuf::from);
        let mut playlist = Playlist::new(paths.to_vec(), 3);
        let stars = RatingState::Rated(Rating::new(4).unwrap());
        playlist.set_discovered_ratings(&[
            (paths[1].clone(), stars),
            (paths[3].clone(), RatingState::Unrated),
        ]);
        assert_eq!(playlist.raw_twin_for_path(&paths[3]), None);
        playlist.set_pair_raw_jpeg(true);
        assert_eq!(
            playlist.set_filter(RatingFilter::Unrated),
            FilterSelection::Stay
        );
        assert_eq!(playlist.visible_projection(), &[3]);
        assert_eq!(playlist.catalog_position(), Some((2, 2)));
        assert_eq!(playlist.rated_count(), 1);
        assert_eq!(playlist.rating_at(1), stars);
        assert_eq!(playlist.rating_at(3), RatingState::Unrated);
        assert_eq!(playlist.rating_at(4), RatingState::Loading);
        assert_eq!(
            playlist.raw_twin_for_path(&paths[3]),
            Some(paths[2].as_path())
        );
        assert_eq!(
            playlist.raw_twin_for_path(&paths[1]),
            Some(paths[0].as_path())
        );
        playlist.remove_paths(&paths[1..2], 3);
        assert_eq!(playlist.rated_count(), 0);
        assert_eq!(playlist.catalog_position(), Some((2, 2)));
        playlist.insert_path(1, paths[1].clone(), stars, None);
        assert_eq!(playlist.rated_count(), 1);
        assert_eq!(playlist.catalog_position(), Some((2, 2)));
        playlist.set_pair_raw_jpeg(false);
        assert_eq!(playlist.catalog_position(), Some((4, 4)));
        let _ = playlist.reconcile(Vec::new(), Vec::new(), None, 0);
        assert_eq!(playlist.rated_count(), 0);
        assert_eq!(playlist.catalog_position(), None);
    }

    #[test]
    fn raw_jpeg_pair_collapse_lets_unrated_filter_converge_to_zero_and_reveals_twin_on_trash() {
        let files = vec![
            PathBuf::from("/shoot/shot1.jpg"),
            PathBuf::from("/shoot/shot1.arw"),
            PathBuf::from("/shoot/shot2.jpg"),
            PathBuf::from("/shoot/shot2.arw"),
            PathBuf::from("/shoot/solo.dng"),
        ];
        let mut playlist = Playlist::new(files.clone(), 1);
        for file in &files {
            playlist.set_rating(file, RatingState::Unrated);
        }
        assert_eq!(playlist.visible_len(), 5);
        assert_eq!(playlist.hidden_raw_twin_count(), 0);
        assert_eq!(playlist.catalog_len_for_display(), 5);

        // Turning pairing ON while positioned on shot1.arw moves selection to shot1.jpg.
        assert_eq!(playlist.set_pair_raw_jpeg(true), FilterSelection::Select(0));
        assert!(playlist.select(0));
        assert_eq!(playlist.hidden_raw_twin_count(), 2);
        assert_eq!(playlist.visible_len(), 3);
        assert_eq!(playlist.catalog_len_for_display(), 3);
        assert_eq!(playlist.catalog_position(), Some((1, 3)));
        assert_eq!(
            playlist.raw_twin_for_catalog_index(0),
            Some(Path::new("/shoot/shot1.arw"))
        );
        assert_eq!(playlist.raw_twin_for_catalog_index(4), None);

        // Navigation skips hidden RAW twins (0 -> 2 -> 4).
        assert_eq!(playlist.navigation_target(1), Some(2));
        assert!(playlist.select(2));
        assert_eq!(playlist.catalog_position(), Some((2, 3)));
        assert_eq!(playlist.navigation_target(1), Some(4));

        // Rating both paired JPEGs leaves only the RAW-only frame unrated.
        playlist.set_rating(&files[0], RatingState::Rated(Rating::new(5).unwrap()));
        playlist.set_rating(&files[2], RatingState::Rated(Rating::new(4).unwrap()));
        assert_eq!(playlist.rated_count(), 2);
        assert_eq!(
            playlist.set_filter(RatingFilter::Unrated),
            FilterSelection::Select(4)
        );
        assert_eq!(playlist.visible_projection(), &[4]);

        // In a pure RAW+JPEG folder (remove solo.dng), Unrated converges to zero.
        playlist.remove_paths(&[files[4].clone()], 4);
        assert_eq!(playlist.visible_len(), 0);
        assert_eq!(playlist.rated_count(), 2);
        assert_eq!(playlist.catalog_len_for_display(), 2);

        // Show all, then trash shot1.jpg (Option A): shot1.arw immediately surfaces in place!
        let _ = playlist.show_all();
        assert!(playlist.select(0));
        playlist.remove_paths(&[files[0].clone()], 0);
        assert_eq!(playlist.files[playlist.index], files[1]);
        assert_eq!(playlist.hidden_raw_twin_count(), 1);
        assert_eq!(playlist.visible_len(), 2);
        assert_eq!(playlist.raw_twin_for_catalog_index(0), None);

        // Undo Trash restores shot1.jpg at index 0 and re-pairs shot1.arw.
        playlist.insert_path(
            0,
            files[0].clone(),
            RatingState::Rated(Rating::new(5).unwrap()),
            None,
        );
        assert_eq!(playlist.hidden_raw_twin_count(), 2);
        assert_eq!(playlist.visible_len(), 2);
        assert_eq!(
            playlist.raw_twin_for_catalog_index(0),
            Some(Path::new("/shoot/shot1.arw"))
        );

        // Turning pairing OFF returns to the full 4-file catalog.
        assert_eq!(playlist.set_pair_raw_jpeg(false), FilterSelection::Stay);
        assert_eq!(playlist.visible_len(), 4);
        assert_eq!(playlist.hidden_raw_twin_count(), 0);
    }

    #[test]
    fn show_all_redirects_empty_anchor_away_from_hidden_raw_twin() {
        let files = vec![
            PathBuf::from("/shoot/a.jpg"),
            PathBuf::from("/shoot/a.arw"),
            PathBuf::from("/shoot/b.jpg"),
        ];
        // Start on a.arw (index 1) with pairing off.
        let mut playlist = Playlist::new(files, 1);
        assert_eq!(
            playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap())),
            FilterSelection::Empty
        );
        // Turn pairing on while filtered with empty projection; empty_anchor is still 1 (a.arw).
        assert_eq!(playlist.set_pair_raw_jpeg(true), FilterSelection::Empty);
        assert!(playlist.is_hidden_raw_twin(1));
        assert_eq!(playlist.resolve_visible_pair_index(1), 0);
        // Even if selection moved away (to b.jpg) while filtered, returning to All must
        // redirect empty_anchor to a.jpg (0), never the hidden RAW twin a.arw (1).
        assert!(playlist.select(2));
        assert_eq!(playlist.show_all(), FilterSelection::Select(0));
        assert_eq!(playlist.empty_anchor, 0);
    }

    #[test]
    fn reconcile_and_insert_redirect_hidden_raw_twins_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let arw = root.join("shot.arw");
        let jpg = root.join("shot.jpg");
        std::fs::write(&arw, b"raw-bytes").unwrap();
        let entries_before = crate::fs::scan_image_entries_while(&root, || true).unwrap();

        // Start with only the RAW file and pairing enabled.
        let mut playlist = Playlist::from_scan(entries_before, 0);
        assert_eq!(playlist.set_pair_raw_jpeg(true), FilterSelection::Stay);
        assert_eq!(playlist.resolve_visible_pair_index(0), 0);

        // When the matching JPEG appears on scan refresh, reconcile redirects to it.
        std::fs::write(&jpg, b"jpg-bytes").unwrap();
        let entries_after = crate::fs::scan_image_entries_while(&root, || true).unwrap();
        let reconcile = playlist.reconcile_from_scan(entries_after, Some(&arw), 0);
        assert_eq!(reconcile.selected_path, Some(jpg.clone()));
        assert!(!reconcile.followed_rename);
        assert!(reconcile.paired_redirect);
        assert_eq!(playlist.index, 1);
        assert!(playlist.is_hidden_raw_twin(0));

        // Removing the JPEG surfaces the RAW twin at index 0.
        playlist.remove_paths(std::slice::from_ref(&jpg), 1);
        assert_eq!(playlist.files[playlist.index], arw);
        assert!(!playlist.is_hidden_raw_twin(0));

        // Re-inserting the JPEG (e.g. reverted Trash) re-hides the RAW twin at index 0.
        playlist.insert_path(1, jpg.clone(), RatingState::Unrated, None);
        assert!(playlist.is_hidden_raw_twin(0));
        assert_eq!(playlist.resolve_visible_pair_index(0), 1);
        assert_eq!(playlist.files[playlist.resolve_visible_pair_index(0)], jpg);
    }

    #[test]
    fn reconcile_rename_onto_paired_twin_reports_paired_redirect() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let old_raw = root.join("old_name.arw");
        let new_raw = root.join("shot.arw");
        let jpg = root.join("shot.jpg");
        std::fs::write(&old_raw, b"raw-bytes").unwrap();
        std::fs::write(&jpg, b"jpg-bytes").unwrap();
        let before = crate::fs::scan_image_entries_while(&root, || true).unwrap();

        let mut playlist = Playlist::from_scan(before, 0);
        assert_eq!(playlist.files[playlist.index], old_raw);
        assert_eq!(playlist.set_pair_raw_jpeg(true), FilterSelection::Stay);

        // Renaming old_name.arw onto shot.arw pairs it with existing shot.jpg.
        std::fs::rename(&old_raw, &new_raw).unwrap();
        let after = crate::fs::scan_image_entries_while(&root, || true).unwrap();
        let reconcile = playlist.reconcile_from_scan(after, Some(&old_raw), 0);
        assert_eq!(reconcile.selected_path, Some(jpg.clone()));
        assert!(!reconcile.followed_rename);
        assert!(reconcile.paired_redirect);
        assert_eq!(playlist.files[playlist.index], jpg);
    }

    #[test]
    fn resolve_active_pair_index_stays_in_active_filter_when_matches_exist() {
        let files = vec![
            PathBuf::from("/shoot/a.jpg"),
            PathBuf::from("/shoot/a.arw"),
            PathBuf::from("/shoot/b.jpg"),
        ];
        let mut playlist = Playlist::new(files.clone(), 1);
        playlist.set_rating(&files[0], RatingState::Unrated);
        playlist.set_rating(&files[1], RatingState::Rated(Rating::new(5).unwrap()));
        playlist.set_rating(&files[2], RatingState::Rated(Rating::new(5).unwrap()));
        assert_eq!(
            playlist.set_filter(RatingFilter::AtLeast(Rating::new(5).unwrap())),
            FilterSelection::Stay
        );
        // Turning pairing on hides a.arw (1); its JPEG a.jpg (0) is unrated so
        // resolve_active_pair_index picks visible match b.jpg (2).
        assert_eq!(playlist.set_pair_raw_jpeg(true), FilterSelection::Select(2));
        assert!(playlist.is_hidden_raw_twin(1));
        assert_eq!(playlist.resolve_active_pair_index(1), 2);
        // Non-hidden entries stay pinned even if outside the filter.
        assert_eq!(playlist.resolve_active_pair_index(0), 0);
    }
}

//! Pure physical-size print layout, multi-photo sheet arrangement, printer
//! geometry recheck, and source pixel preparation.
//!
//! All coordinates use PostScript points (72 points per inch) and top-left
//! origin unless explicitly converted at the PDF or device boundary. This
//! module stays 100% pure Rust with no windowing, printer spooler, or global state.

use crate::color::WorkingColorEncoding;
use crate::decode::DecodedImage;
use crate::edit::Rect;
use crate::error::Error;

/// Exact PostScript points per inch.
pub const POINTS_PER_INCH: f64 = 72.0;

/// Exact millimeters per inch.
pub const MM_PER_INCH: f64 = 25.4;

/// Default printable margin for small photo card stocks (0.125 in).
pub const DEFAULT_PHOTO_MARGIN_PT: f64 = 9.0;

/// Default printable margin for general sheet stocks (0.25 in).
pub const DEFAULT_SHEET_MARGIN_PT: f64 = 18.0;

/// Default gap between tiles on a multi-photo sheet (0.1 in).
pub const DEFAULT_MULTI_GAP_PT: f64 = 7.2;

/// Outward clearance needed around tiles for corner trim marks (0.125 in per side).
pub const TRIM_MARK_CLEARANCE_PT: f64 = 9.0;

/// Offset from tile corner before drawing a trim mark.
const TRIM_MARK_OFFSET_PT: f64 = 3.0;

/// Length of each trim mark tick.
const TRIM_MARK_LENGTH_PT: f64 = 6.0;

/// Maximum number of photos arranged on one print sheet.
pub const MAX_MULTI_PHOTO_TILES: usize = 12;

/// Maximum RGB pixel count allowed for one print tile buffer (64 megapixels).
pub const MAX_PRINT_TILE_PIXELS: u64 = 64 * 1024 * 1024;

/// Maximum custom paper or physical photo edge in points (200 in, PDF 1.4 limit).
pub const MAX_PAPER_EDGE_PT: f64 = 14_400.0;

/// Tolerance used when checking whether the printer dialog changed effective
/// stock dimensions, margins, or printable area.
const GEOMETRY_TOLERANCE_PT: f64 = 0.5;

/// Allow arithmetic roundoff only when fitting content. A half-point
/// difference that looks like driver rounding can clip several device pixels.
const LAYOUT_EPSILON_PT: f64 = 1e-6;

/// User-facing unit for physical print dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeasurementUnit {
    /// Inches (`in`).
    #[default]
    Inches,
    /// Millimeters (`mm`).
    Millimeters,
}

impl MeasurementUnit {
    /// Convert a value in this unit into points.
    #[must_use]
    pub fn to_points(self, value: f64) -> f64 {
        match self {
            Self::Inches => value * POINTS_PER_INCH,
            Self::Millimeters => value * POINTS_PER_INCH / MM_PER_INCH,
        }
    }

    /// Convert points into a value in this unit.
    #[must_use]
    pub fn from_points(self, points: f64) -> f64 {
        match self {
            Self::Inches => points / POINTS_PER_INCH,
            Self::Millimeters => points * MM_PER_INCH / POINTS_PER_INCH,
        }
    }

    /// Change an editable print measurement without reusing rounded display text.
    /// Leave invalid inputs intact so the user can correct them.
    pub(crate) fn convert_field(self, text: &mut String, target: Self) {
        let Some(value) = parse_print_dimension(text) else {
            return;
        };
        if self == target {
            return;
        }
        let converted = target.from_points(self.to_points(value));
        if !converted.is_finite() || converted <= 0.0 {
            return;
        }
        // Hide floating-point noise for ordinary dimensions such as 45.72 mm
        // (1.8 in), but retain full precision for recurring inch fractions.
        let tidy = (converted * 1_000_000.0).round() / 1_000_000.0;
        let output = if (converted - tidy).abs() <= 4.0 * f64::EPSILON * converted {
            tidy
        } else {
            converted
        };
        *text = output.to_string();
    }

    /// Short unit suffix.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Inches => "in",
            Self::Millimeters => "mm",
        }
    }
}

/// Positive dimensions accept the same decimal separators during editing
/// and when returning to custom stock after using a preset.
pub(crate) fn parse_print_dimension(text: &str) -> Option<f64> {
    let value = text.trim().replace(',', ".").parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

/// Paper stock sizes, keeping 4 x 6 in and 10 x 15 cm distinct.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PaperStock {
    /// US 4 x 6 inch photo card (`288 x 432 pt`).
    #[default]
    Photo4x6In,
    /// Metric 100 x 150 mm (10 x 15 cm) photo card (`283.46 x 425.20 pt`).
    Photo10x15Cm,
    /// US 5 x 7 inch photo card (`360 x 504 pt`).
    Photo5x7In,
    /// US 8 x 10 inch photo sheet (`576 x 720 pt`).
    Photo8x10In,
    /// US Letter (`8.5 x 11 in`, `612 x 792 pt`).
    Letter,
    /// ISO A4 (`210 x 297 mm`, `595.28 x 841.89 pt`).
    A4,
    /// ISO A5 (`148 x 210 mm`, `419.53 x 595.28 pt`).
    A5,
    /// Explicit custom sheet dimensions in points.
    Custom {
        /// Portrait width in points.
        width_pt: f64,
        /// Portrait height in points.
        height_pt: f64,
    },
}

impl PaperStock {
    /// Built-in named stock choices.
    pub const PRESETS: [Self; 7] = [
        Self::Photo4x6In,
        Self::Photo10x15Cm,
        Self::Photo5x7In,
        Self::Photo8x10In,
        Self::Letter,
        Self::A4,
        Self::A5,
    ];

    /// Short portrait `(width_pt, height_pt)` in points.
    #[must_use]
    pub fn portrait_points(self) -> (f64, f64) {
        match self {
            Self::Photo4x6In => (4.0 * POINTS_PER_INCH, 6.0 * POINTS_PER_INCH),
            Self::Photo10x15Cm => (
                100.0 * POINTS_PER_INCH / MM_PER_INCH,
                150.0 * POINTS_PER_INCH / MM_PER_INCH,
            ),
            Self::Photo5x7In => (5.0 * POINTS_PER_INCH, 7.0 * POINTS_PER_INCH),
            Self::Photo8x10In => (8.0 * POINTS_PER_INCH, 10.0 * POINTS_PER_INCH),
            Self::Letter => (8.5 * POINTS_PER_INCH, 11.0 * POINTS_PER_INCH),
            Self::A4 => (
                210.0 * POINTS_PER_INCH / MM_PER_INCH,
                297.0 * POINTS_PER_INCH / MM_PER_INCH,
            ),
            Self::A5 => (
                148.0 * POINTS_PER_INCH / MM_PER_INCH,
                210.0 * POINTS_PER_INCH / MM_PER_INCH,
            ),
            Self::Custom {
                width_pt,
                height_pt,
            } => {
                let w = if width_pt.is_finite() && width_pt > 0.0 {
                    width_pt.min(MAX_PAPER_EDGE_PT)
                } else {
                    4.0 * POINTS_PER_INCH
                };
                let h = if height_pt.is_finite() && height_pt > 0.0 {
                    height_pt.min(MAX_PAPER_EDGE_PT)
                } else {
                    6.0 * POINTS_PER_INCH
                };
                (w.min(h), w.max(h))
            }
        }
    }

    /// Validate explicit custom sheet dimensions in points.
    ///
    /// # Errors
    /// Returns [`PrintValidationError::InvalidExactDimensions`] when either
    /// dimension is non-finite, non-positive, or exceeds [`MAX_PAPER_EDGE_PT`].
    pub fn validate_custom_pt(width_pt: f64, height_pt: f64) -> Result<Self, PrintValidationError> {
        if !width_pt.is_finite()
            || !height_pt.is_finite()
            || width_pt <= 0.0
            || height_pt <= 0.0
            || width_pt > MAX_PAPER_EDGE_PT
            || height_pt > MAX_PAPER_EDGE_PT
        {
            return Err(PrintValidationError::InvalidExactDimensions);
        }
        Ok(Self::Custom {
            width_pt,
            height_pt,
        })
    }

    /// Physical page size for the given orientation.
    #[must_use]
    pub fn page_size(self, orientation: PageOrientation) -> PageSizePt {
        let (short_pt, long_pt) = self.portrait_points();
        match orientation {
            PageOrientation::Portrait => PageSizePt {
                width_pt: short_pt,
                height_pt: long_pt,
            },
            PageOrientation::Landscape => PageSizePt {
                width_pt: long_pt,
                height_pt: short_pt,
            },
        }
    }

    /// Default conservative printable area before a printer driver supplies caps.
    #[must_use]
    pub fn default_printable_rect(self, orientation: PageOrientation) -> PrintableRectPt {
        let page = self.page_size(orientation);
        let margin = match self {
            Self::Photo4x6In | Self::Photo10x15Cm => DEFAULT_PHOTO_MARGIN_PT,
            Self::Photo5x7In
            | Self::Photo8x10In
            | Self::Letter
            | Self::A4
            | Self::A5
            | Self::Custom { .. } => DEFAULT_SHEET_MARGIN_PT,
        };
        let margin_x = margin.min((page.width_pt - 1.0).max(0.0) * 0.5);
        let margin_y = margin.min((page.height_pt - 1.0).max(0.0) * 0.5);
        PrintableRectPt {
            left_pt: margin_x,
            top_pt: margin_y,
            width_pt: (page.width_pt - 2.0 * margin_x).max(page.width_pt.min(1.0)),
            height_pt: (page.height_pt - 2.0 * margin_y).max(page.height_pt.min(1.0)),
        }
    }

    /// Preferred unit when displaying this stock by default.
    #[must_use]
    pub const fn preferred_unit(self) -> MeasurementUnit {
        match self {
            Self::Photo10x15Cm | Self::A4 | Self::A5 => MeasurementUnit::Millimeters,
            Self::Photo4x6In
            | Self::Photo5x7In
            | Self::Photo8x10In
            | Self::Letter
            | Self::Custom { .. } => MeasurementUnit::Inches,
        }
    }

    /// Exact Win32 `DMPAPER_*` identifier when a standard constant exists, else `None` (`DMPAPER_USER`).
    #[must_use]
    pub const fn win32_paper_size_id(self) -> Option<i16> {
        match self {
            Self::Letter => Some(1),
            Self::A4 => Some(9),
            Self::A5 => Some(11),
            Self::Photo4x6In
            | Self::Photo10x15Cm
            | Self::Photo5x7In
            | Self::Photo8x10In
            | Self::Custom { .. } => None,
        }
    }

    /// Portrait `(width_tenths_mm, height_tenths_mm)` for Win32 `DEVMODEW`.
    #[must_use]
    pub fn portrait_tenths_mm(self) -> (i16, i16) {
        let (w_pt, h_pt) = self.portrait_points();
        let to_tenths = |pt: f64| {
            let tenths = (pt * MM_PER_INCH / POINTS_PER_INCH * 10.0).round();
            (tenths as i64).clamp(100, i64::from(i16::MAX)) as i16
        };
        (to_tenths(w_pt), to_tenths(h_pt))
    }

    /// Catalog key for the stock label.
    #[must_use]
    pub const fn catalog_label(self) -> &'static str {
        match self {
            Self::Photo4x6In => "4 x 6 in",
            Self::Photo10x15Cm => "10 x 15 cm (100 x 150 mm)",
            Self::Photo5x7In => "5 x 7 in",
            Self::Photo8x10In => "8 x 10 in",
            Self::Letter => "Letter (8.5 x 11 in)",
            Self::A4 => "A4 (210 x 297 mm)",
            Self::A5 => "A5 (148 x 210 mm)",
            Self::Custom { .. } => "Custom paper",
        }
    }
}

/// Page orientation on the physical sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageOrientation {
    /// Short edge horizontal, long edge vertical.
    Portrait,
    /// Long edge horizontal, short edge vertical.
    #[default]
    Landscape,
}

/// Physical page dimensions in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSizePt {
    /// Total width in points.
    pub width_pt: f64,
    /// Total height in points.
    pub height_pt: f64,
}

/// Printable area in points from the top-left of the physical sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintableRectPt {
    /// Left unprintable margin offset in points.
    pub left_pt: f64,
    /// Top unprintable margin offset in points.
    pub top_pt: f64,
    /// Usable printable width in points.
    pub width_pt: f64,
    /// Usable printable height in points.
    pub height_pt: f64,
}

impl PrintableRectPt {
    /// Right printable boundary in points.
    #[must_use]
    pub fn right_pt(self) -> f64 {
        self.left_pt + self.width_pt
    }

    /// Bottom printable boundary in points.
    #[must_use]
    pub fn bottom_pt(self) -> f64 {
        self.top_pt + self.height_pt
    }

    /// Right unprintable margin in points given `page`.
    #[must_use]
    pub fn right_margin_pt(self, page: PageSizePt) -> f64 {
        (page.width_pt - self.right_pt()).max(0.0)
    }

    /// Bottom unprintable margin in points given `page`.
    #[must_use]
    pub fn bottom_margin_pt(self, page: PageSizePt) -> f64 {
        (page.height_pt - self.bottom_pt()).max(0.0)
    }

    fn contains_point(self, x: f64, y: f64) -> bool {
        x >= self.left_pt - LAYOUT_EPSILON_PT
            && y >= self.top_pt - LAYOUT_EPSILON_PT
            && x <= self.right_pt() + LAYOUT_EPSILON_PT
            && y <= self.bottom_pt() + LAYOUT_EPSILON_PT
    }

    /// Whether `self` matches `other` within printer tolerance.
    #[must_use]
    pub fn approx_eq(self, other: Self) -> bool {
        (self.left_pt - other.left_pt).abs() <= GEOMETRY_TOLERANCE_PT
            && (self.top_pt - other.top_pt).abs() <= GEOMETRY_TOLERANCE_PT
            && (self.width_pt - other.width_pt).abs() <= GEOMETRY_TOLERANCE_PT
            && (self.height_pt - other.height_pt).abs() <= GEOMETRY_TOLERANCE_PT
    }
}

/// Axis-aligned rectangle in points from top-left of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectPt {
    /// Left coordinate in points.
    pub x_pt: f64,
    /// Top coordinate in points.
    pub y_pt: f64,
    /// Width in points.
    pub width_pt: f64,
    /// Height in points.
    pub height_pt: f64,
}

/// Sizing behavior for placing a photo on the printed sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PrintSizingMode {
    /// Fit completely inside the printable rectangle without cropping or stretching.
    Fit,
    /// Fill the entire printable rectangle uniformly, cropping overflow with normalized pan `[-1, 1]`.
    FillCrop {
        /// Horizontal crop offset in `[-1.0, 1.0]`.
        offset_x: f32,
        /// Vertical crop offset in `[-1.0, 1.0]`.
        offset_y: f32,
    },
    /// Place at exact physical dimensions in points without silent shrink, stretch, or expansion.
    ExactSize {
        /// Desired physical width in points.
        width_pt: f64,
        /// Desired physical height in points.
        height_pt: f64,
        /// When `true`, height derives from `width_pt` and the source aspect ratio.
        lock_aspect: bool,
        /// Horizontal crop offset in `[-1.0, 1.0]` when the frame ratio crops the image.
        offset_x: f32,
        /// Vertical crop offset in `[-1.0, 1.0]` when the frame ratio crops the image.
        offset_y: f32,
    },
}

/// Why a requested physical print layout cannot be placed honestly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PrintValidationError {
    /// Source image dimensions are zero or unusable.
    InvalidSourceImage,
    /// Page or printable area dimensions are invalid or zero.
    InvalidPrintableArea,
    /// Exact physical dimensions are non-finite or non-positive.
    InvalidExactDimensions,
    /// Multi-photo sheet has zero slots or more than [`MAX_MULTI_PHOTO_TILES`].
    InvalidTileCount,
    /// Requested exact layout exceeds the printable rectangle; never silently shrunk.
    ExceedsPrintableArea {
        /// Minimum printable width required, in points.
        needed_width_pt: f64,
        /// Minimum printable height required, in points.
        needed_height_pt: f64,
        /// Available printable width, in points.
        available_width_pt: f64,
        /// Available printable height, in points.
        available_height_pt: f64,
    },
}

/// One placed image tile in a resolved print plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintTilePlacement {
    /// Slot index in the source tile list (`0` for single-photo mode).
    pub slot_index: usize,
    /// Source crop rectangle in source pixels (oriented/edited image).
    pub source_crop: Rect,
    /// Destination bounds on the page in points (top-left origin).
    pub dest_pt: RectPt,
    /// Effective source PPI horizontally at this physical placement.
    pub effective_ppi_x: f64,
    /// Effective source PPI vertically at this physical placement.
    pub effective_ppi_y: f64,
}

/// One trim mark line segment in top-left page points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrimMarkLinePt {
    /// Start X in points.
    pub x0_pt: f64,
    /// Start Y in points.
    pub y0_pt: f64,
    /// End X in points.
    pub x1_pt: f64,
    /// End Y in points.
    pub y1_pt: f64,
}

/// How optional trim marks resolved against the printable area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimMarksOutcome {
    /// User did not request trim marks.
    NotRequested,
    /// Trim marks fit inside the printable area without resizing any image.
    Fit,
    /// Images fit at exact size, but trim marks extend past the printable area.
    CannotFitOfferOmit,
}

/// Which no-shrink arrangement solved a multi-photo sheet when one row could not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoShrinkAlternative {
    /// Stacked in a single column (`1 x N`).
    SingleColumn,
    /// Two-row L layout (e.g., two on row 1 and one on row 2 for three photos).
    TwoRowL,
    /// Multi-row grid (`cols x rows`).
    Grid {
        /// Columns in the grid.
        cols: usize,
        /// Rows in the grid.
        rows: usize,
    },
}

/// Assessment of effective physical print resolution (`PPI`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintResolutionQuality {
    /// At least 240 PPI: crisp photographic detail at close viewing distance.
    High,
    /// Between 150 and 240 PPI: acceptable for normal print viewing distances.
    Acceptable,
    /// Below 150 PPI: fine detail may soften or pixelate at this physical print size.
    Low,
}

/// Complete resolved single-page print plan shared by the preview, GDI printer, and PDF exporter.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPrintPlan {
    /// Physical page size in points.
    pub page_size_pt: PageSizePt,
    /// Printable rectangle in points.
    pub printable_rect_pt: PrintableRectPt,
    /// Physical orientation.
    pub orientation: PageOrientation,
    /// Placed image tiles in points and source crops in pixels.
    pub tiles: Vec<PrintTilePlacement>,
    /// Minimum effective pixels per inch across all placed tiles.
    pub min_effective_ppi: f64,
    /// True when exact physical sizing guarantees apply.
    pub is_exact_size: bool,
    /// Non-`None` when a multi-photo sheet chose a no-shrink layout instead of one row.
    pub no_shrink_alternative: Option<NoShrinkAlternative>,
    /// Outcome for optional trim marks.
    pub trim_marks_outcome: TrimMarksOutcome,
    /// Vector trim mark segments when `trim_marks_outcome == TrimMarksOutcome::Fit`.
    pub trim_mark_lines: Vec<TrimMarkLinePt>,
}

impl ResolvedPrintPlan {
    /// Recheck every photo and trim mark against the actual output bounds.
    pub(crate) fn content_fits(&self, page: PageSizePt, area: PrintableRectPt) -> bool {
        validate_printable(page, area).is_ok()
            && self.tiles.iter().all(|tile| {
                let rect = tile.dest_pt;
                rect.width_pt > 0.0
                    && rect.height_pt > 0.0
                    && area.contains_point(rect.x_pt, rect.y_pt)
                    && area.contains_point(rect.x_pt + rect.width_pt, rect.y_pt + rect.height_pt)
            })
            && self.trim_mark_lines.iter().all(|line| {
                area.contains_point(line.x0_pt, line.y0_pt)
                    && area.contains_point(line.x1_pt, line.y1_pt)
            })
    }

    /// Classify physical print sharpness from [`Self::min_effective_ppi`].
    #[must_use]
    pub const fn resolution_quality(&self) -> PrintResolutionQuality {
        if !self.min_effective_ppi.is_finite() || self.min_effective_ppi < 150.0 {
            PrintResolutionQuality::Low
        } else if self.min_effective_ppi < 240.0 {
            PrintResolutionQuality::Acceptable
        } else {
            PrintResolutionQuality::High
        }
    }
}

/// One slot input for a multi-photo sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultiPhotoSlotSpec {
    /// Oriented source image dimensions `(width, height)` in pixels.
    pub source_size: (u32, u32),
    /// Horizontal crop pan offset in `[-1.0, 1.0]`.
    pub offset_x: f32,
    /// Vertical crop pan offset in `[-1.0, 1.0]`.
    pub offset_y: f32,
}

/// Configuration for planning a multi-photo exact-size sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct MultiPhotoSheetConfig {
    /// Page size in points.
    pub page_size_pt: PageSizePt,
    /// Printable area in points.
    pub printable_rect_pt: PrintableRectPt,
    /// Page orientation.
    pub orientation: PageOrientation,
    /// Exact width per tile in points.
    pub tile_width_pt: f64,
    /// Exact height per tile in points.
    pub tile_height_pt: f64,
    /// Gap between neighboring tiles in points.
    pub gap_pt: f64,
    /// Whether optional corner trim marks were requested.
    pub trim_marks: bool,
    /// Slots to place (`1..=MAX_MULTI_PHOTO_TILES`).
    pub slots: Vec<MultiPhotoSlotSpec>,
}

fn validate_printable(
    page: PageSizePt,
    printable: PrintableRectPt,
) -> Result<(), PrintValidationError> {
    if !page.width_pt.is_finite()
        || !page.height_pt.is_finite()
        || page.width_pt <= 0.0
        || page.height_pt <= 0.0
        || !printable.left_pt.is_finite()
        || !printable.top_pt.is_finite()
        || !printable.width_pt.is_finite()
        || !printable.height_pt.is_finite()
        || printable.left_pt < 0.0
        || printable.top_pt < 0.0
        || printable.width_pt <= 0.0
        || printable.height_pt <= 0.0
        || printable.right_pt() > page.width_pt + LAYOUT_EPSILON_PT
        || printable.bottom_pt() > page.height_pt + LAYOUT_EPSILON_PT
    {
        return Err(PrintValidationError::InvalidPrintableArea);
    }
    Ok(())
}

/// Compute aspect-filling source crop rectangle in pixels using normalized offset `[-1, 1]`.
#[must_use]
pub fn compute_aspect_crop(
    source_size: (u32, u32),
    target_width_pt: f64,
    target_height_pt: f64,
    offset_x: f32,
    offset_y: f32,
) -> Rect {
    let (src_w, src_h) = source_size;
    if src_w == 0
        || src_h == 0
        || !target_width_pt.is_finite()
        || !target_height_pt.is_finite()
        || target_width_pt <= 0.0
        || target_height_pt <= 0.0
    {
        return Rect {
            x: 0,
            y: 0,
            width: src_w,
            height: src_h,
        };
    }
    let src_ratio = f64::from(src_w) / f64::from(src_h);
    let target_ratio = target_width_pt / target_height_pt;
    let clamped_x = f64::from(if offset_x.is_finite() {
        offset_x.clamp(-1.0, 1.0)
    } else {
        0.0
    });
    let clamped_y = f64::from(if offset_y.is_finite() {
        offset_y.clamp(-1.0, 1.0)
    } else {
        0.0
    });

    if (src_ratio - target_ratio).abs() <= 1e-6 {
        Rect {
            x: 0,
            y: 0,
            width: src_w,
            height: src_h,
        }
    } else if src_ratio > target_ratio {
        let crop_w = rounded_nonnegative_u32(f64::from(src_h) * target_ratio).clamp(1, src_w);
        let slack = src_w.saturating_sub(crop_w);
        let x = rounded_nonnegative_u32(f64::from(slack) * 0.5 * (1.0 + clamped_x)).min(slack);
        Rect {
            x,
            y: 0,
            width: crop_w,
            height: src_h,
        }
    } else {
        let crop_h = rounded_nonnegative_u32(f64::from(src_w) / target_ratio).clamp(1, src_h);
        let slack = src_h.saturating_sub(crop_h);
        let y = rounded_nonnegative_u32(f64::from(slack) * 0.5 * (1.0 + clamped_y)).min(slack);
        Rect {
            x: 0,
            y,
            width: src_w,
            height: crop_h,
        }
    }
}

fn rounded_nonnegative_u32(value: f64) -> u32 {
    let clamped = value.max(0.0).round().min(f64::from(u32::MAX));
    u32::try_from(clamped as i64).unwrap_or(u32::MAX)
}

/// Resolve a single-photo print layout against page and printable bounds.
pub fn plan_single_photo(
    source_size: (u32, u32),
    page_size_pt: PageSizePt,
    printable_rect_pt: PrintableRectPt,
    orientation: PageOrientation,
    mode: PrintSizingMode,
) -> Result<ResolvedPrintPlan, PrintValidationError> {
    if source_size.0 == 0 || source_size.1 == 0 {
        return Err(PrintValidationError::InvalidSourceImage);
    }
    validate_printable(page_size_pt, printable_rect_pt)?;

    let (src_w, src_h) = (f64::from(source_size.0), f64::from(source_size.1));
    let (dest_pt, source_crop, is_exact_size) = match mode {
        PrintSizingMode::Fit => {
            let scale =
                (printable_rect_pt.width_pt / src_w).min(printable_rect_pt.height_pt / src_h);
            let width_pt = src_w * scale;
            let height_pt = src_h * scale;
            let x_pt = printable_rect_pt.left_pt + (printable_rect_pt.width_pt - width_pt) * 0.5;
            let y_pt = printable_rect_pt.top_pt + (printable_rect_pt.height_pt - height_pt) * 0.5;
            (
                RectPt {
                    x_pt,
                    y_pt,
                    width_pt,
                    height_pt,
                },
                Rect {
                    x: 0,
                    y: 0,
                    width: source_size.0,
                    height: source_size.1,
                },
                false,
            )
        }
        PrintSizingMode::FillCrop { offset_x, offset_y } => (
            RectPt {
                x_pt: printable_rect_pt.left_pt,
                y_pt: printable_rect_pt.top_pt,
                width_pt: printable_rect_pt.width_pt,
                height_pt: printable_rect_pt.height_pt,
            },
            compute_aspect_crop(
                source_size,
                printable_rect_pt.width_pt,
                printable_rect_pt.height_pt,
                offset_x,
                offset_y,
            ),
            false,
        ),
        PrintSizingMode::ExactSize {
            width_pt,
            height_pt,
            lock_aspect,
            offset_x,
            offset_y,
        } => plan_exact_single_photo(
            source_size,
            printable_rect_pt,
            width_pt,
            height_pt,
            lock_aspect,
            offset_x,
            offset_y,
        )?,
    };

    let effective_ppi_x = f64::from(source_crop.width) * POINTS_PER_INCH / dest_pt.width_pt;
    let effective_ppi_y = f64::from(source_crop.height) * POINTS_PER_INCH / dest_pt.height_pt;
    let min_effective_ppi = effective_ppi_x.min(effective_ppi_y);

    Ok(ResolvedPrintPlan {
        page_size_pt,
        printable_rect_pt,
        orientation,
        tiles: vec![PrintTilePlacement {
            slot_index: 0,
            source_crop,
            dest_pt,
            effective_ppi_x,
            effective_ppi_y,
        }],
        min_effective_ppi,
        is_exact_size,
        no_shrink_alternative: None,
        trim_marks_outcome: TrimMarksOutcome::NotRequested,
        trim_mark_lines: Vec::new(),
    })
}

fn plan_exact_single_photo(
    source_size: (u32, u32),
    printable_rect_pt: PrintableRectPt,
    width_pt: f64,
    height_pt: f64,
    lock_aspect: bool,
    offset_x: f32,
    offset_y: f32,
) -> Result<(RectPt, Rect, bool), PrintValidationError> {
    if !width_pt.is_finite() || width_pt <= 0.0 {
        return Err(PrintValidationError::InvalidExactDimensions);
    }
    let effective_height_pt = if lock_aspect {
        width_pt * f64::from(source_size.1) / f64::from(source_size.0)
    } else {
        height_pt
    };
    if !effective_height_pt.is_finite() || effective_height_pt <= 0.0 {
        return Err(PrintValidationError::InvalidExactDimensions);
    }
    if width_pt > printable_rect_pt.width_pt + LAYOUT_EPSILON_PT
        || effective_height_pt > printable_rect_pt.height_pt + LAYOUT_EPSILON_PT
    {
        return Err(PrintValidationError::ExceedsPrintableArea {
            needed_width_pt: width_pt,
            needed_height_pt: effective_height_pt,
            available_width_pt: printable_rect_pt.width_pt,
            available_height_pt: printable_rect_pt.height_pt,
        });
    }
    let crop = if lock_aspect {
        Rect {
            x: 0,
            y: 0,
            width: source_size.0,
            height: source_size.1,
        }
    } else {
        compute_aspect_crop(
            source_size,
            width_pt,
            effective_height_pt,
            offset_x,
            offset_y,
        )
    };
    let x_pt = printable_rect_pt.left_pt + (printable_rect_pt.width_pt - width_pt) * 0.5;
    let y_pt = printable_rect_pt.top_pt + (printable_rect_pt.height_pt - effective_height_pt) * 0.5;
    Ok((
        RectPt {
            x_pt,
            y_pt,
            width_pt,
            height_pt: effective_height_pt,
        },
        crop,
        true,
    ))
}

fn select_multi_photo_grid(
    count: usize,
    config: &MultiPhotoSheetConfig,
) -> Result<(usize, usize, Option<NoShrinkAlternative>), PrintValidationError> {
    let grid_dims = |cols: usize, rows: usize| -> (f64, f64) {
        let w =
            (cols as f64) * config.tile_width_pt + (cols.saturating_sub(1) as f64) * config.gap_pt;
        let h =
            (rows as f64) * config.tile_height_pt + (rows.saturating_sub(1) as f64) * config.gap_pt;
        (w, h)
    };
    let fits_printable = |w: f64, h: f64| -> bool {
        w <= config.printable_rect_pt.width_pt + LAYOUT_EPSILON_PT
            && h <= config.printable_rect_pt.height_pt + LAYOUT_EPSILON_PT
    };

    let (single_row_w, single_row_h) = grid_dims(count, 1);
    if fits_printable(single_row_w, single_row_h) {
        return Ok((count, 1, None));
    }
    if count > 1 {
        for cols in (1..count).rev() {
            let rows = count.div_ceil(cols);
            let (w, h) = grid_dims(cols, rows);
            if fits_printable(w, h) {
                let alt = if cols == 1 {
                    NoShrinkAlternative::SingleColumn
                } else if count == 3 && cols == 2 && rows == 2 {
                    NoShrinkAlternative::TwoRowL
                } else {
                    NoShrinkAlternative::Grid { cols, rows }
                };
                return Ok((cols, rows, Some(alt)));
            }
        }
    }

    Err(PrintValidationError::ExceedsPrintableArea {
        needed_width_pt: single_row_w,
        needed_height_pt: single_row_h,
        available_width_pt: config.printable_rect_pt.width_pt,
        available_height_pt: config.printable_rect_pt.height_pt,
    })
}

fn resolve_trim_marks(
    requested: bool,
    printable: PrintableRectPt,
    origin_x: f64,
    origin_y: f64,
    group_w: f64,
    group_h: f64,
    tiles: &[PrintTilePlacement],
) -> (TrimMarksOutcome, Vec<TrimMarkLinePt>) {
    if !requested {
        return (TrimMarksOutcome::NotRequested, Vec::new());
    }
    let left_margin = origin_x - printable.left_pt;
    let top_margin = origin_y - printable.top_pt;
    let right_margin = printable.right_pt() - (origin_x + group_w);
    let bottom_margin = printable.bottom_pt() - (origin_y + group_h);
    let min_clearance = TRIM_MARK_CLEARANCE_PT - LAYOUT_EPSILON_PT;
    if left_margin >= min_clearance
        && top_margin >= min_clearance
        && right_margin >= min_clearance
        && bottom_margin >= min_clearance
    {
        (TrimMarksOutcome::Fit, build_trim_marks(tiles))
    } else {
        (TrimMarksOutcome::CannotFitOfferOmit, Vec::new())
    }
}

/// Resolve a multi-photo exact-size sheet layout without ever shrinking tiles.
pub fn plan_multi_photo_sheet(
    config: &MultiPhotoSheetConfig,
) -> Result<ResolvedPrintPlan, PrintValidationError> {
    if config.slots.is_empty() || config.slots.len() > MAX_MULTI_PHOTO_TILES {
        return Err(PrintValidationError::InvalidTileCount);
    }
    for slot in &config.slots {
        if slot.source_size.0 == 0 || slot.source_size.1 == 0 {
            return Err(PrintValidationError::InvalidSourceImage);
        }
    }
    validate_printable(config.page_size_pt, config.printable_rect_pt)?;
    if !config.tile_width_pt.is_finite()
        || !config.tile_height_pt.is_finite()
        || config.tile_width_pt <= 0.0
        || config.tile_height_pt <= 0.0
        || !config.gap_pt.is_finite()
        || config.gap_pt < 0.0
    {
        return Err(PrintValidationError::InvalidExactDimensions);
    }

    let count = config.slots.len();
    let (cols, rows, no_shrink_alternative) = select_multi_photo_grid(count, config)?;
    let group_w =
        (cols as f64) * config.tile_width_pt + (cols.saturating_sub(1) as f64) * config.gap_pt;
    let group_h =
        (rows as f64) * config.tile_height_pt + (rows.saturating_sub(1) as f64) * config.gap_pt;
    let origin_x =
        config.printable_rect_pt.left_pt + (config.printable_rect_pt.width_pt - group_w) * 0.5;
    let origin_y =
        config.printable_rect_pt.top_pt + (config.printable_rect_pt.height_pt - group_h) * 0.5;

    let mut tiles = Vec::with_capacity(count);
    for (slot_index, slot) in config.slots.iter().enumerate() {
        let col = slot_index % cols;
        let row = slot_index / cols;
        let x_pt = origin_x + (col as f64) * (config.tile_width_pt + config.gap_pt);
        let y_pt = origin_y + (row as f64) * (config.tile_height_pt + config.gap_pt);
        let source_crop = compute_aspect_crop(
            slot.source_size,
            config.tile_width_pt,
            config.tile_height_pt,
            slot.offset_x,
            slot.offset_y,
        );
        let effective_ppi_x = f64::from(source_crop.width) * POINTS_PER_INCH / config.tile_width_pt;
        let effective_ppi_y =
            f64::from(source_crop.height) * POINTS_PER_INCH / config.tile_height_pt;
        tiles.push(PrintTilePlacement {
            slot_index,
            source_crop,
            dest_pt: RectPt {
                x_pt,
                y_pt,
                width_pt: config.tile_width_pt,
                height_pt: config.tile_height_pt,
            },
            effective_ppi_x,
            effective_ppi_y,
        });
    }

    let (trim_marks_outcome, trim_mark_lines) = resolve_trim_marks(
        config.trim_marks,
        config.printable_rect_pt,
        origin_x,
        origin_y,
        group_w,
        group_h,
        &tiles,
    );

    let min_effective_ppi = tiles
        .iter()
        .map(|tile| tile.effective_ppi_x.min(tile.effective_ppi_y))
        .fold(f64::INFINITY, f64::min);

    Ok(ResolvedPrintPlan {
        page_size_pt: config.page_size_pt,
        printable_rect_pt: config.printable_rect_pt,
        orientation: config.orientation,
        tiles,
        min_effective_ppi,
        is_exact_size: true,
        no_shrink_alternative,
        trim_marks_outcome,
        trim_mark_lines,
    })
}

fn push_unique_coord(coords: &mut Vec<f64>, value: f64) {
    if !coords
        .iter()
        .any(|existing| (existing - value).abs() <= LAYOUT_EPSILON_PT)
    {
        coords.push(value);
    }
}

fn build_trim_marks(tiles: &[PrintTilePlacement]) -> Vec<TrimMarkLinePt> {
    if tiles.is_empty() {
        return Vec::new();
    }
    let mut left_pt = f64::INFINITY;
    let mut top_pt = f64::INFINITY;
    let mut right_pt = f64::NEG_INFINITY;
    let mut bottom_pt = f64::NEG_INFINITY;
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for tile in tiles {
        let r = tile.dest_pt;
        let x0 = r.x_pt;
        let y0 = r.y_pt;
        let x1 = r.x_pt + r.width_pt;
        let y1 = r.y_pt + r.height_pt;
        left_pt = left_pt.min(x0);
        top_pt = top_pt.min(y0);
        right_pt = right_pt.max(x1);
        bottom_pt = bottom_pt.max(y1);
        push_unique_coord(&mut xs, x0);
        push_unique_coord(&mut xs, x1);
        push_unique_coord(&mut ys, y0);
        push_unique_coord(&mut ys, y1);
    }
    let o = TRIM_MARK_OFFSET_PT;
    let l = TRIM_MARK_LENGTH_PT;
    let mut lines = Vec::with_capacity((xs.len() + ys.len()) * 2);
    for y in ys {
        lines.push(TrimMarkLinePt {
            x0_pt: left_pt - o - l,
            y0_pt: y,
            x1_pt: left_pt - o,
            y1_pt: y,
        });
        lines.push(TrimMarkLinePt {
            x0_pt: right_pt + o,
            y0_pt: y,
            x1_pt: right_pt + o + l,
            y1_pt: y,
        });
    }
    for x in xs {
        lines.push(TrimMarkLinePt {
            x0_pt: x,
            y0_pt: top_pt - o - l,
            x1_pt: x,
            y1_pt: top_pt - o,
        });
        lines.push(TrimMarkLinePt {
            x0_pt: x,
            y0_pt: bottom_pt + o,
            x1_pt: x,
            y1_pt: bottom_pt + o + l,
        });
    }
    lines
}

/// Button returned by the native print dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintDialogAction {
    /// User clicked Print.
    Print,
    /// User clicked Apply without printing.
    Apply,
    /// User cancelled or closed the dialog.
    Cancel,
}

/// Scaling behavior reported by the selected printer driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverScalingStatus {
    /// Driver reports 100% scale with no borderless auto-expansion.
    Exact100Percent,
    /// Driver applies an explicit percentage scaling factor other than 100%.
    ScaledPercent(i16),
    /// Driver reports borderless auto-expansion or oversized expansion.
    BorderlessAutoExpand,
    /// Driver did not report verifiable scaling metadata.
    Unknown,
}

/// Effective printer geometry returned by the native print dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrinterGeometrySnapshot {
    /// Effective physical page size in points.
    pub page_size_pt: PageSizePt,
    /// Effective orientation.
    pub orientation: PageOrientation,
    /// Effective printable rectangle including asymmetric hardware offsets.
    pub printable_rect_pt: PrintableRectPt,
    /// Horizontal device pixels per inch.
    pub dpi_x: i32,
    /// Vertical device pixels per inch.
    pub dpi_y: i32,
    /// Reported driver scaling state.
    pub scaling: DriverScalingStatus,
}

impl PrinterGeometrySnapshot {
    /// Whether the printer still matches the preview and can print every edge.
    #[must_use]
    pub fn matches_plan(self, plan: &ResolvedPrintPlan) -> bool {
        let area = self.printable_rect_pt;
        self.orientation == plan.orientation
            && (self.page_size_pt.width_pt - plan.page_size_pt.width_pt).abs()
                <= GEOMETRY_TOLERANCE_PT
            && (self.page_size_pt.height_pt - plan.page_size_pt.height_pt).abs()
                <= GEOMETRY_TOLERANCE_PT
            && area.approx_eq(plan.printable_rect_pt)
            && plan.content_fits(self.page_size_pt, area)
    }
}

/// Pure result of rechecking the previewed layout against the native dialog output.
#[derive(Clone, Debug, PartialEq)]
pub enum RecheckOutcome {
    /// Dialog cancelled: submit zero jobs.
    Cancelled,
    /// Apply pressed: update preview with returned settings, submit zero jobs.
    ApplyUpdatedPreview(PrinterGeometrySnapshot),
    /// Exact physical scaling could not be verified or is incompatible: submit zero jobs.
    BlockedIncompatibleScaling {
        /// Effective printer snapshot returned by the dialog.
        snapshot: PrinterGeometrySnapshot,
        /// Driver scaling status that blocked submission.
        scaling: DriverScalingStatus,
    },
    /// Printer changed margins/stock so the previewed layout no longer fits: submit zero jobs.
    BlockedMarginsClip {
        /// Effective printer snapshot returned by the dialog.
        snapshot: PrinterGeometrySnapshot,
        /// Validation error describing why the layout no longer fits.
        error: PrintValidationError,
    },
    /// Printer changed stock, orientation, or margins, and the layout still fits:
    /// submit zero jobs against the old preview and require explicit re-confirmation.
    NeedsReconfirmation(PrinterGeometrySnapshot),
    /// Settings match the preview and scaling is verified: submit one job.
    SubmitOneJob,
}

/// Classify Win32 `DEVMODEW` scaling fields into [`DriverScalingStatus`].
#[must_use]
pub const fn classify_win32_driver_scaling(
    dm_fields: u32,
    dm_scale: i16,
    dm_nup: u32,
    borderless_auto_expand: bool,
) -> DriverScalingStatus {
    const DM_NUP: u32 = 64;
    const DM_SCALE: u32 = 16;
    const DMNUP_SYSTEM: u32 = 1;
    const DMNUP_ONEUP: u32 = 2;

    if borderless_auto_expand {
        return DriverScalingStatus::BorderlessAutoExpand;
    }
    if (dm_fields & DM_NUP) != 0 {
        match dm_nup {
            DMNUP_SYSTEM => return DriverScalingStatus::ScaledPercent(0),
            DMNUP_ONEUP => {}
            _ => return DriverScalingStatus::Unknown,
        }
    }
    // The dialog starts with dmScale = 100. A driver that clears DM_SCALE
    // can leave that request in memory without confirming it.
    if (dm_fields & DM_SCALE) == 0 {
        return DriverScalingStatus::Unknown;
    }
    match dm_scale {
        100 => DriverScalingStatus::Exact100Percent,
        1.. => DriverScalingStatus::ScaledPercent(dm_scale),
        _ => DriverScalingStatus::Unknown,
    }
}

/// Recheck the final printer settings returned by the native print dialog before submitting a job.
///
/// Guarantees zero jobs are ever submitted on `Cancel`, `Apply`, incompatible or unknown
/// scaling in exact-size mode, clipping margins, or changed paper geometry (such as switching
/// 6 x 4 in to 150 x 100 mm).
#[must_use]
pub fn recheck_printer_settings<F>(
    previewed: &ResolvedPrintPlan,
    action: PrintDialogAction,
    snapshot: PrinterGeometrySnapshot,
    recompute_with_snapshot: F,
) -> RecheckOutcome
where
    F: FnOnce(PrinterGeometrySnapshot) -> Result<ResolvedPrintPlan, PrintValidationError>,
{
    match action {
        PrintDialogAction::Cancel => RecheckOutcome::Cancelled,
        PrintDialogAction::Apply => RecheckOutcome::ApplyUpdatedPreview(snapshot),
        PrintDialogAction::Print => {
            if previewed.is_exact_size
                && !matches!(snapshot.scaling, DriverScalingStatus::Exact100Percent)
            {
                return RecheckOutcome::BlockedIncompatibleScaling {
                    snapshot,
                    scaling: snapshot.scaling,
                };
            }
            if !snapshot.matches_plan(previewed) {
                return match recompute_with_snapshot(snapshot) {
                    Ok(_) => RecheckOutcome::NeedsReconfirmation(snapshot),
                    Err(error) => RecheckOutcome::BlockedMarginsClip { snapshot, error },
                };
            }
            RecheckOutcome::SubmitOneJob
        }
    }
}

/// Tightly packed 24-bit sRGB image buffer (3 bytes per pixel, top row first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImageBuffer {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major `RGB8` bytes (`width * height * 3`).
    pub rgb: Vec<u8>,
}

/// Crop `crop` from full-resolution sRGB `source` and composite transparent pixels onto white paper
/// in linear light.
pub fn render_print_tile_rgb24(source: &DecodedImage, crop: Rect) -> Result<RgbImageBuffer, Error> {
    if source.working_color != WorkingColorEncoding::SRGB_RGBA8 {
        return Err(Error::Encode(
            "print rendering requires sRGB RGBA8 working pixels".into(),
        ));
    }
    let source_len = viewr_protocol::checked_rgba_len(source.width, source.height)
        .map_err(|error| Error::Encode(error.to_string()))?;
    if source.rgba.len() != source_len {
        return Err(Error::Encode(
            "print source pixel buffer does not match its dimensions".into(),
        ));
    }
    if crop.width == 0
        || crop.height == 0
        || crop.x.saturating_add(crop.width) > source.width
        || crop.y.saturating_add(crop.height) > source.height
    {
        return Err(Error::Encode("print source crop is out of bounds".into()));
    }
    let tile_pixels = u64::from(crop.width).saturating_mul(u64::from(crop.height));
    if tile_pixels > MAX_PRINT_TILE_PIXELS {
        return Err(Error::Encode(
            "print tile exceeds the supported pixel limit".into(),
        ));
    }
    let rgb_len = usize::try_from(tile_pixels.saturating_mul(3))
        .map_err(|_| Error::Encode("print buffer exceeds platform limits".into()))?;
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(rgb_len)
        .map_err(|error| Error::Encode(format!("could not allocate print tile: {error}")))?;
    let linear = crate::color::srgb_decode_table();

    for row in 0..crop.height {
        let src_y = crop.y + row;
        let row_start =
            usize::try_from((u64::from(src_y) * u64::from(source.width) + u64::from(crop.x)) * 4)
                .map_err(|_| Error::Encode("print pixel offset overflowed".into()))?;
        for col in 0..crop.width {
            let off = row_start + usize::try_from(col).unwrap_or(0) * 4;
            let pixel = [
                source.rgba[off],
                source.rgba[off + 1],
                source.rgba[off + 2],
                source.rgba[off + 3],
            ];
            rgb.extend_from_slice(&crate::color::rgb_on_print_paper(pixel, linear));
        }
    }

    Ok(RgbImageBuffer {
        width: crop.width,
        height: crop.height,
        rgb,
    })
}

/// Pack tightly packed `RGB8` pixels into a top-down 4-byte-aligned `BGR24` Windows DIB scanline buffer.
pub fn pack_bgr24_top_down_dib(tile: &RgbImageBuffer) -> Result<Vec<u8>, Error> {
    let expected_rgb = u64::from(tile.width)
        .checked_mul(u64::from(tile.height))
        .and_then(|pixels| pixels.checked_mul(3))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or_else(|| Error::Encode("print tile dimensions overflow".into()))?;
    if tile.width == 0 || tile.height == 0 || tile.rgb.len() != expected_rgb {
        return Err(Error::Encode(
            "print tile RGB buffer does not match its dimensions".into(),
        ));
    }
    let row_bytes = usize::try_from(tile.width)
        .ok()
        .and_then(|w| w.checked_mul(3))
        .ok_or_else(|| Error::Encode("print DIB stride overflows".into()))?;
    let stride = row_bytes
        .checked_add(3)
        .map(|s| s & !3)
        .ok_or_else(|| Error::Encode("print DIB stride overflows".into()))?;
    let total_bytes = stride
        .checked_mul(usize::try_from(tile.height).unwrap_or(usize::MAX))
        .ok_or_else(|| Error::Encode("print DIB buffer overflows".into()))?;
    let mut dib = Vec::new();
    dib.try_reserve_exact(total_bytes)
        .map_err(|error| Error::Encode(format!("could not allocate print DIB: {error}")))?;
    dib.resize(total_bytes, 0);

    for row in 0..tile.height as usize {
        let src_row = &tile.rgb[row * row_bytes..(row + 1) * row_bytes];
        let dst_row = &mut dib[row * stride..row * stride + row_bytes];
        for (src_px, dst_px) in src_row
            .as_chunks::<3>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<3>().0.iter_mut())
        {
            dst_px[0] = src_px[2];
            dst_px[1] = src_px[1];
            dst_px[2] = src_px[0];
        }
    }
    Ok(dib)
}

/// Device-pixel rectangle relative to the printable GDI DC origin (accounting for hardware offsets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceRectPx {
    /// Left pixel coordinate relative to the printable DC.
    pub x: i32,
    /// Top pixel coordinate relative to the printable DC.
    pub y: i32,
    /// Width in device pixels.
    pub width: i32,
    /// Height in device pixels.
    pub height: i32,
}

/// Convert a page-space point rectangle into printable-DC device pixels, accounting for hardware
/// `PHYSICALOFFSETX` / `PHYSICALOFFSETY`.
#[must_use]
pub fn device_rect_for_page_rect(
    dest_pt: RectPt,
    snapshot: &PrinterGeometrySnapshot,
) -> Option<DeviceRectPx> {
    // Round both edges like the trim marks. Rounding the extent separately
    // can leave a one-pixel seam or overlap between zero-gap tiles.
    let (x, y) = device_point_for_page_point(dest_pt.x_pt, dest_pt.y_pt, snapshot)?;
    let (right, bottom) = device_point_for_page_point(
        dest_pt.x_pt + dest_pt.width_pt,
        dest_pt.y_pt + dest_pt.height_pt,
        snapshot,
    )?;
    let width = right.checked_sub(x)?;
    let height = bottom.checked_sub(y)?;
    (width > 0 && height > 0).then_some(DeviceRectPx {
        x,
        y,
        width,
        height,
    })
}

/// Convert a page-space point coordinate into printable-DC device pixels.
#[must_use]
pub fn device_point_for_page_point(
    x_pt: f64,
    y_pt: f64,
    snapshot: &PrinterGeometrySnapshot,
) -> Option<(i32, i32)> {
    if snapshot.dpi_x <= 0 || snapshot.dpi_y <= 0 {
        return None;
    }
    let x_f =
        ((x_pt - snapshot.printable_rect_pt.left_pt) / POINTS_PER_INCH) * f64::from(snapshot.dpi_x);
    let y_f =
        ((y_pt - snapshot.printable_rect_pt.top_pt) / POINTS_PER_INCH) * f64::from(snapshot.dpi_y);
    if !x_f.is_finite() || !y_f.is_finite() {
        return None;
    }
    // The same half-pixel boundary can arrive as origin + n * width or
    // the previous tile's right edge. Absorb arithmetic noise so both
    // round away from zero like an exact tie, including for trim marks.
    let round_pixel = |value: f64| (value + 1e-9_f64.copysign(value)).round();
    let x = round_pixel(x_f);
    let y = round_pixel(y_f);
    if x < f64::from(i32::MIN)
        || x > f64::from(i32::MAX)
        || y < f64::from(i32::MIN)
        || y > f64::from(i32::MAX)
    {
        return None;
    }
    Some((x as i32, y as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_image(width: u32, height: u32) -> DecodedImage {
        let len = usize::try_from(u64::from(width) * u64::from(height) * 4).expect("len");
        DecodedImage {
            rgba: vec![128; len],
            width,
            height,
            color_profile: crate::decode::ColorProfileStatus::TaggedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        }
    }

    #[test]
    fn unit_changes_preserve_exact_print_size_and_incomplete_fields() {
        use MeasurementUnit::{Inches, Millimeters};

        for mm in [
            "100", "150", "45,72", "25.01", "0.01", "0.000001", "5080.01",
        ] {
            let original = Millimeters.to_points(parse_print_dimension(mm).unwrap());
            let mut field = mm.to_owned();
            for _ in 0..10 {
                Millimeters.convert_field(&mut field, Inches);
                let inches = Inches.to_points(parse_print_dimension(&field).unwrap());
                assert!((inches - original).abs() < LAYOUT_EPSILON_PT);
                Inches.convert_field(&mut field, Millimeters);
                let after = Millimeters.to_points(parse_print_dimension(&field).unwrap());
                assert!((after - original).abs() < LAYOUT_EPSILON_PT);
            }
        }
        let mut field = " 45,72 ".to_owned();
        Millimeters.convert_field(&mut field, Inches);
        assert_eq!(field, "1.8");
        for value in ["", "-", "0", "-4", "NaN", "inf", "1,2.3"] {
            let mut field = value.to_owned();
            Inches.convert_field(&mut field, Millimeters);
            assert_eq!(field, value);
        }
    }

    #[test]
    fn four_by_six_inches_and_ten_by_fifteen_cm_stay_distinct() {
        let us = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let metric = PaperStock::Photo10x15Cm.page_size(PageOrientation::Landscape);
        assert!((us.width_pt - 432.0).abs() < 1e-6);
        assert!((us.height_pt - 288.0).abs() < 1e-6);
        assert!((metric.width_pt - (150.0 * 72.0 / 25.4)).abs() < 1e-6);
        assert!((metric.height_pt - (100.0 * 72.0 / 25.4)).abs() < 1e-6);
        assert!((us.width_pt - metric.width_pt).abs() > 6.0);
        assert_eq!(PaperStock::Photo4x6In.portrait_tenths_mm(), (1016, 1524));
        assert_eq!(PaperStock::Photo10x15Cm.portrait_tenths_mm(), (1000, 1500));
        assert_eq!(PaperStock::Letter.win32_paper_size_id(), Some(1));
        assert_eq!(PaperStock::A4.win32_paper_size_id(), Some(9));
        assert_eq!(PaperStock::A5.win32_paper_size_id(), Some(11));
        assert_eq!(PaperStock::Photo4x6In.win32_paper_size_id(), None);
    }

    #[test]
    fn exact_1_8_inch_square_crop_on_landscape_4x6_matches_issue_397_bounds() {
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 0.0,
            top_pt: 0.0,
            width_pt: page.width_pt,
            height_pt: page.height_pt,
        };
        let square_pt = MeasurementUnit::Inches.to_points(1.8);
        assert!((square_pt - 129.6).abs() < 1e-6);
        let plan = plan_single_photo(
            (3000, 2000),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::ExactSize {
                width_pt: square_pt,
                height_pt: square_pt,
                lock_aspect: false,
                offset_x: 0.0,
                offset_y: 0.0,
            },
        )
        .expect("exact square plan");
        assert!((plan.page_size_pt.width_pt - 432.0).abs() < 1e-6);
        assert!((plan.page_size_pt.height_pt - 288.0).abs() < 1e-6);
        assert_eq!(plan.tiles.len(), 1);
        let tile = plan.tiles[0];
        assert_eq!(
            tile.source_crop,
            Rect {
                x: 500,
                y: 0,
                width: 2000,
                height: 2000,
            }
        );
        assert!((tile.dest_pt.width_pt - 129.6).abs() < 1e-6);
        assert!((tile.dest_pt.height_pt - 129.6).abs() < 1e-6);
        assert!((tile.dest_pt.x_pt - 151.2).abs() < 1e-6);
        assert!((tile.dest_pt.y_pt - 79.2).abs() < 1e-6);
    }

    #[test]
    fn exact_size_exceeding_printable_area_fails_without_shrinking() {
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 36.0,
            top_pt: 36.0,
            width_pt: 360.0,
            height_pt: 216.0,
        };
        let err = plan_single_photo(
            (1200, 800),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::ExactSize {
                width_pt: 5.5 * POINTS_PER_INCH,
                height_pt: 3.5 * POINTS_PER_INCH,
                lock_aspect: true,
                offset_x: 0.0,
                offset_y: 0.0,
            },
        )
        .expect_err("oversized exact layout must fail instead of shrinking");
        assert!(matches!(
            err,
            PrintValidationError::ExceedsPrintableArea { .. }
        ));
    }

    #[test]
    fn sub_point_driver_change_cannot_clip_a_previewed_exact_edge() {
        let orientation = PageOrientation::Landscape;
        let page = PaperStock::Photo4x6In.page_size(orientation);
        let printable = PaperStock::Photo4x6In.default_printable_rect(orientation);
        let plan = |area| {
            plan_single_photo(
                (3000, 2000),
                page,
                area,
                orientation,
                PrintSizingMode::ExactSize {
                    width_pt: printable.width_pt,
                    height_pt: 144.0,
                    lock_aspect: false,
                    offset_x: 0.0,
                    offset_y: 0.0,
                },
            )
        };
        let preview = plan(printable).expect("exact fit");
        // A two-pixel change at 600 dpi is below the driver tolerance.
        let mut snapshot = PrinterGeometrySnapshot {
            page_size_pt: page,
            orientation,
            printable_rect_pt: PrintableRectPt {
                width_pt: printable.width_pt - 0.24,
                ..printable
            },
            dpi_x: 600,
            dpi_y: 600,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        assert!(matches!(
            recheck_printer_settings(&preview, PrintDialogAction::Print, snapshot, |snap| {
                plan(snap.printable_rect_pt)
            }),
            RecheckOutcome::BlockedMarginsClip {
                error: PrintValidationError::ExceedsPrintableArea { .. },
                ..
            }
        ));

        // The same width with an inward left offset fits only after recentering.
        snapshot.printable_rect_pt = PrintableRectPt {
            left_pt: printable.left_pt + 0.24,
            ..printable
        };
        assert_eq!(
            recheck_printer_settings(&preview, PrintDialogAction::Print, snapshot, |snap| {
                plan(snap.printable_rect_pt)
            }),
            RecheckOutcome::NeedsReconfirmation(snapshot)
        );
        snapshot.printable_rect_pt = PrintableRectPt {
            top_pt: printable.top_pt + 0.24,
            ..printable
        };
        assert!(snapshot.matches_plan(&preview), "ample vertical clearance");
    }

    #[test]
    fn multi_photo_checks_actual_grid_and_trim_clearance_below_one_point() {
        let orientation = PageOrientation::Landscape;
        let stock = PaperStock::Photo4x6In;
        let mut config = MultiPhotoSheetConfig {
            page_size_pt: stock.page_size(orientation),
            printable_rect_pt: stock.default_printable_rect(orientation),
            orientation,
            tile_width_pt: 207.12,
            tile_height_pt: 100.0,
            gap_pt: 0.0,
            trim_marks: true,
            slots: vec![
                MultiPhotoSlotSpec {
                    source_size: (1200, 800),
                    offset_x: 0.0,
                    offset_y: 0.0,
                };
                2
            ],
        };
        // The 414.24 pt row would clip on the 414 pt printable area.
        let stacked = plan_multi_photo_sheet(&config).unwrap();
        assert_eq!(
            stacked.no_shrink_alternative,
            Some(NoShrinkAlternative::SingleColumn)
        );

        // The tiles fit on one row but the marks extend 0.12 pt on each side.
        config.tile_width_pt = 198.12;
        let tight = plan_multi_photo_sheet(&config).unwrap();
        assert_eq!(
            tight.trim_marks_outcome,
            TrimMarksOutcome::CannotFitOfferOmit
        );
        config.tile_width_pt = 198.0;
        let flush = plan_multi_photo_sheet(&config).unwrap();
        assert_eq!(flush.trim_marks_outcome, TrimMarksOutcome::Fit);
        let snapshot = PrinterGeometrySnapshot {
            page_size_pt: config.page_size_pt,
            orientation,
            printable_rect_pt: PrintableRectPt {
                width_pt: config.printable_rect_pt.width_pt - 0.24,
                ..config.printable_rect_pt
            },
            dpi_x: 600,
            dpi_y: 600,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        assert!(!snapshot.matches_plan(&flush));
    }

    #[test]
    fn fit_and_fill_crop_preserve_aspect_and_bounds() {
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 18.0,
            top_pt: 9.0,
            width_pt: 396.0,
            height_pt: 270.0,
        };
        let fit = plan_single_photo(
            (1000, 1000),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::Fit,
        )
        .expect("fit");
        assert!(!fit.is_exact_size);
        assert!((fit.tiles[0].dest_pt.width_pt - 270.0).abs() < 1e-6);
        assert!((fit.tiles[0].dest_pt.height_pt - 270.0).abs() < 1e-6);
        assert!((fit.tiles[0].dest_pt.x_pt - (18.0 + (396.0 - 270.0) * 0.5)).abs() < 1e-6);

        let fill = plan_single_photo(
            (3000, 1000),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::FillCrop {
                offset_x: 1.0,
                offset_y: 0.0,
            },
        )
        .expect("fill");
        assert!((fill.tiles[0].dest_pt.width_pt - 396.0).abs() < 1e-6);
        assert!((fill.tiles[0].dest_pt.height_pt - 270.0).abs() < 1e-6);
        assert_eq!(fill.tiles[0].source_crop.height, 1000);
        assert_eq!(
            fill.tiles[0].source_crop.x + fill.tiles[0].source_crop.width,
            3000
        );
    }

    #[test]
    fn multi_photo_three_1_8_squares_in_5_5_by_3_8_chooses_two_row_l_and_offers_to_omit_trim_marks()
    {
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 18.0,
            top_pt: 7.2,
            width_pt: 5.5 * POINTS_PER_INCH,
            height_pt: 3.8 * POINTS_PER_INCH,
        };
        let square_pt = 1.8 * POINTS_PER_INCH;
        let gap_pt = 0.1 * POINTS_PER_INCH;
        let slots = vec![
            MultiPhotoSlotSpec {
                source_size: (3000, 2000),
                offset_x: -0.5,
                offset_y: 0.0,
            },
            MultiPhotoSlotSpec {
                source_size: (2000, 3000),
                offset_x: 0.0,
                offset_y: 0.5,
            },
            MultiPhotoSlotSpec {
                source_size: (2400, 2400),
                offset_x: 0.0,
                offset_y: 0.0,
            },
        ];
        let plan = plan_multi_photo_sheet(&MultiPhotoSheetConfig {
            page_size_pt: page,
            printable_rect_pt: printable,
            orientation: PageOrientation::Landscape,
            tile_width_pt: square_pt,
            tile_height_pt: square_pt,
            gap_pt,
            trim_marks: true,
            slots: slots.clone(),
        })
        .expect("two-row L must fit in 5.5 x 3.8 in");

        assert_eq!(
            plan.no_shrink_alternative,
            Some(NoShrinkAlternative::TwoRowL)
        );
        assert_eq!(plan.tiles.len(), 3);
        for tile in &plan.tiles {
            assert!((tile.dest_pt.width_pt - 129.6).abs() < 1e-6);
            assert!((tile.dest_pt.height_pt - 129.6).abs() < 1e-6);
        }
        // Row 0 has two tiles side by side; row 1 has the third tile beneath column 0.
        assert!((plan.tiles[0].dest_pt.y_pt - plan.tiles[1].dest_pt.y_pt).abs() < 1e-6);
        assert!(plan.tiles[1].dest_pt.x_pt > plan.tiles[0].dest_pt.x_pt);
        assert!((plan.tiles[2].dest_pt.x_pt - plan.tiles[0].dest_pt.x_pt).abs() < 1e-6);
        assert!(plan.tiles[2].dest_pt.y_pt > plan.tiles[0].dest_pt.y_pt);
        // Trim marks require 3.7 + 0.25 = 3.95 in height > 3.8 in, so offer to omit without shrinking.
        assert_eq!(
            plan.trim_marks_outcome,
            TrimMarksOutcome::CannotFitOfferOmit
        );
        assert_eq!(plan.trim_mark_lines, [] as [TrimMarkLinePt; 0]);

        // When printable height grows to 4.0 in, trim marks fit along the outer
        // perimeter (4 unique x + 4 unique y edges, 2 marks each = 16 lines)
        // without crossing into any neighboring tile.
        let taller = PrintableRectPt {
            left_pt: 18.0,
            top_pt: 0.0,
            width_pt: 5.5 * POINTS_PER_INCH,
            height_pt: 4.0 * POINTS_PER_INCH,
        };
        let with_marks = plan_multi_photo_sheet(&MultiPhotoSheetConfig {
            page_size_pt: page,
            printable_rect_pt: taller,
            orientation: PageOrientation::Landscape,
            tile_width_pt: square_pt,
            tile_height_pt: square_pt,
            gap_pt,
            trim_marks: true,
            slots,
        })
        .expect("trim marks fit on 4.0 in height");
        assert_eq!(with_marks.trim_marks_outcome, TrimMarksOutcome::Fit);
        assert_eq!(with_marks.trim_mark_lines.len(), 16);
    }

    #[test]
    fn multi_photo_trim_marks_stay_outside_all_tiles_at_default_and_zero_gap() {
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let taller = PrintableRectPt {
            left_pt: 0.0,
            top_pt: 0.0,
            width_pt: 6.0 * POINTS_PER_INCH,
            height_pt: 4.0 * POINTS_PER_INCH,
        };
        let square_pt = 1.8 * POINTS_PER_INCH;
        let slots = vec![
            MultiPhotoSlotSpec {
                source_size: (3000, 2000),
                offset_x: 0.0,
                offset_y: 0.0,
            };
            3
        ];
        let segment_hits_tile = |line: &TrimMarkLinePt, tile: &PrintTilePlacement| {
            let min_x = line.x0_pt.min(line.x1_pt);
            let max_x = line.x0_pt.max(line.x1_pt);
            let min_y = line.y0_pt.min(line.y1_pt);
            let max_y = line.y0_pt.max(line.y1_pt);
            let tx0 = tile.dest_pt.x_pt;
            let ty0 = tile.dest_pt.y_pt;
            let tx1 = tx0 + tile.dest_pt.width_pt;
            let ty1 = ty0 + tile.dest_pt.height_pt;
            max_x > tx0 - GEOMETRY_TOLERANCE_PT
                && min_x < tx1 + GEOMETRY_TOLERANCE_PT
                && max_y > ty0 - GEOMETRY_TOLERANCE_PT
                && min_y < ty1 + GEOMETRY_TOLERANCE_PT
        };
        // At 7.2 pt or 0.4 pt gap on 6x4, 3 squares fit as 3x1 (6 unique x + 2 unique y = 16 lines).
        // At 0.0 pt gap on 6x4, 3 squares fit as 3x1 (4 unique x + 2 unique y = 12 lines).
        for (gap_pt, expected_lines) in [(0.1 * POINTS_PER_INCH, 16), (0.4, 16), (0.0, 12)] {
            let plan = plan_multi_photo_sheet(&MultiPhotoSheetConfig {
                page_size_pt: page,
                printable_rect_pt: taller,
                orientation: PageOrientation::Landscape,
                tile_width_pt: square_pt,
                tile_height_pt: square_pt,
                gap_pt,
                trim_marks: true,
                slots: slots.clone(),
            })
            .expect("trim marks fit on 4.0 in height");
            assert_eq!(plan.trim_marks_outcome, TrimMarksOutcome::Fit);
            assert_eq!(plan.trim_mark_lines.len(), expected_lines);
            for line in &plan.trim_mark_lines {
                for tile in &plan.tiles {
                    assert!(
                        !segment_hits_tile(line, tile),
                        "gap={gap_pt}: trim mark {line:?} intersected tile {tile:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn printer_recheck_enforces_zero_jobs_on_changes_scaling_or_cancel() {
        let us_page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let us_printable = PrintableRectPt {
            left_pt: 9.0,
            top_pt: 9.0,
            width_pt: us_page.width_pt - 18.0,
            height_pt: us_page.height_pt - 18.0,
        };
        let exact_snapshot = PrinterGeometrySnapshot {
            page_size_pt: us_page,
            orientation: PageOrientation::Landscape,
            printable_rect_pt: us_printable,
            dpi_x: 300,
            dpi_y: 300,
            scaling: classify_win32_driver_scaling(16, 100, 0, false),
        };
        let recompute = |snap: PrinterGeometrySnapshot| {
            plan_single_photo(
                (3000, 2000),
                snap.page_size_pt,
                snap.printable_rect_pt,
                snap.orientation,
                PrintSizingMode::ExactSize {
                    width_pt: 1.8 * POINTS_PER_INCH,
                    height_pt: 1.8 * POINTS_PER_INCH,
                    lock_aspect: false,
                    offset_x: 0.0,
                    offset_y: 0.0,
                },
            )
        };

        let plan = recompute(exact_snapshot).expect("plan");
        assert_eq!(
            recheck_printer_settings(&plan, PrintDialogAction::Print, exact_snapshot, recompute),
            RecheckOutcome::SubmitOneJob
        );
        assert_eq!(
            recheck_printer_settings(&plan, PrintDialogAction::Apply, exact_snapshot, recompute),
            RecheckOutcome::ApplyUpdatedPreview(exact_snapshot)
        );
        assert_eq!(
            recheck_printer_settings(&plan, PrintDialogAction::Cancel, exact_snapshot, recompute),
            RecheckOutcome::Cancelled
        );

        let unverified = PrinterGeometrySnapshot {
            scaling: classify_win32_driver_scaling(0, 100, 0, false),
            ..exact_snapshot
        };
        assert_eq!(
            recheck_printer_settings(&plan, PrintDialogAction::Print, unverified, recompute),
            RecheckOutcome::BlockedIncompatibleScaling {
                snapshot: unverified,
                scaling: DriverScalingStatus::Unknown,
            }
        );
        let fit = plan_single_photo(
            (3000, 2000),
            us_page,
            us_printable,
            PageOrientation::Landscape,
            PrintSizingMode::Fit,
        )
        .expect("fit plan");
        assert_eq!(
            recheck_printer_settings(
                &fit,
                PrintDialogAction::Print,
                unverified,
                |_| unreachable!()
            ),
            RecheckOutcome::SubmitOneJob
        );

        let metric_page = PaperStock::Photo10x15Cm.page_size(PageOrientation::Landscape);
        let metric_snap = PrinterGeometrySnapshot {
            page_size_pt: metric_page,
            orientation: PageOrientation::Landscape,
            printable_rect_pt: PrintableRectPt {
                left_pt: 9.0,
                top_pt: 9.0,
                width_pt: metric_page.width_pt - 18.0,
                height_pt: metric_page.height_pt - 18.0,
            },
            dpi_x: 300,
            dpi_y: 300,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        assert_eq!(
            recheck_printer_settings(&plan, PrintDialogAction::Print, metric_snap, recompute),
            RecheckOutcome::NeedsReconfirmation(metric_snap)
        );
    }

    #[test]
    fn printer_recheck_blocks_clipping_margins_and_incompatible_scaling() {
        let us_page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let us_printable = PrintableRectPt {
            left_pt: 9.0,
            top_pt: 9.0,
            width_pt: us_page.width_pt - 18.0,
            height_pt: us_page.height_pt - 18.0,
        };
        let plan = plan_single_photo(
            (3000, 2000),
            us_page,
            us_printable,
            PageOrientation::Landscape,
            PrintSizingMode::ExactSize {
                width_pt: 1.8 * POINTS_PER_INCH,
                height_pt: 1.8 * POINTS_PER_INCH,
                lock_aspect: false,
                offset_x: 0.0,
                offset_y: 0.0,
            },
        )
        .expect("plan");
        let recompute = |snap: PrinterGeometrySnapshot| {
            plan_single_photo(
                (3000, 2000),
                snap.page_size_pt,
                snap.printable_rect_pt,
                snap.orientation,
                PrintSizingMode::ExactSize {
                    width_pt: 1.8 * POINTS_PER_INCH,
                    height_pt: 1.8 * POINTS_PER_INCH,
                    lock_aspect: false,
                    offset_x: 0.0,
                    offset_y: 0.0,
                },
            )
        };
        let tight_snap = PrinterGeometrySnapshot {
            page_size_pt: us_page,
            orientation: PageOrientation::Landscape,
            printable_rect_pt: PrintableRectPt {
                left_pt: 180.0,
                top_pt: 9.0,
                width_pt: 100.0,
                height_pt: 270.0,
            },
            dpi_x: 300,
            dpi_y: 300,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        assert!(matches!(
            recheck_printer_settings(&plan, PrintDialogAction::Print, tight_snap, recompute),
            RecheckOutcome::BlockedMarginsClip { .. }
        ));

        for scaling in [
            DriverScalingStatus::ScaledPercent(95),
            DriverScalingStatus::BorderlessAutoExpand,
            DriverScalingStatus::Unknown,
        ] {
            let scaled_snap = PrinterGeometrySnapshot {
                page_size_pt: us_page,
                orientation: PageOrientation::Landscape,
                printable_rect_pt: us_printable,
                dpi_x: 300,
                dpi_y: 300,
                scaling,
            };
            assert_eq!(
                recheck_printer_settings(&plan, PrintDialogAction::Print, scaled_snap, recompute),
                RecheckOutcome::BlockedIncompatibleScaling {
                    snapshot: scaled_snap,
                    scaling,
                }
            );
        }
    }

    #[test]
    fn preview_matches_print_tile_for_every_alpha_level() {
        let mut source = test_image(256, 1);
        for (pixel, alpha) in source
            .rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(0..=255_u8)
        {
            pixel.copy_from_slice(&[19, 97, 208, alpha]);
        }
        let tile = render_print_tile_rgb24(
            &source,
            Rect {
                x: 0,
                y: 0,
                width: 256,
                height: 1,
            },
        )
        .unwrap();
        let display = crate::display_output::DisplayOutputNormalizer::identity();
        let (preview, percent) = display.print_preview(&source.rgba, None).unwrap();
        assert!(percent.is_none());
        assert_eq!(preview.len(), 256 * 4);
        for (shown, printed) in preview
            .as_chunks::<4>()
            .0
            .iter()
            .zip(tile.rgb.as_chunks::<3>().0)
        {
            assert_eq!(shown[3], 255);
            assert_eq!(&shown[..3], printed);
        }
    }

    #[test]
    fn tile_rgb_compositing_and_dib_packing_and_device_offsets_are_exact() {
        let mut source = test_image(3, 2);
        // Pixel (1, 0): opaque red; pixel (2, 0): 0 alpha -> white paper; pixel (1, 1): ~50% black
        source.rgba[4..8].copy_from_slice(&[200, 10, 20, 255]);
        source.rgba[8..12].copy_from_slice(&[0, 0, 0, 0]);
        source.rgba[16..20].copy_from_slice(&[0, 0, 0, 128]);
        let tile = render_print_tile_rgb24(
            &source,
            Rect {
                x: 1,
                y: 0,
                width: 2,
                height: 2,
            },
        )
        .expect("tile");
        assert_eq!(tile.width, 2);
        assert_eq!(tile.height, 2);
        assert_eq!(&tile.rgb[0..3], &[200, 10, 20]);
        assert_eq!(&tile.rgb[3..6], &[255, 255, 255]);
        assert!(tile.rgb[6] > 170 && tile.rgb[6] < 200);

        let dib = pack_bgr24_top_down_dib(&tile).expect("dib");
        // Width 2 * 3 = 6 bytes -> padded to 8 bytes per row * 2 rows = 16 bytes
        assert_eq!(dib.len(), 16);
        assert_eq!(&dib[0..3], &[20, 10, 200]);
        assert_eq!(&dib[6..8], &[0, 0]);

        let snap = PrinterGeometrySnapshot {
            page_size_pt: PageSizePt {
                width_pt: 432.0,
                height_pt: 288.0,
            },
            orientation: PageOrientation::Landscape,
            printable_rect_pt: PrintableRectPt {
                left_pt: 18.0,
                top_pt: 36.0,
                width_pt: 396.0,
                height_pt: 234.0,
            },
            dpi_x: 300,
            dpi_y: 300,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        let rect = device_rect_for_page_rect(
            RectPt {
                x_pt: 90.0,
                y_pt: 108.0,
                width_pt: 144.0,
                height_pt: 72.0,
            },
            &snap,
        )
        .expect("device rect");
        assert_eq!(
            rect,
            DeviceRectPx {
                x: 300,
                y: 300,
                width: 600,
                height: 300,
            }
        );
    }

    #[test]
    fn zero_gap_metric_tiles_share_device_edges_with_trim_marks() {
        let orientation = PageOrientation::Landscape;
        let page_size_pt = PaperStock::Photo4x6In.page_size(orientation);
        let printable_rect_pt = PrintableRectPt {
            left_pt: 7.2,
            top_pt: 7.2,
            width_pt: page_size_pt.width_pt - 14.4,
            height_pt: page_size_pt.height_pt - 14.4,
        };
        let side = MeasurementUnit::Millimeters.to_points(46.0);
        let plan = plan_multi_photo_sheet(&MultiPhotoSheetConfig {
            page_size_pt,
            printable_rect_pt,
            orientation,
            tile_width_pt: side,
            tile_height_pt: side,
            gap_pt: 0.0,
            trim_marks: true,
            slots: vec![
                MultiPhotoSlotSpec {
                    source_size: (1200, 1200),
                    offset_x: 0.0,
                    offset_y: 0.0,
                };
                3
            ],
        })
        .expect("three tiles fit");
        let snapshot = PrinterGeometrySnapshot {
            page_size_pt,
            printable_rect_pt,
            orientation,
            dpi_x: 300,
            dpi_y: 600,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        // Each side spans about 543.307 horizontal pixels. The center tile
        // needs the extra pixel to reach the third tile's left edge.
        let edges = [55, 598, 1142, 1685];
        assert_eq!(plan.tiles.len(), 3);
        for (tile, pair) in plan.tiles.iter().zip(edges.windows(2)) {
            let rect = device_rect_for_page_rect(tile.dest_pt, &snapshot).expect("device tile");
            assert_eq!([rect.x, rect.x + rect.width], pair);
            assert_eq!([rect.y, rect.y + rect.height], [597, 1683]);
        }
        for edge in edges {
            assert!(plan.trim_mark_lines.iter().any(|line| {
                (line.x0_pt - line.x1_pt).abs() < LAYOUT_EPSILON_PT
                    && device_point_for_page_point(line.x0_pt, line.y0_pt, &snapshot)
                        .is_some_and(|(x, _)| x == edge)
            }));
        }
    }

    #[test]
    fn zero_gap_tiles_share_half_pixel_edges_at_300_dpi() {
        let orientation = PageOrientation::Landscape;
        let page_size_pt = PaperStock::Photo4x6In.page_size(orientation);
        let printable_rect_pt = PrintableRectPt {
            left_pt: 18.0,
            top_pt: 18.0,
            width_pt: 396.0,
            height_pt: 252.0,
        };
        let side = MeasurementUnit::Inches.to_points(1.35);
        let plan = plan_multi_photo_sheet(&MultiPhotoSheetConfig {
            page_size_pt,
            printable_rect_pt,
            orientation,
            tile_width_pt: side,
            tile_height_pt: side,
            gap_pt: 0.0,
            trim_marks: true,
            slots: vec![
                MultiPhotoSlotSpec {
                    source_size: (405, 405),
                    offset_x: 0.0,
                    offset_y: 0.0,
                };
                3
            ],
        })
        .expect("three squares fit");
        let snapshot = PrinterGeometrySnapshot {
            page_size_pt,
            printable_rect_pt,
            orientation,
            dpi_x: 300,
            dpi_y: 300,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        // Centering 1215 pixels on a 1650-pixel printable width puts every
        // edge exactly halfway between device pixels, starting at 217.5.
        assert_eq!(plan.tiles.len(), 3);
        for (tile, x) in plan.tiles.iter().zip([218, 623, 1028]) {
            let rect = device_rect_for_page_rect(tile.dest_pt, &snapshot).expect("device tile");
            assert_eq!((rect.x, rect.width), (x, 405));
            assert_eq!((rect.y, rect.height), (323, 405));
        }
        // A genuinely off-center edge still rounds to the nearest pixel.
        let left = plan.tiles[0].dest_pt.x_pt;
        let top = plan.tiles[0].dest_pt.y_pt;
        assert_eq!(
            device_point_for_page_point(left - 1e-6, top + 1e-6, &snapshot),
            Some((217, 323))
        );
    }

    #[test]
    fn device_rect_rejects_collapsed_edges_and_overflow() {
        let orientation = PageOrientation::Landscape;
        let page_size_pt = PaperStock::Photo4x6In.page_size(orientation);
        let snapshot = PrinterGeometrySnapshot {
            page_size_pt,
            printable_rect_pt: PrintableRectPt {
                left_pt: 0.0,
                top_pt: 0.0,
                width_pt: page_size_pt.width_pt,
                height_pt: page_size_pt.height_pt,
            },
            orientation,
            dpi_x: 72,
            dpi_y: 72,
            scaling: DriverScalingStatus::Exact100Percent,
        };
        let max = f64::from(i32::MAX);
        for (x_pt, width_pt) in [(0.0, 0.1), (max, 1.0), (-1.0, max + 1.0)] {
            let dest = RectPt {
                x_pt,
                y_pt: 0.0,
                width_pt,
                height_pt: 1.0,
            };
            assert_eq!(device_rect_for_page_rect(dest, &snapshot), None);
        }
    }

    #[test]
    fn win32_driver_scaling_classifier_detects_exact_scaled_nup_and_borderless() {
        assert_eq!(
            classify_win32_driver_scaling(16, 100, 0, false),
            DriverScalingStatus::Exact100Percent
        );
        assert_eq!(
            classify_win32_driver_scaling(16, 95, 0, false),
            DriverScalingStatus::ScaledPercent(95)
        );
        assert_eq!(
            classify_win32_driver_scaling(0, 100, 0, false),
            DriverScalingStatus::Unknown
        );
        assert_eq!(
            classify_win32_driver_scaling(16 | 64, 100, 2, false),
            DriverScalingStatus::Exact100Percent
        );
        assert_eq!(
            classify_win32_driver_scaling(16 | 64, 100, 0, false),
            DriverScalingStatus::Unknown
        );
        assert_eq!(
            classify_win32_driver_scaling(0, 0, 0, false),
            DriverScalingStatus::Unknown
        );
        assert_eq!(
            classify_win32_driver_scaling(64, 100, 1, false),
            DriverScalingStatus::ScaledPercent(0)
        );
        assert_eq!(
            classify_win32_driver_scaling(16, 100, 0, true),
            DriverScalingStatus::BorderlessAutoExpand
        );
    }

    #[test]
    fn custom_paper_validation_rejects_non_finite_zero_negative_and_oversized_edges() {
        for bad in [
            (0.0, 432.0),
            (288.0, -5.0),
            (f64::NAN, 432.0),
            (f64::INFINITY, 432.0),
            (MAX_PAPER_EDGE_PT + 1.0, 432.0),
        ] {
            assert_eq!(
                PaperStock::validate_custom_pt(bad.0, bad.1),
                Err(PrintValidationError::InvalidExactDimensions)
            );
        }
        let custom = PaperStock::validate_custom_pt(500.0, 350.0).expect("valid custom");
        assert_eq!(custom.portrait_points(), (350.0, 500.0));

        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 0.0,
            top_pt: 0.0,
            width_pt: page.width_pt,
            height_pt: page.height_pt,
        };
        let high_plan = plan_single_photo(
            (3000, 2000),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::Fit,
        )
        .expect("high ppi");
        assert_eq!(high_plan.resolution_quality(), PrintResolutionQuality::High);
        assert!(high_plan.min_effective_ppi >= 499.0);

        let low_plan = plan_single_photo(
            (600, 400),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::Fit,
        )
        .expect("low ppi");
        assert_eq!(low_plan.resolution_quality(), PrintResolutionQuality::Low);
        assert!(low_plan.min_effective_ppi < 150.0);
    }

    #[test]
    fn compute_aspect_crop_handles_non_finite_dimensions_and_offsets() {
        let full = Rect {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
        };
        assert_eq!(
            compute_aspect_crop((300, 200), f64::NAN, 100.0, 0.0, 0.0),
            full
        );
        assert_eq!(
            compute_aspect_crop((300, 200), 100.0, f64::INFINITY, 0.0, 0.0),
            full
        );
        let centered = compute_aspect_crop((300, 200), 100.0, 100.0, 0.0, 0.0);
        assert_eq!(
            compute_aspect_crop((300, 200), 100.0, 100.0, f32::NAN, f32::INFINITY),
            centered
        );
    }

    #[test]
    fn small_custom_paper_default_printable_rect_stays_valid_and_centered() {
        for (w, h) in [(10.0, 10.0), (18.0, 18.0), (35.0, 35.0), (0.5, 0.5)] {
            let stock = PaperStock::validate_custom_pt(w, h).unwrap();
            let page = stock.page_size(PageOrientation::Portrait);
            let printable = stock.default_printable_rect(PageOrientation::Portrait);
            assert!(
                validate_printable(page, printable).is_ok(),
                "invalid printable rect {printable:?} for page {page:?}"
            );
            assert!(printable.left_pt + printable.width_pt <= page.width_pt + 1e-9);
            assert!(printable.top_pt + printable.height_pt <= page.height_pt + 1e-9);
        }
    }
}

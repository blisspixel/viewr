//! Pure composition guide geometry for crop and full-image viewing overlays.
//!
//! Coordinates stay in local rectangle space `[0..width] x [0..height]` so the
//! UI module only maps points by `rect.min + point` with no geometric logic in
//! rendering code.

/// Composition guide overlays available in Crop and View modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompositionGuide {
    /// No composition overlay.
    #[default]
    Off,
    /// Standard 3x3 rule-of-thirds grid.
    RuleOfThirds,
    /// Phi grid (0.382 / 0.618 proportions).
    GoldenRatio,
    /// Continuous Fibonacci / golden-section spiral with golden subdivisions.
    GoldenSpiral,
    /// Main diagonal with two perpendicular altitudes.
    GoldenTriangles,
    /// Corner-to-corner symmetry diagonals.
    Diagonals,
    /// Center crosshairs and alignment reticle.
    CenterCrosshair,
}

impl CompositionGuide {
    /// Ordered list of every composition guide option.
    pub const ALL: [Self; 7] = [
        Self::Off,
        Self::RuleOfThirds,
        Self::GoldenRatio,
        Self::GoldenSpiral,
        Self::GoldenTriangles,
        Self::Diagonals,
        Self::CenterCrosshair,
    ];

    /// Cycle to the next composition guide option.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Off => Self::RuleOfThirds,
            Self::RuleOfThirds => Self::GoldenRatio,
            Self::GoldenRatio => Self::GoldenSpiral,
            Self::GoldenSpiral => Self::GoldenTriangles,
            Self::GoldenTriangles => Self::Diagonals,
            Self::Diagonals => Self::CenterCrosshair,
            Self::CenterCrosshair => Self::Off,
        }
    }

    /// Cataloged English label for menu and toolbar controls.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::RuleOfThirds => "Rule of Thirds",
            Self::GoldenRatio => "Golden Ratio",
            Self::GoldenSpiral => "Golden Spiral",
            Self::GoldenTriangles => "Golden Triangles",
            Self::Diagonals => "Diagonals",
            Self::CenterCrosshair => "Center Crosshair",
        }
    }

    /// Whether flipping / rotating orientation alters this overlay's geometry.
    #[must_use]
    pub const fn supports_orientation(self) -> bool {
        matches!(self, Self::GoldenSpiral | Self::GoldenTriangles)
    }
}

/// Orientation flip state for asymmetric composition guides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuideOrientation {
    /// Mirror guide horizontally across the active rectangle center.
    pub flip_x: bool,
    /// Mirror guide vertically across the active rectangle center.
    pub flip_y: bool,
}

impl GuideOrientation {
    /// Step through all four corner orientations clockwise.
    #[must_use]
    pub const fn next(self) -> Self {
        match (self.flip_x, self.flip_y) {
            (false, false) => Self {
                flip_x: true,
                flip_y: false,
            },
            (true, false) => Self {
                flip_x: true,
                flip_y: true,
            },
            (true, true) => Self {
                flip_x: false,
                flip_y: true,
            },
            (false, true) => Self {
                flip_x: false,
                flip_y: false,
            },
        }
    }
}

/// Computed composition guide line segments and polylines in local `[0..width] x [0..height]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuideGeometry {
    /// Main structural composition lines or diagonals.
    pub primary_lines: Vec<([f32; 2], [f32; 2])>,
    /// Secondary structural lines (spiral subdivision edges, reticle box).
    pub subtle_lines: Vec<([f32; 2], [f32; 2])>,
    /// Continuous curves represented as ordered polyline vertices.
    pub curves: Vec<Vec<[f32; 2]>>,
}

/// Number of nested golden-ratio spiral subdivisions.
const SPIRAL_STAGES: usize = 9;
/// Line segments used per quarter-turn arc of the golden spiral.
const SPIRAL_ARC_SEGMENTS: usize = 16;

fn transform_point(
    point: [f32; 2],
    orientation: GuideOrientation,
    width: f32,
    height: f32,
) -> [f32; 2] {
    [
        if orientation.flip_x {
            width - point[0]
        } else {
            point[0]
        },
        if orientation.flip_y {
            height - point[1]
        } else {
            point[1]
        },
    ]
}

fn transform_segment(
    start: [f32; 2],
    end: [f32; 2],
    orientation: GuideOrientation,
    width: f32,
    height: f32,
) -> ([f32; 2], [f32; 2]) {
    (
        transform_point(start, orientation, width, height),
        transform_point(end, orientation, width, height),
    )
}

fn phi_inverse() -> f32 {
    (5.0_f32.sqrt() - 1.0) * 0.5
}

fn push_axis_grid(out: &mut Vec<([f32; 2], [f32; 2])>, width: f32, height: f32, frac: f32) {
    let x1 = width * frac;
    let x2 = width * (1.0 - frac);
    let y1 = height * frac;
    let y2 = height * (1.0 - frac);
    out.push(([x1, 0.0], [x1, height]));
    out.push(([x2, 0.0], [x2, height]));
    out.push(([0.0, y1], [width, y1]));
    out.push(([0.0, y2], [width, y2]));
}

fn build_golden_spiral(
    orientation: GuideOrientation,
    width: f32,
    height: f32,
    out: &mut GuideGeometry,
) {
    let ratio = phi_inverse();
    let mut rx = 0.0_f32;
    let mut ry = 0.0_f32;
    let mut rw = width;
    let mut rh = height;
    let mut curve = Vec::with_capacity(SPIRAL_STAGES * SPIRAL_ARC_SEGMENTS + 1);

    for stage in 0..SPIRAL_STAGES {
        let (cx, cy, ax, ay, start_angle, end_angle, div_a, div_b, next_rect) = match stage % 4 {
            0 => {
                let cut_w = rw * ratio;
                (
                    rx + cut_w,
                    ry + rh,
                    cut_w,
                    rh,
                    std::f32::consts::PI,
                    1.5 * std::f32::consts::PI,
                    [rx + cut_w, ry],
                    [rx + cut_w, ry + rh],
                    (rx + cut_w, ry, rw - cut_w, rh),
                )
            }
            1 => {
                let cut_h = rh * ratio;
                (
                    rx,
                    ry + cut_h,
                    rw,
                    cut_h,
                    1.5 * std::f32::consts::PI,
                    2.0 * std::f32::consts::PI,
                    [rx, ry + cut_h],
                    [rx + rw, ry + cut_h],
                    (rx, ry + cut_h, rw, rh - cut_h),
                )
            }
            2 => {
                let rem_w = rw * (1.0 - ratio);
                let cut_w = rw * ratio;
                (
                    rx + rem_w,
                    ry,
                    cut_w,
                    rh,
                    0.0,
                    0.5 * std::f32::consts::PI,
                    [rx + rem_w, ry],
                    [rx + rem_w, ry + rh],
                    (rx, ry, rem_w, rh),
                )
            }
            _ => {
                let rem_h = rh * (1.0 - ratio);
                let cut_h = rh * ratio;
                (
                    rx + rw,
                    ry + rem_h,
                    rw,
                    cut_h,
                    0.5 * std::f32::consts::PI,
                    std::f32::consts::PI,
                    [rx, ry + rem_h],
                    [rx + rw, ry + rem_h],
                    (rx, ry, rw, rem_h),
                )
            }
        };

        out.subtle_lines
            .push(transform_segment(div_a, div_b, orientation, width, height));

        let step_start = usize::from(stage > 0);
        for step in step_start..=SPIRAL_ARC_SEGMENTS {
            let t = step as f32 / SPIRAL_ARC_SEGMENTS as f32;
            let angle = start_angle + (end_angle - start_angle) * t;
            let pt = [cx + ax * angle.cos(), cy + ay * angle.sin()];
            curve.push(transform_point(pt, orientation, width, height));
        }

        (rx, ry, rw, rh) = next_rect;
    }

    if !curve.is_empty() {
        out.curves.push(curve);
    }
}

fn build_golden_triangles(
    orientation: GuideOrientation,
    width: f32,
    height: f32,
    out: &mut GuideGeometry,
) {
    // Diagonal from bottom-left (0, height) to top-right (width, 0).
    let diag_start = [0.0, height];
    let diag_end = [width, 0.0];
    let w = f64::from(width);
    let h = f64::from(height);
    let len_sq = w * w + h * h;
    if !len_sq.is_finite() || len_sq <= 0.0 {
        return;
    }
    #[allow(clippy::cast_possible_truncation)]
    let top_left_t = ((h * h) / len_sq) as f32;
    let bottom_right_t = 1.0 - top_left_t;
    let top_left_foot = [top_left_t * width, height * (1.0 - top_left_t)];
    let bottom_right_foot = [bottom_right_t * width, height * (1.0 - bottom_right_t)];

    out.primary_lines.push(transform_segment(
        diag_start,
        diag_end,
        orientation,
        width,
        height,
    ));
    out.primary_lines.push(transform_segment(
        [0.0, 0.0],
        top_left_foot,
        orientation,
        width,
        height,
    ));
    out.primary_lines.push(transform_segment(
        [width, height],
        bottom_right_foot,
        orientation,
        width,
        height,
    ));
}

/// Compute local `[0..width] x [0..height]` lines and curves for `guide`.
#[must_use]
pub fn compute_guide_geometry(
    guide: CompositionGuide,
    orientation: GuideOrientation,
    width: f32,
    height: f32,
) -> GuideGeometry {
    let mut geometry = GuideGeometry::default();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return geometry;
    }
    match guide {
        CompositionGuide::Off => {}
        CompositionGuide::RuleOfThirds => {
            push_axis_grid(&mut geometry.primary_lines, width, height, 1.0 / 3.0);
        }
        CompositionGuide::GoldenRatio => {
            push_axis_grid(
                &mut geometry.primary_lines,
                width,
                height,
                1.0 - phi_inverse(),
            );
        }
        CompositionGuide::GoldenSpiral => {
            build_golden_spiral(orientation, width, height, &mut geometry);
        }
        CompositionGuide::GoldenTriangles => {
            build_golden_triangles(orientation, width, height, &mut geometry);
        }
        CompositionGuide::Diagonals => {
            geometry.primary_lines.push(([0.0, 0.0], [width, height]));
            geometry.primary_lines.push(([width, 0.0], [0.0, height]));
        }
        CompositionGuide::CenterCrosshair => {
            let cx = width * 0.5;
            let cy = height * 0.5;
            geometry.primary_lines.push(([cx, 0.0], [cx, height]));
            geometry.primary_lines.push(([0.0, cy], [width, cy]));
            let half = (width.min(height) * 0.04).clamp(4.0, 16.0);
            if half * 2.0 < width && half * 2.0 < height {
                let left = cx - half;
                let right = cx + half;
                let top = cy - half;
                let bottom = cy + half;
                geometry.subtle_lines.push(([left, top], [right, top]));
                geometry.subtle_lines.push(([right, top], [right, bottom]));
                geometry
                    .subtle_lines
                    .push(([right, bottom], [left, bottom]));
                geometry.subtle_lines.push(([left, bottom], [left, top]));
            }
        }
    }
    geometry
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::is_cataloged;

    #[test]
    fn guide_labels_are_cataloged_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for guide in CompositionGuide::ALL {
            assert!(
                is_cataloged(guide.label()),
                "missing label: {}",
                guide.label()
            );
            assert!(seen.insert(guide.label()));
        }
    }

    #[test]
    fn next_cycles_through_every_guide_back_to_off() {
        let mut current = CompositionGuide::Off;
        let mut visited = Vec::new();
        for _ in 0..CompositionGuide::ALL.len() {
            visited.push(current);
            current = current.next();
        }
        assert_eq!(visited.as_slice(), &CompositionGuide::ALL);
        assert_eq!(current, CompositionGuide::Off);
    }

    #[test]
    fn orientation_cycles_all_four_quadrants() {
        let mut orientation = GuideOrientation::default();
        let mut states = Vec::new();
        for _ in 0..4 {
            states.push((orientation.flip_x, orientation.flip_y));
            orientation = orientation.next();
        }
        assert_eq!(
            states,
            vec![(false, false), (true, false), (true, true), (false, true)]
        );
        assert_eq!(orientation, GuideOrientation::default());
    }

    #[test]
    fn non_positive_or_non_finite_dimensions_return_empty_geometry() {
        for (w, h) in [
            (0.0, 100.0),
            (100.0, 0.0),
            (-5.0, 10.0),
            (f32::NAN, 10.0),
            (f32::INFINITY, 10.0),
        ] {
            for guide in CompositionGuide::ALL {
                let geom = compute_guide_geometry(guide, GuideOrientation::default(), w, h);
                assert_eq!(geom, GuideGeometry::default());
            }
        }
    }

    #[test]
    fn rule_of_thirds_and_golden_ratio_emit_exact_grid_lines() {
        let rot = compute_guide_geometry(
            CompositionGuide::RuleOfThirds,
            GuideOrientation::default(),
            300.0,
            150.0,
        );
        assert_eq!(rot.primary_lines.len(), 4);
        assert!((rot.primary_lines[0].0[0] - 100.0).abs() < 1e-4);
        assert!((rot.primary_lines[1].0[0] - 200.0).abs() < 1e-4);
        assert!((rot.primary_lines[2].0[1] - 50.0).abs() < 1e-4);
        assert!((rot.primary_lines[3].0[1] - 100.0).abs() < 1e-4);

        let phi = compute_guide_geometry(
            CompositionGuide::GoldenRatio,
            GuideOrientation::default(),
            1000.0,
            1000.0,
        );
        assert_eq!(phi.primary_lines.len(), 4);
        assert!((phi.primary_lines[0].0[0] - 381.966).abs() < 0.01);
        assert!((phi.primary_lines[1].0[0] - 618.034).abs() < 0.01);
    }

    #[test]
    fn golden_spiral_is_continuous_and_stays_inside_rect_in_all_orientations() {
        for (w, h) in [(600.0, 400.0), (400.0, 600.0), (300.0, 300.0)] {
            let mut orientation = GuideOrientation::default();
            for _ in 0..4 {
                let geom =
                    compute_guide_geometry(CompositionGuide::GoldenSpiral, orientation, w, h);
                assert_eq!(geom.subtle_lines.len(), SPIRAL_STAGES);
                assert_eq!(geom.curves.len(), 1);
                let curve = &geom.curves[0];
                assert_eq!(curve.len(), SPIRAL_STAGES * SPIRAL_ARC_SEGMENTS + 1);
                for pt in curve {
                    assert!(
                        pt[0] >= -1e-3 && pt[0] <= w + 1e-3 && pt[1] >= -1e-3 && pt[1] <= h + 1e-3,
                        "point {pt:?} escaped {w}x{h}"
                    );
                }
                for pair in curve.windows(2) {
                    let dist = (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
                    assert!(dist < w.max(h) * 0.2, "unexpected spiral jump {dist}");
                }
                orientation = orientation.next();
            }
        }
    }

    #[test]
    fn golden_triangles_altitudes_are_perpendicular_to_diagonal() {
        for (w, h) in [(600.0, 400.0), (320.0, 700.0), (500.0, 500.0)] {
            let mut orientation = GuideOrientation::default();
            for _ in 0..4 {
                let geom =
                    compute_guide_geometry(CompositionGuide::GoldenTriangles, orientation, w, h);
                assert_eq!(geom.primary_lines.len(), 3);
                let diag = geom.primary_lines[0];
                let d_vec = [diag.1[0] - diag.0[0], diag.1[1] - diag.0[1]];
                let d_len = d_vec[0].hypot(d_vec[1]);
                for alt in &geom.primary_lines[1..] {
                    let a_vec = [alt.1[0] - alt.0[0], alt.1[1] - alt.0[1]];
                    let a_len = a_vec[0].hypot(a_vec[1]);
                    let cos_angle = (d_vec[0] * a_vec[0] + d_vec[1] * a_vec[1]) / (d_len * a_len);
                    assert!(
                        cos_angle.abs() < 1e-5,
                        "altitude not perpendicular: cos={cos_angle}"
                    );
                }
                orientation = orientation.next();
            }
        }
    }

    #[test]
    fn golden_triangles_stay_finite_for_huge_dimensions() {
        let geom = compute_guide_geometry(
            CompositionGuide::GoldenTriangles,
            GuideOrientation::default(),
            1e20_f32,
            1e20_f32,
        );
        assert_eq!(geom.primary_lines.len(), 3);
        for (a, b) in geom.primary_lines {
            assert!(a[0].is_finite() && a[1].is_finite());
            assert!(b[0].is_finite() && b[1].is_finite());
        }
    }
}

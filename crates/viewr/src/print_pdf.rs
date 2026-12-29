//! Pure-Rust exact-point PDF 1.4 export for physical print verification and fallback.
//!
//! Emits exact `/MediaBox` page dimensions and `/Image` `XObjects` compressed
//! losslessly with zlib (`FlateDecode`), with no local paths, timestamps,
//! usernames, or application metadata.

use std::fmt::Write as _;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::Arc;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::decode::DecodedImage;
use crate::error::Error;
use crate::print_layout::{ResolvedPrintPlan, RgbImageBuffer, TrimMarksOutcome};

fn rounded_pdf_number(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn format_pdf_number(value: f64) -> String {
    let bounded = if value.is_finite() {
        value.clamp(-1_000_000.0, 1_000_000.0)
    } else {
        0.0
    };
    let rounded = rounded_pdf_number(bounded);
    if (rounded - rounded.round()).abs() < 1e-6 {
        format!("{}", rounded.round() as i64)
    } else {
        let mut s = format!("{rounded:.4}");
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        s
    }
}

fn zlib_compress(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(bytes)
        .map_err(|error| Error::Encode(format!("PDF image compression failed: {error}")))?;
    encoder
        .finish()
        .map_err(|error| Error::Encode(format!("PDF image compression failed: {error}")))
}

fn build_pdf_content_stream(plan: &ResolvedPrintPlan) -> String {
    let mut content = String::new();
    for (index, placement) in plan.tiles.iter().enumerate() {
        let dest = placement.dest_pt;
        // PDF user space originates at the bottom-left of /MediaBox.
        let pdf_y = plan.page_size_pt.height_pt - (dest.y_pt + dest.height_pt);
        let _ = writeln!(
            content,
            "q {} 0 0 {} {} {} cm /Im{index} Do Q",
            format_pdf_number(dest.width_pt),
            format_pdf_number(dest.height_pt),
            format_pdf_number(dest.x_pt),
            format_pdf_number(pdf_y),
        );
    }
    if plan.trim_marks_outcome == TrimMarksOutcome::Fit && !plan.trim_mark_lines.is_empty() {
        content.push_str("q 0.5 w 0 0 0 RG\n");
        for line in &plan.trim_mark_lines {
            let pdf_y0 = plan.page_size_pt.height_pt - line.y0_pt;
            let pdf_y1 = plan.page_size_pt.height_pt - line.y1_pt;
            let _ = writeln!(
                content,
                "{} {} m {} {} l S",
                format_pdf_number(line.x0_pt),
                format_pdf_number(pdf_y0),
                format_pdf_number(line.x1_pt),
                format_pdf_number(pdf_y1),
            );
        }
        content.push_str("Q\n");
    }
    content
}

struct CompressedPdfTile {
    width: u32,
    height: u32,
    compressed: Vec<u8>,
}

struct CountingWriter<W> {
    inner: W,
    written: usize,
}

impl<W: Write> CountingWriter<W> {
    const fn new(inner: W) -> Self {
        Self { inner, written: 0 }
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.written = self
            .written
            .checked_add(bytes.len())
            .ok_or_else(|| Error::Encode("PDF output exceeds address space".into()))?;
        self.inner
            .write_all(bytes)
            .map_err(|error| Error::Encode(format!("failed to write PDF output: {error}")))
    }

    fn into_inner(self) -> W {
        self.inner
    }
}

fn validate_pdf_plan(plan: &ResolvedPrintPlan) -> Result<(), Error> {
    if plan.tiles.is_empty() {
        return Err(Error::Encode(
            "PDF export requires at least one print tile".into(),
        ));
    }
    if !plan.page_size_pt.width_pt.is_finite()
        || !plan.page_size_pt.height_pt.is_finite()
        || rounded_pdf_number(plan.page_size_pt.width_pt) <= 0.0
        || rounded_pdf_number(plan.page_size_pt.height_pt) <= 0.0
        || plan.page_size_pt.width_pt > crate::print_layout::MAX_PAPER_EDGE_PT
        || plan.page_size_pt.height_pt > crate::print_layout::MAX_PAPER_EDGE_PT
    {
        return Err(Error::Encode(
            "PDF export page dimensions are invalid".into(),
        ));
    }
    // Even a positive dimension can become zero at PDF precision. A
    // singular placement matrix would produce a blank image on the page.
    if !plan.content_fits(plan.page_size_pt, plan.printable_rect_pt)
        || plan.tiles.iter().any(|tile| {
            rounded_pdf_number(tile.dest_pt.width_pt) <= 0.0
                || rounded_pdf_number(tile.dest_pt.height_pt) <= 0.0
        })
    {
        return Err(Error::Encode("PDF export tile geometry is invalid".into()));
    }
    Ok(())
}

fn compress_pdf_tile(tile: &RgbImageBuffer) -> Result<CompressedPdfTile, Error> {
    let expected = u64::from(tile.width)
        .checked_mul(u64::from(tile.height))
        .and_then(|px| px.checked_mul(3))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or_else(|| Error::Encode("PDF tile dimensions overflow".into()))?;
    if tile.width == 0 || tile.height == 0 || tile.rgb.len() != expected {
        return Err(Error::Encode(
            "PDF export pixel buffer does not match tile dimensions".into(),
        ));
    }
    Ok(CompressedPdfTile {
        width: tile.width,
        height: tile.height,
        compressed: zlib_compress(&tile.rgb)?,
    })
}

fn deterministic_srgb_icc_profile() -> Option<Vec<u8>> {
    let mut icc = moxcms::ColorProfile::new_srgb().encode().ok()?;
    if icc.len() < 128 || &icc[36..40] != b"acsp" {
        return None;
    }
    // Strip creation timestamp (bytes 24..36) and profile ID (bytes 84..100) so PDF bytes
    // remain completely deterministic and contain no clock metadata.
    icc[24..36].fill(0);
    icc[84..100].fill(0);
    if moxcms::ColorProfile::new_from_slice(&icc).is_err() {
        return None;
    }
    Some(icc)
}

fn compressed_srgb_icc_profile() -> Option<&'static [u8]> {
    static ICC_ZLIB: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    ICC_ZLIB
        .get_or_init(|| {
            let icc = deterministic_srgb_icc_profile()?;
            zlib_compress(&icc).ok()
        })
        .as_deref()
}

fn write_pdf_document_to<W: Write>(
    writer: W,
    plan: &ResolvedPrintPlan,
    content_bytes: &[u8],
    tiles: &[CompressedPdfTile],
) -> Result<W, Error> {
    let compressed_icc = compressed_srgb_icc_profile();
    let first_image_id = if compressed_icc.is_some() { 6 } else { 5 };
    let mut xobject_dict = String::new();
    for index in 0..tiles.len() {
        let object_id = first_image_id + index;
        let _ = write!(xobject_dict, "/Im{index} {object_id} 0 R ");
    }

    let page_w = format_pdf_number(plan.page_size_pt.width_pt);
    let page_h = format_pdf_number(plan.page_size_pt.height_pt);
    let mut out = CountingWriter::new(writer);
    let mut offsets = Vec::with_capacity(4 + usize::from(compressed_icc.is_some()) + tiles.len());

    out.write_bytes(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n")?;

    offsets.push(out.written);
    out.write_bytes(
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /ViewerPreferences << /PrintScaling /None >> >>\nendobj\n",
    )?;

    offsets.push(out.written);
    out.write_bytes(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n")?;

    offsets.push(out.written);
    out.write_bytes(
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w} {page_h}] /Resources << /XObject << {xobject_dict}>> >> /Contents 4 0 R >>\nendobj\n"
        )
        .as_bytes(),
    )?;

    offsets.push(out.written);
    out.write_bytes(
        format!("4 0 obj\n<< /Length {} >>\nstream\n", content_bytes.len()).as_bytes(),
    )?;
    out.write_bytes(content_bytes)?;
    out.write_bytes(b"endstream\nendobj\n")?;

    let color_space_ref = if let Some(icc_bytes) = compressed_icc {
        offsets.push(out.written);
        out.write_bytes(
            format!(
                "5 0 obj\n<< /N 3 /Alternate /DeviceRGB /Filter /FlateDecode /Length {} >>\nstream\n",
                icc_bytes.len()
            )
            .as_bytes(),
        )?;
        out.write_bytes(icc_bytes)?;
        out.write_bytes(b"\nendstream\nendobj\n")?;
        "[/ICCBased 5 0 R]"
    } else {
        "/DeviceRGB"
    };

    for (index, tile) in tiles.iter().enumerate() {
        let object_id = first_image_id + index;
        offsets.push(out.written);
        out.write_bytes(
            format!(
                "{object_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {color_space_ref} /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                tile.width,
                tile.height,
                tile.compressed.len()
            )
            .as_bytes(),
        )?;
        out.write_bytes(&tile.compressed)?;
        out.write_bytes(b"\nendstream\nendobj\n")?;
    }

    let xref_offset = out.written;
    let total_objects = offsets.len() + 1;
    out.write_bytes(format!("xref\n0 {total_objects}\n0000000000 65535 f \n").as_bytes())?;
    for offset in offsets {
        out.write_bytes(format!("{offset:010} 00000 n \n").as_bytes())?;
    }
    out.write_bytes(
        format!(
            "trailer\n<< /Size {total_objects} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    )?;
    Ok(out.into_inner())
}

/// Render a complete single-page PDF 1.4 document matching `plan` and `tile_pixels` at exact point coordinates.
pub fn render_print_pdf(
    plan: &ResolvedPrintPlan,
    tile_pixels: &[RgbImageBuffer],
) -> Result<Vec<u8>, Error> {
    validate_pdf_plan(plan)?;
    if plan.tiles.len() != tile_pixels.len() {
        return Err(Error::Encode(
            "PDF export tile count does not match the print layout".into(),
        ));
    }

    let mut compressed_tiles = Vec::with_capacity(tile_pixels.len());
    let mut total_compressed = 0_usize;
    for tile in tile_pixels {
        let compressed = compress_pdf_tile(tile)?;
        total_compressed = total_compressed
            .checked_add(compressed.compressed.len())
            .ok_or_else(|| Error::Encode("PDF output exceeds address space".into()))?;
        compressed_tiles.push(compressed);
    }

    let content = build_pdf_content_stream(plan);
    let est_size = content
        .len()
        .saturating_add(total_compressed)
        .saturating_add(1024 + compressed_tiles.len() * 256);
    let mut pdf = Vec::new();
    pdf.try_reserve_exact(est_size)
        .map_err(|error| Error::Encode(format!("could not allocate PDF output: {error}")))?;
    write_pdf_document_to(&mut pdf, plan, content.as_bytes(), &compressed_tiles)?;
    Ok(pdf)
}

/// Compress each print tile sequentially (dropping its raw RGB buffer before moving to the next)
/// and stream the resulting single-page PDF atomically beside `destination`.
pub fn write_print_pdf_from_slots(
    destination: &Path,
    source_path: Option<&Path>,
    plan: &ResolvedPrintPlan,
    slots: &[Arc<DecodedImage>],
) -> Result<(), Error> {
    validate_pdf_plan(plan)?;
    for placement in &plan.tiles {
        if placement.slot_index >= slots.len() {
            return Err(Error::Encode("print tile slot missing".into()));
        }
    }
    let target = PdfDestination::capture(destination, source_path)?;

    let mut compressed_tiles = Vec::with_capacity(plan.tiles.len());
    for placement in &plan.tiles {
        let image = &slots[placement.slot_index];
        let tile = crate::print_layout::render_print_tile_rgb24(image, placement.source_crop)?;
        let compressed = compress_pdf_tile(&tile)?;
        drop(tile);
        compressed_tiles.push(compressed);
    }
    let content = build_pdf_content_stream(plan);

    let mut temp = tempfile::Builder::new()
        .prefix(".viewr-print-")
        .suffix(".pdf")
        .tempfile_in(&target.parent_path)
        .map_err(|_| {
            Error::Encode("could not create a temporary PDF beside the destination".into())
        })?;
    target.verify_parent("PDF destination folder changed during write")?;
    {
        let writer = BufWriter::new(temp.as_file_mut());
        let mut buffered =
            write_pdf_document_to(writer, plan, content.as_bytes(), &compressed_tiles)?;
        buffered
            .flush()
            .map_err(|error| Error::Encode(format!("failed to flush PDF output: {error}")))?;
    }
    let _ = io::Seek::rewind(temp.as_file_mut());
    temp.as_file()
        .sync_all()
        .map_err(|error| Error::Encode(format!("failed to sync PDF output: {error}")))?;
    target.commit(temp)
}

enum PdfDestinationState {
    Absent,
    Present(crate::fs::PathIdentitySource),
}

struct PdfDestination {
    path: std::path::PathBuf,
    parent_path: std::path::PathBuf,
    parent: crate::fs::DirectorySource,
    state: PdfDestinationState,
}

impl PdfDestination {
    fn capture(destination: &Path, source_path: Option<&Path>) -> Result<Self, Error> {
        let file_name = destination
            .file_name()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| Error::Encode("PDF destination requires a filename".into()))?;
        #[cfg(target_os = "windows")]
        if crate::fs::is_windows_reserved_filename(file_name) {
            return Err(Error::Encode(
                "PDF destination cannot use a reserved Windows filename".into(),
            ));
        }
        let parent = destination
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent_path = parent
            .canonicalize()
            .map_err(|_| Error::Encode("could not verify the PDF destination folder".into()))?;
        let parent_dir = crate::fs::DirectorySource::open(&parent_path)
            .map_err(|_| Error::Encode("could not verify the PDF destination folder".into()))?;
        let path = parent_path.join(file_name);

        if let Some(source) = source_path {
            let same_as_source = same_file::is_same_file(source, &path)
                .unwrap_or_else(|_| source == path || source == destination);
            if same_as_source {
                return Err(Error::Encode(
                    "PDF destination must differ from the open source file".into(),
                ));
            }
        }

        let state = match parent_dir.open_image_identity(file_name) {
            Ok(id) if id.matches_path(&path) == crate::fs::ImageSourceMatch::Same => {
                PdfDestinationState::Present(id)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                PdfDestinationState::Absent
            }
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {
                return Err(Error::Encode(
                    "PDF destination must be an ordinary file path".into(),
                ));
            }
            Ok(_) | Err(_) => {
                if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
                    return Err(Error::Encode(
                        "PDF destination must be an ordinary file path".into(),
                    ));
                }
                return Err(Error::Encode("could not verify the PDF destination".into()));
            }
        };

        let captured = Self {
            path,
            parent_path,
            parent: parent_dir,
            state,
        };
        captured.verify_parent("PDF destination folder changed before write")?;
        Ok(captured)
    }

    fn verify_parent(&self, message: &str) -> Result<(), Error> {
        if self.parent.matches_path(&self.parent_path) {
            Ok(())
        } else {
            Err(Error::Encode(message.into()))
        }
    }

    fn verify_unchanged(&self) -> Result<(), Error> {
        self.verify_parent("PDF destination folder changed before commit; nothing was replaced")?;
        let unchanged = match &self.state {
            PdfDestinationState::Absent => std::fs::symlink_metadata(&self.path)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            PdfDestinationState::Present(id) => {
                id.matches_path(&self.path) == crate::fs::ImageSourceMatch::Same
            }
        };
        if unchanged {
            Ok(())
        } else {
            Err(Error::Encode(
                "PDF destination changed before commit; nothing was replaced".into(),
            ))
        }
    }

    fn commit(&self, temp: tempfile::NamedTempFile) -> Result<(), Error> {
        self.verify_unchanged()?;
        if !crate::fs::regular_path_matches_file(temp.path(), temp.as_file()) {
            return Err(Error::Encode(
                "temporary PDF changed before commit; nothing was replaced".into(),
            ));
        }
        match &self.state {
            PdfDestinationState::Absent => {
                #[cfg(unix)]
                {
                    let temp_path = temp.into_temp_path();
                    let Ok(kept) = temp_path.keep() else {
                        return Err(Error::Encode("temporary PDF missing filename".into()));
                    };
                    let Some(temp_name) = kept.file_name() else {
                        return Err(Error::Encode("temporary PDF missing filename".into()));
                    };
                    let Some(dest_name) = self.path.file_name() else {
                        let _ = self.parent.unlink_regular_entry(temp_name);
                        return Err(Error::Encode("PDF destination missing filename".into()));
                    };
                    if let Err(error) = self.parent.install_noclobber_at(temp_name, dest_name) {
                        let _ = self.parent.unlink_regular_entry(temp_name);
                        return Err(Error::Encode(format!("failed to save PDF output: {error}")));
                    }
                }
                #[cfg(not(unix))]
                {
                    temp.persist_noclobber(&self.path).map_err(|error| {
                        Error::Encode(format!("failed to save PDF output: {error}"))
                    })?;
                }
            }
            PdfDestinationState::Present(_) => {
                #[cfg(target_os = "windows")]
                {
                    let temporary = temp.into_temp_path();
                    crate::fs::replace_file_no_follow(&self.path, &temporary).map_err(|error| {
                        Error::Encode(format!("failed to save PDF output: {error}"))
                    })?;
                }
                #[cfg(unix)]
                {
                    let temp_path = temp.into_temp_path();
                    let Ok(kept) = temp_path.keep() else {
                        return Err(Error::Encode("temporary PDF missing filename".into()));
                    };
                    let Some(temp_name) = kept.file_name() else {
                        return Err(Error::Encode("temporary PDF missing filename".into()));
                    };
                    let Some(dest_name) = self.path.file_name() else {
                        let _ = self.parent.unlink_regular_entry(temp_name);
                        return Err(Error::Encode("PDF destination missing filename".into()));
                    };
                    if let Err(error) = self.parent.rename_entry_at(temp_name, dest_name) {
                        let _ = self.parent.unlink_regular_entry(temp_name);
                        return Err(Error::Encode(format!("failed to save PDF output: {error}")));
                    }
                }
                #[cfg(all(not(target_os = "windows"), not(unix)))]
                {
                    temp.persist(&self.path).map_err(|error| {
                        Error::Encode(format!("failed to save PDF output: {error}"))
                    })?;
                }
            }
        }
        Ok(())
    }
}

/// Atomically write a rendered PDF beside `destination`, refusing to overwrite an open source image
/// or follow symlinks/non-regular destinations.
pub fn write_print_pdf_atomic(
    destination: &Path,
    source_path: Option<&Path>,
    pdf_bytes: &[u8],
) -> Result<(), Error> {
    let target = PdfDestination::capture(destination, source_path)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".viewr-print-")
        .suffix(".pdf")
        .tempfile_in(&target.parent_path)
        .map_err(|_| {
            Error::Encode("could not create a temporary PDF beside the destination".into())
        })?;
    target.verify_parent("PDF destination folder changed during write")?;
    temp.write_all(pdf_bytes)
        .map_err(|error| Error::Encode(format!("failed to write PDF output: {error}")))?;
    temp.as_file()
        .sync_all()
        .map_err(|error| Error::Encode(format!("failed to sync PDF output: {error}")))?;
    target.commit(temp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::WorkingColorEncoding;
    use crate::decode::{ColorProfileStatus, DecodedImage};
    use crate::print_layout::{
        MultiPhotoSheetConfig, MultiPhotoSlotSpec, POINTS_PER_INCH, PageOrientation, PaperStock,
        PrintSizingMode, PrintableRectPt, plan_multi_photo_sheet, plan_single_photo,
        render_print_tile_rgb24,
    };

    #[test]
    fn exact_4x6_landscape_and_1_8_square_crop_pdf_matches_issue_397_points() {
        let mut rgba = vec![0_u8; 30 * 20 * 4];
        for (idx, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px.copy_from_slice(&[(idx % 255) as u8, 120, 45, 255]);
        }
        let image = DecodedImage {
            rgba,
            width: 30,
            height: 20,
            color_profile: ColorProfileStatus::TaggedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 0.0,
            top_pt: 0.0,
            width_pt: page.width_pt,
            height_pt: page.height_pt,
        };
        let plan = plan_single_photo(
            (30, 20),
            page,
            printable,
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
        let tile = render_print_tile_rgb24(&image, plan.tiles[0].source_crop).expect("tile");
        let pdf = render_print_pdf(&plan, &[tile]).expect("pdf");
        let text = String::from_utf8_lossy(&pdf);

        assert!(text.starts_with("%PDF-1.4\n"));
        assert!(text.contains("/MediaBox [0 0 432 288]"));
        assert!(text.contains("q 129.6 0 0 129.6 151.2 79.2 cm /Im0 Do Q"));
        assert!(text.contains("/Width 20 /Height 20"));
        assert!(text.contains("/Filter /FlateDecode"));
        assert!(text.contains("%%EOF"));
        assert!(!text.contains("C:\\") && !text.contains("/Users/") && !text.contains("/home/"));
    }

    #[test]
    fn multi_photo_pdf_places_all_three_129_6_pt_squares_and_optional_trim_marks() {
        let image = DecodedImage {
            rgba: vec![200; 10 * 10 * 4],
            width: 10,
            height: 10,
            color_profile: ColorProfileStatus::TaggedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 18.0,
            top_pt: 0.0,
            width_pt: 5.5 * POINTS_PER_INCH,
            height_pt: 4.0 * POINTS_PER_INCH,
        };
        let plan = plan_multi_photo_sheet(&MultiPhotoSheetConfig {
            page_size_pt: page,
            printable_rect_pt: printable,
            orientation: PageOrientation::Landscape,
            tile_width_pt: 1.8 * POINTS_PER_INCH,
            tile_height_pt: 1.8 * POINTS_PER_INCH,
            gap_pt: 0.1 * POINTS_PER_INCH,
            trim_marks: true,
            slots: vec![
                MultiPhotoSlotSpec {
                    source_size: (10, 10),
                    offset_x: 0.0,
                    offset_y: 0.0,
                };
                3
            ],
        })
        .expect("plan");
        let tiles = plan
            .tiles
            .iter()
            .map(|placement| render_print_tile_rgb24(&image, placement.source_crop))
            .collect::<Result<Vec<_>, _>>()
            .expect("tiles");
        let pdf = render_print_pdf(&plan, &tiles).expect("pdf");
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Im0 Do Q"));
        assert!(text.contains("/Im1 Do Q"));
        assert!(text.contains("/Im2 Do Q"));
        assert_eq!(text.matches("q 129.6 0 0 129.6 ").count(), 3);
        assert!(text.contains("0.5 w 0 0 0 RG"));
    }

    #[test]
    fn atomic_pdf_write_writes_cleanly_and_refuses_open_source() {
        let dir = crate::ephemeral::TempWorkspace::new("print_pdf").expect("workspace");
        let source = dir.path().join("source.png");
        std::fs::write(&source, b"png").expect("write source");
        let dest = dir.path().join("output.pdf");

        let err = write_print_pdf_atomic(&source, Some(&source), b"%PDF-1.4")
            .expect_err("must refuse overwriting source");
        assert!(err.to_string().contains("differ"));

        write_print_pdf_atomic(&dest, Some(&source), b"%PDF-1.4\n%%EOF\n").expect("write pdf");
        assert_eq!(std::fs::read(&dest).expect("read"), b"%PDF-1.4\n%%EOF\n");
    }

    #[test]
    fn render_print_pdf_rejects_oversized_or_non_finite_geometry() {
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 0.0,
            top_pt: 0.0,
            width_pt: page.width_pt,
            height_pt: page.height_pt,
        };
        let mut plan = plan_single_photo(
            (4, 4),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::Fit,
        )
        .expect("plan");
        let buf = RgbImageBuffer {
            width: 4,
            height: 4,
            rgb: vec![0; 4 * 4 * 3],
        };
        plan.page_size_pt.width_pt = crate::print_layout::MAX_PAPER_EDGE_PT + 1.0;
        assert!(render_print_pdf(&plan, std::slice::from_ref(&buf)).is_err());

        plan.page_size_pt = page;
        plan.tiles[0].dest_pt.width_pt = f64::NAN;
        assert!(render_print_pdf(&plan, &[buf]).is_err());
    }

    #[test]
    fn pdf_rejects_collapsed_and_clipped_placements_before_writing() {
        let stock = PaperStock::Photo4x6In;
        let orientation = PageOrientation::Landscape;
        let page = stock.page_size(orientation);
        let printable = stock.default_printable_rect(orientation);
        let mut plan =
            plan_single_photo((4, 4), page, printable, orientation, PrintSizingMode::Fit)
                .expect("plan");
        let tile = RgbImageBuffer {
            width: 4,
            height: 4,
            rgb: vec![255; 48],
        };
        let tiles = std::slice::from_ref(&tile);
        let original = plan.tiles[0].dest_pt;
        plan.tiles[0].dest_pt.width_pt = 0.000_001;
        assert!(render_print_pdf(&plan, tiles).is_err());
        plan.tiles[0].dest_pt = original;
        plan.tiles[0].dest_pt.y_pt += 0.1;
        assert!(render_print_pdf(&plan, tiles).is_err());
        plan.tiles[0].dest_pt = original;
        plan.trim_mark_lines
            .push(crate::print_layout::TrimMarkLinePt {
                x0_pt: f64::NAN,
                y0_pt: 10.0,
                x1_pt: 15.0,
                y1_pt: 10.0,
            });
        plan.trim_marks_outcome = TrimMarksOutcome::Fit;
        assert!(render_print_pdf(&plan, tiles).is_err());
    }

    #[test]
    fn atomic_pdf_write_refuses_directory_and_replaces_existing_regular_file() {
        let dir = crate::ephemeral::TempWorkspace::new("print_pdf_dir_replace").expect("ws");
        let subdir = dir.path().join("folder.pdf");
        std::fs::create_dir(&subdir).expect("mkdir");
        let dir_err = write_print_pdf_atomic(&subdir, None, b"%PDF-1.4\n%%EOF\n")
            .expect_err("must refuse directory target");
        assert!(dir_err.to_string().contains("ordinary file"));

        let dest = dir.path().join("existing.pdf");
        std::fs::write(&dest, b"stale content").expect("seed file");
        write_print_pdf_atomic(&dest, None, b"%PDF-1.4\nupdated\n%%EOF\n")
            .expect("replace existing regular file");
        assert_eq!(
            std::fs::read(&dest).expect("read replaced"),
            b"%PDF-1.4\nupdated\n%%EOF\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomic_pdf_write_refuses_symlink_without_modifying_target() {
        use std::os::unix::fs::symlink;

        let dir = crate::ephemeral::TempWorkspace::new("print_pdf_symlink").expect("ws");
        let victim = dir.path().join("victim.pdf");
        std::fs::write(&victim, b"untouched").expect("seed victim");
        let link = dir.path().join("link.pdf");
        symlink(&victim, &link).expect("create symlink");

        let err = write_print_pdf_atomic(&link, None, b"%PDF-1.4\noverwritten\n%%EOF\n")
            .expect_err("must refuse symlink target");
        assert!(err.to_string().contains("ordinary file"));
        assert_eq!(std::fs::read(&victim).expect("read victim"), b"untouched");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn atomic_pdf_write_refuses_reserved_windows_device_name() {
        let dir = crate::ephemeral::TempWorkspace::new("print_pdf_reserved").expect("ws");
        let reserved = dir.path().join("CON.pdf");
        let err = write_print_pdf_atomic(&reserved, None, b"%PDF-1.4\n%%EOF\n")
            .expect_err("must refuse reserved Windows name");
        assert!(err.to_string().contains("reserved Windows filename"));
    }

    #[test]
    fn write_print_pdf_from_slots_matches_render_print_pdf_byte_for_byte() {
        let dir = crate::ephemeral::TempWorkspace::new("print_pdf_slots").expect("ws");
        let image = Arc::new(DecodedImage {
            rgba: vec![180; 12 * 12 * 4],
            width: 12,
            height: 12,
            color_profile: ColorProfileStatus::TaggedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        });
        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 18.0,
            top_pt: 0.0,
            width_pt: 5.5 * POINTS_PER_INCH,
            height_pt: 4.0 * POINTS_PER_INCH,
        };
        let plan = plan_multi_photo_sheet(&MultiPhotoSheetConfig {
            page_size_pt: page,
            printable_rect_pt: printable,
            orientation: PageOrientation::Landscape,
            tile_width_pt: 1.8 * POINTS_PER_INCH,
            tile_height_pt: 1.8 * POINTS_PER_INCH,
            gap_pt: 0.1 * POINTS_PER_INCH,
            trim_marks: true,
            slots: vec![
                MultiPhotoSlotSpec {
                    source_size: (12, 12),
                    offset_x: 0.0,
                    offset_y: 0.0,
                };
                2
            ],
        })
        .expect("plan");
        let slots = vec![Arc::clone(&image), Arc::clone(&image)];
        let tiles = plan
            .tiles
            .iter()
            .map(|p| render_print_tile_rgb24(&slots[p.slot_index], p.source_crop))
            .collect::<Result<Vec<_>, _>>()
            .expect("tiles");
        let expected = render_print_pdf(&plan, &tiles).expect("render expected");

        let dest = dir.path().join("streamed.pdf");
        write_print_pdf_from_slots(&dest, None, &plan, &slots).expect("stream write");
        assert_eq!(std::fs::read(&dest).expect("read streamed"), expected);
    }

    #[test]
    fn pdf_embeds_deterministic_zero_timestamp_srgb_icc_and_no_print_scaling() {
        let icc = deterministic_srgb_icc_profile().expect("sRGB ICC profile");
        assert!(icc.len() >= 128);
        assert_eq!(&icc[24..36], &[0_u8; 12]);
        assert_eq!(&icc[84..100], &[0_u8; 16]);
        assert!(moxcms::ColorProfile::new_from_slice(&icc).is_ok());

        let page = PaperStock::Photo4x6In.page_size(PageOrientation::Landscape);
        let printable = PrintableRectPt {
            left_pt: 0.0,
            top_pt: 0.0,
            width_pt: page.width_pt,
            height_pt: page.height_pt,
        };
        let plan = plan_single_photo(
            (4, 4),
            page,
            printable,
            PageOrientation::Landscape,
            PrintSizingMode::Fit,
        )
        .expect("plan");
        let buf = RgbImageBuffer {
            width: 4,
            height: 4,
            rgb: vec![120; 4 * 4 * 3],
        };
        let pdf_a = render_print_pdf(&plan, std::slice::from_ref(&buf)).expect("pdf a");
        let pdf_b = render_print_pdf(&plan, &[buf]).expect("pdf b");
        assert_eq!(pdf_a, pdf_b);

        let text = String::from_utf8_lossy(&pdf_a);
        assert!(text.contains("/ViewerPreferences << /PrintScaling /None >>"));
        assert!(text.contains("/ColorSpace [/ICCBased 5 0 R]"));
        assert!(text.contains("/N 3 /Alternate /DeviceRGB"));
    }
}

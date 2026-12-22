//! Pure descriptor policy consumed by the wgpu resource adapter.
//!
//! These functions select or validate plain GPU descriptors. They create no
//! device resource and own no renderer or event-loop state.

use crate::color::OutputColorTransform;
use crate::error::Error;
use crate::heal::ImagePatch;
use crate::theme::Palette;
use crate::view::Placement;

/// The uniform buffer size: 16 bytes each for scale/offset, UV matrix, crop,
/// and optical inspection parameters.
pub(super) const PLACEMENT_BYTES: u64 = 64;

pub(super) struct PatchUpload {
    pub(super) origin: wgpu::Origin3d,
    pub(super) extent: wgpu::Extent3d,
    pub(super) bytes_per_row: u32,
}

pub(super) fn validate_patch_upload(
    source_size: (u32, u32),
    texture_size: (u32, u32),
    patch: &ImagePatch,
) -> Option<PatchUpload> {
    if source_size != texture_size {
        return None;
    }
    let bounds = patch.bounds;
    let right = bounds.x.checked_add(bounds.width)?;
    let bottom = bounds.y.checked_add(bounds.height)?;
    let expected_bytes = viewr_protocol::checked_rgba_len(bounds.width, bounds.height).ok()?;
    if right > texture_size.0 || bottom > texture_size.1 || patch.rgba.len() != expected_bytes {
        return None;
    }
    Some(PatchUpload {
        origin: wgpu::Origin3d {
            x: bounds.x,
            y: bounds.y,
            z: 0,
        },
        extent: wgpu::Extent3d {
            width: bounds.width,
            height: bounds.height,
            depth_or_array_layers: 1,
        },
        bytes_per_row: bounds.width.checked_mul(4)?,
    })
}

pub(super) fn select_srgb_surface_format(
    formats: &[wgpu::TextureFormat],
) -> Result<(wgpu::TextureFormat, OutputColorTransform), Error> {
    formats
        .iter()
        .copied()
        .find(wgpu::TextureFormat::is_srgb)
        .map(|format| (format, OutputColorTransform::SRGB_TO_SRGB))
        .ok_or_else(|| Error::Gpu("display surface does not support sRGB presentation".into()))
}

/// Pack `Placement` into four consecutive 16-byte shader vectors.
pub(super) fn pack_placement(placement: &Placement) -> [u8; 64] {
    let mut bytes = [0; 64];
    bytes[0..4].copy_from_slice(&placement.scale[0].to_ne_bytes());
    bytes[4..8].copy_from_slice(&placement.scale[1].to_ne_bytes());
    bytes[8..12].copy_from_slice(&placement.offset[0].to_ne_bytes());
    bytes[12..16].copy_from_slice(&placement.offset[1].to_ne_bytes());
    bytes[16..20].copy_from_slice(&placement.uv_matrix[0].to_ne_bytes());
    bytes[20..24].copy_from_slice(&placement.uv_matrix[1].to_ne_bytes());
    bytes[24..28].copy_from_slice(&placement.uv_matrix[2].to_ne_bytes());
    bytes[28..32].copy_from_slice(&placement.uv_matrix[3].to_ne_bytes());
    bytes[32..36].copy_from_slice(&placement.crop_rect[0].to_ne_bytes());
    bytes[36..40].copy_from_slice(&placement.crop_rect[1].to_ne_bytes());
    bytes[40..44].copy_from_slice(&placement.crop_rect[2].to_ne_bytes());
    bytes[44..48].copy_from_slice(&placement.crop_rect[3].to_ne_bytes());
    bytes[48..52].copy_from_slice(&placement.inspect_params[0].to_ne_bytes());
    bytes[52..56].copy_from_slice(&placement.inspect_params[1].to_ne_bytes());
    bytes[56..60].copy_from_slice(&placement.inspect_params[2].to_ne_bytes());
    bytes[60..64].copy_from_slice(&placement.inspect_params[3].to_ne_bytes());
    bytes
}

/// Convert an sRGB palette background to the linear clear color of an sRGB surface.
pub(super) fn palette_to_color(palette: Palette) -> wgpu::Color {
    srgb_clear_color(palette.background)
}

/// Checkerboard uniform: two linear colors, then the cell size in physical pixels.
pub(super) const CHECKER_PARAMS_BYTES: u64 = 48;

/// Pack checker colors and the screen-space cell size for the checker shader.
///
/// Colors are converted with the same sRGB-to-linear clear-color mapping the
/// surface uses, so the encoded framebuffer matches the specified bytes.
pub(super) fn pack_checker_params(dark: [f64; 4], light: [f64; 4], cell_px: f32) -> [u8; 48] {
    let mut bytes = [0_u8; 48];
    write_linear_color(&mut bytes[0..16], srgb_clear_color(dark));
    write_linear_color(&mut bytes[16..32], srgb_clear_color(light));
    bytes[32..36].copy_from_slice(&cell_px.to_ne_bytes());
    bytes
}

fn write_linear_color(dest: &mut [u8], color: wgpu::Color) {
    for (slot, channel) in [color.r, color.g, color.b, color.a].into_iter().enumerate() {
        let offset = slot * 4;
        #[allow(clippy::cast_possible_truncation)]
        let value = channel as f32;
        dest[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
    }
}

/// Surface writes encode RGB to sRGB; alpha stays linear.
pub(super) fn srgb_clear_color([r, g, b, a]: [f64; 4]) -> wgpu::Color {
    let linear = |channel: f64| f64::from(egui::ecolor::linear_from_gamma(channel as f32));
    wgpu::Color {
        r: linear(r),
        g: linear(g),
        b: linear(b),
        a,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CHECKER_PARAMS_BYTES, PLACEMENT_BYTES, pack_checker_params, pack_placement,
        palette_to_color, select_srgb_surface_format, srgb_clear_color, validate_patch_upload,
    };
    use crate::color::{OutputColorSpace, WorkingColorEncoding};
    use crate::edit::Rect;
    use crate::heal::ImagePatch;
    use crate::theme::{self, Mode};
    use crate::view::Placement;

    fn patch(bounds: Rect, byte_len: usize) -> ImagePatch {
        ImagePatch {
            bounds,
            rgba: vec![3; byte_len],
        }
    }

    fn assert_patch_rejected(bounds: Rect, byte_len: usize) {
        assert!(validate_patch_upload((4, 6), (4, 6), &patch(bounds, byte_len)).is_none());
    }

    #[test]
    fn placement_packing_preserves_all_shader_fields_in_order() {
        let placement = Placement {
            scale: [0.5, 0.25],
            offset: [-0.1, 0.2],
            uv_matrix: [1.0, 2.0, 3.0, 4.0],
            crop_rect: [0.125, 0.375, 0.625, 0.875],
            inspect_params: [1.0, 0.0, 0.32, 0.0],
        };
        let expected: [f32; 16] = [
            0.5, 0.25, -0.1, 0.2, 1.0, 2.0, 3.0, 4.0, 0.125, 0.375, 0.625, 0.875, 1.0, 0.0, 0.32,
            0.0,
        ];
        let bytes = pack_placement(&placement);
        assert_eq!(PLACEMENT_BYTES, bytes.len() as u64);

        for (actual, expected) in bytes.as_chunks::<4>().0.iter().zip(expected) {
            assert_eq!(f32::from_ne_bytes(*actual).to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn surface_selection_uses_the_first_explicit_srgb_format() {
        let (format, transform) = select_srgb_surface_format(&[
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ])
        .unwrap();

        assert_eq!(format, wgpu::TextureFormat::Rgba8UnormSrgb);
        assert_eq!(transform.source(), WorkingColorEncoding::SRGB_RGBA8);
        assert_eq!(transform.destination(), OutputColorSpace::Srgb);
        assert!(select_srgb_surface_format(&[wgpu::TextureFormat::Bgra8Unorm]).is_err());
        assert!(select_srgb_surface_format(&[]).is_err());
    }

    #[test]
    fn patch_upload_requires_exact_full_resolution_geometry_and_bytes() {
        let valid = patch(
            Rect {
                x: 1,
                y: 2,
                width: 2,
                height: 3,
            },
            24,
        );
        let upload = validate_patch_upload((4, 6), (4, 6), &valid).unwrap();
        assert_eq!(upload.origin, wgpu::Origin3d { x: 1, y: 2, z: 0 });
        assert_eq!(
            upload.extent,
            wgpu::Extent3d {
                width: 2,
                height: 3,
                depth_or_array_layers: 1,
            }
        );
        assert_eq!(upload.bytes_per_row, 8);

        let inclusive_edges = patch(
            Rect {
                x: 2,
                y: 3,
                width: 2,
                height: 3,
            },
            24,
        );
        assert!(validate_patch_upload((4, 6), (4, 6), &inclusive_edges).is_some());

        assert!(validate_patch_upload((4, 6), (2, 3), &valid).is_none());
        assert_patch_rejected(
            Rect {
                x: 3,
                y: 2,
                width: 2,
                height: 3,
            },
            24,
        );
        assert_patch_rejected(
            Rect {
                x: 1,
                y: 4,
                width: 2,
                height: 3,
            },
            24,
        );
        assert_patch_rejected(
            Rect {
                x: u32::MAX,
                y: 0,
                width: 2,
                height: 1,
            },
            8,
        );
        assert_patch_rejected(
            Rect {
                x: 0,
                y: u32::MAX,
                width: 1,
                height: 2,
            },
            8,
        );
        assert_patch_rejected(
            Rect {
                x: 1,
                y: 2,
                width: 2,
                height: 3,
            },
            23,
        );
        assert_patch_rejected(
            Rect {
                x: 1,
                y: 2,
                width: 2,
                height: 3,
            },
            25,
        );
        assert_patch_rejected(
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 1,
            },
            0,
        );
    }

    #[test]
    fn palette_mapping_returns_the_specified_display_colors() {
        for (mode, expected) in [
            (Mode::Dark, [11, 14, 20]),
            (Mode::Light, [244, 245, 247]),
            (Mode::Console, [1, 5, 2]),
            (Mode::HighContrastDark, [0, 0, 0]),
            (Mode::HighContrastLight, [255, 255, 255]),
        ] {
            let color = palette_to_color(theme::palette_for(mode));
            let displayed = [color.r, color.g, color.b]
                .map(|channel| egui::ecolor::gamma_u8_from_linear_f32(channel as f32));
            assert_eq!(displayed, expected, "{mode:?} after sRGB surface encoding");
            assert_eq!(color.a.to_bits(), 1.0_f64.to_bits());
        }
    }

    #[test]
    fn inspection_backgrounds_decode_rgb_without_changing_alpha() {
        let color = srgb_clear_color([0.04045, 0.5, 0.2, 0.37]);
        for (actual, expected) in
            [color.r, color.g, color.b]
                .into_iter()
                .zip([0.003_130_8, 0.214_041_14, 0.033_104_77])
        {
            assert!((actual - expected).abs() < 1e-7);
        }
        assert_eq!(color.a.to_bits(), 0.37_f64.to_bits());
        let endpoints = srgb_clear_color([0.0, 1.0, 0.0, 1.0]);
        assert_eq!(
            endpoints,
            wgpu::Color {
                r: 0.0,
                g: 1.0,
                b: 0.0,
                a: 1.0
            }
        );
    }

    #[test]
    fn checker_uniform_round_trips_the_theme_srgb_bytes() {
        fn displayed_rgb(bytes: &[u8]) -> [u8; 3] {
            let mut rgb = [0_u8; 3];
            for (channel, dest) in bytes.as_chunks::<4>().0.iter().take(3).zip(rgb.iter_mut()) {
                let linear = f32::from_ne_bytes(*channel);
                *dest = egui::ecolor::gamma_u8_from_linear_f32(linear);
            }
            rgb
        }

        for mode in Mode::ALL {
            let checker = theme::checkerboard_for(mode);
            let (dark, light) = checker.srgb();
            let packed = pack_checker_params(dark, light, 8.0);
            assert_eq!(
                CHECKER_PARAMS_BYTES,
                u64::try_from(packed.len()).expect("checker uniform fits in u64")
            );
            assert_eq!(displayed_rgb(&packed[0..16]), checker.dark, "{mode:?}");
            assert_eq!(displayed_rgb(&packed[16..32]), checker.light, "{mode:?}");
            let alpha_a = f32::from_ne_bytes(packed[12..16].try_into().unwrap());
            let alpha_b = f32::from_ne_bytes(packed[28..32].try_into().unwrap());
            assert_eq!(alpha_a.to_bits(), 1.0_f32.to_bits());
            assert_eq!(alpha_b.to_bits(), 1.0_f32.to_bits());
            let cell = f32::from_ne_bytes(packed[32..36].try_into().unwrap());
            assert_eq!(cell.to_bits(), 8.0_f32.to_bits());
            assert_eq!(&packed[36..], &[0; 12]);
        }
    }
}

use tracing::warn;

use crate::ui::theme;

const WORDMARK_PNG: &[u8] = include_bytes!("../../../assets/ytfast-wordmark-transparent.png");
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../assets/ytfast-system-tray-transparent.png");

/// Box/area-filter downsampler using premultiplied-alpha weighting so
/// `(0, 0, 0, 0)` transparent background pixels never produce dark fringes on edges.
pub(crate) fn downsample_rgba(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return Vec::new();
    }
    if src_w == dst_w && src_h == dst_h {
        return src.to_vec();
    }

    let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
    let scale_x = src_w as f64 / dst_w as f64;
    let scale_y = src_h as f64 / dst_h as f64;

    for dy in 0..dst_h {
        let y0 = dy as f64 * scale_y;
        let y1 = (dy + 1) as f64 * scale_y;
        let sy_start = (y0.floor() as u32).min(src_h - 1);
        let sy_end = (y1.ceil() as u32).max(sy_start + 1).min(src_h);

        for dx in 0..dst_w {
            let x0 = dx as f64 * scale_x;
            let x1 = (dx + 1) as f64 * scale_x;
            let sx_start = (x0.floor() as u32).min(src_w - 1);
            let sx_end = (x1.ceil() as u32).max(sx_start + 1).min(src_w);

            let mut total_w = 0.0_f64;
            let mut a_acc = 0.0_f64;
            let mut r_acc = 0.0_f64;
            let mut g_acc = 0.0_f64;
            let mut b_acc = 0.0_f64;

            for sy in sy_start..sy_end {
                let wy = ((sy + 1) as f64).min(y1) - (sy as f64).max(y0);
                if wy <= 0.0 {
                    continue;
                }
                let row_off = (sy * src_w) as usize;
                for sx in sx_start..sx_end {
                    let wx = ((sx + 1) as f64).min(x1) - (sx as f64).max(x0);
                    if wx <= 0.0 {
                        continue;
                    }
                    let w = wx * wy;
                    total_w += w;

                    let idx = (row_off + sx as usize) * 4;
                    let a = src[idx + 3] as f64 / 255.0;
                    if a > 0.0 {
                        let wa = w * a;
                        a_acc += wa;
                        r_acc += wa * src[idx] as f64;
                        g_acc += wa * src[idx + 1] as f64;
                        b_acc += wa * src[idx + 2] as f64;
                    }
                }
            }

            let dst_idx = ((dy * dst_w + dx) * 4) as usize;
            let out_alpha = if total_w > 0.0 {
                (a_acc / total_w * 255.0).round().clamp(0.0, 255.0) as u8
            } else {
                0
            };

            if out_alpha == 0 || a_acc <= 1e-9 {
                out[dst_idx..dst_idx + 4].copy_from_slice(&[0, 0, 0, 0]);
            } else {
                out[dst_idx] = (r_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                out[dst_idx + 1] = (g_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                out[dst_idx + 2] = (b_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                out[dst_idx + 3] = out_alpha;
            }
        }
    }

    out
}

/// Loads the square white application icon at 256x256 for window/taskbar chrome.
pub fn load_window_icon() -> Option<egui::IconData> {
    let decoded = match eframe::icon_data::from_png_bytes(TRAY_ICON_PNG) {
        Ok(icon) => icon,
        Err(e) => {
            warn!("Failed to decode embedded window icon PNG: {e}");
            return None;
        }
    };

    const TARGET: u32 = 256;
    let mut rgba = downsample_rgba(&decoded.rgba, decoded.width, decoded.height, TARGET, TARGET);
    // Pad RGB of fully transparent pixels to white so eframe's Lanczos3 scaler
    // for SM_CXICON / SM_CXSMICON never introduces dark ringing around white edges.
    for px in rgba.as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            px[0] = 255;
            px[1] = 255;
            px[2] = 255;
        }
    }

    Some(egui::IconData {
        rgba,
        width: TARGET,
        height: TARGET,
    })
}

/// Loads and downsamples the square monochrome white icon for the system tray.
pub fn load_tray_icon_rgba(size: u32) -> Option<(Vec<u8>, u32, u32)> {
    let decoded = match eframe::icon_data::from_png_bytes(TRAY_ICON_PNG) {
        Ok(icon) => icon,
        Err(e) => {
            warn!("Failed to decode embedded tray icon PNG: {e}");
            return None;
        }
    };

    let target = size.max(1);
    let rgba = downsample_rgba(&decoded.rgba, decoded.width, decoded.height, target, target);
    Some((rgba, target, target))
}

/// Decodes and downsamples the horizontal wordmark while preserving aspect ratio.
pub fn load_wordmark_image(target_height: u32) -> Option<egui::ColorImage> {
    let decoded = match eframe::icon_data::from_png_bytes(WORDMARK_PNG) {
        Ok(img) => img,
        Err(e) => {
            warn!("Failed to decode embedded wordmark PNG: {e}");
            return None;
        }
    };

    let target_h = target_height.max(1);
    let target_w = ((decoded.width as f64 / decoded.height as f64) * target_h as f64)
        .round()
        .max(1.0) as u32;
    let rgba = downsample_rgba(&decoded.rgba, decoded.width, decoded.height, target_w, target_h);

    Some(egui::ColorImage::from_rgba_unmultiplied(
        [target_w as usize, target_h as usize],
        &rgba,
    ))
}

/// Uploads the top-bar wordmark texture to `egui` at 2x HiDPI resolution.
pub fn load_wordmark_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let image = load_wordmark_image(theme::TOPBAR_WORDMARK_TEXTURE_HEIGHT)?;
    Some(ctx.load_texture("ytfast_wordmark", image, egui::TextureOptions::LINEAR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsample_preserves_premultiplied_alpha_without_dark_halo() {
        // 2x1 source: one solid white pixel and one fully transparent black pixel.
        let src = [255, 255, 255, 255, 0, 0, 0, 0];
        let dst = downsample_rgba(&src, 2, 1, 1, 1);
        assert_eq!(dst.len(), 4);
        assert_eq!(dst[0], 255);
        assert_eq!(dst[1], 255);
        assert_eq!(dst[2], 255);
        assert!((127..=128).contains(&dst[3]));
    }

    #[test]
    fn window_icon_loads_at_256px() {
        let icon = load_window_icon().expect("window icon should decode");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn tray_icon_loads_at_standard_sizes() {
        for size in [16, 32] {
            let (rgba, w, h) = load_tray_icon_rgba(size).expect("tray icon should decode");
            assert_eq!(w, size);
            assert_eq!(h, size);
            assert_eq!(rgba.len(), (size * size * 4) as usize);
        }
    }

    #[test]
    fn wordmark_image_preserves_aspect_ratio() {
        let img = load_wordmark_image(theme::TOPBAR_WORDMARK_TEXTURE_HEIGHT)
            .expect("wordmark image should decode");
        assert_eq!(img.height(), theme::TOPBAR_WORDMARK_TEXTURE_HEIGHT as usize);
        let ratio = img.width() as f64 / img.height() as f64;
        // Source is 1698x522 (~3.2528).
        assert!((ratio - (1698.0 / 522.0)).abs() < 0.05);
    }
}

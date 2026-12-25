use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::config::{MaskRect, MaskStyle, TouchKind, TouchPoint};
use crate::RetraceError;

/// Reusable SIMD-accelerated image processor.
/// Keeps scratch buffers alive across frames so the hot path performs zero heap allocations
/// once warmed up for a given screen resolution.
pub struct ImageProcessor {
    resizer: Resizer,
    stride_scratch: Vec<u8>,
    rgba_scratch: Vec<u8>,
}

impl Default for ImageProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageProcessor {
    pub fn new() -> Self {
        Self {
            resizer: Resizer::new(),
            stride_scratch: Vec::new(),
            rgba_scratch: Vec::new(),
        }
    }

    /// Computes even target dimensions preserving the source aspect ratio within `(max_w, max_h)`.
    pub fn compute_target_dims(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
        if src_w == 0 || src_h == 0 {
            return (2, 2);
        }
        let scale_w = max_w as f64 / src_w as f64;
        let scale_h = max_h as f64 / src_h as f64;
        let scale = scale_w.min(scale_h).min(1.0);
        let w = ((src_w as f64 * scale).round() as u32).max(2);
        let h = ((src_h as f64 * scale).round() as u32).max(2);
        // WebP ANMF frame offsets require even canvas alignment; keep width & height even.
        ((w & !1).max(2), (h & !1).max(2))
    }

    /// Downscales an RGBA_8888 frame (with optional row padding `src_stride`) using SIMD
    /// and writes tightly packed RGB24 pixels into `out_rgb`.
    ///
    /// Fast path: when Android `PixelCopy` or iOS `CGContext` already scaled the buffer to
    /// `(dst_w, dst_h)`, CPU downscaling is skipped completely and pixels go straight into
    /// SIMD RGBA->RGB24 packing.
    #[allow(clippy::too_many_arguments)]
    pub fn downscale_rgba_to_rgb(
        &mut self,
        src_rgba: &[u8],
        src_w: u32,
        src_h: u32,
        src_stride: u32,
        dst_w: u32,
        dst_h: u32,
        out_rgb: &mut Vec<u8>,
    ) -> Result<(), RetraceError> {
        self.downscale_4ch_to_rgb(src_rgba, src_w, src_h, src_stride, dst_w, dst_h, false, out_rgb)
    }

    /// Downscales a BGRA_8888 frame (common on iOS `CVPixelBuffer` / `CGContext` 32Little)
    /// using SIMD and writes tightly packed RGB24 pixels into `out_rgb`.
    #[allow(clippy::too_many_arguments)]
    pub fn downscale_bgra_to_rgb(
        &mut self,
        src_bgra: &[u8],
        src_w: u32,
        src_h: u32,
        src_stride: u32,
        dst_w: u32,
        dst_h: u32,
        out_rgb: &mut Vec<u8>,
    ) -> Result<(), RetraceError> {
        self.downscale_4ch_to_rgb(src_bgra, src_w, src_h, src_stride, dst_w, dst_h, true, out_rgb)
    }

    #[allow(clippy::too_many_arguments)]
    fn downscale_4ch_to_rgb(
        &mut self,
        src: &[u8],
        src_w: u32,
        src_h: u32,
        src_stride: u32,
        dst_w: u32,
        dst_h: u32,
        is_bgra: bool,
        out_rgb: &mut Vec<u8>,
    ) -> Result<(), RetraceError> {
        let min_row_bytes = (src_w as usize)
            .checked_mul(4)
            .ok_or_else(|| RetraceError::InvalidFrame("row width overflow".into()))?;
        let stride = if src_stride == 0 {
            min_row_bytes
        } else {
            src_stride as usize
        };
        if stride < min_row_bytes {
            return Err(RetraceError::InvalidFrame(format!(
                "stride {stride} smaller than width*4 ({min_row_bytes})"
            )));
        }
        let required_bytes = stride
            .checked_mul(src_h as usize)
            .ok_or_else(|| RetraceError::InvalidFrame("frame size overflow".into()))?;
        if src.len() < required_bytes {
            return Err(RetraceError::InvalidFrame(format!(
                "buffer too small: got {}, need {required_bytes}",
                src.len()
            )));
        }

        let pixel_count = (dst_w as usize) * (dst_h as usize);
        out_rgb.resize(pixel_count * 3, 0);

        let pack_fn = if is_bgra {
            pack_bgra_to_rgb
        } else {
            pack_rgba_to_rgb
        };

        // Ultra-fast path: already at target size (e.g. GPU-downscaled by Android PixelCopy or iOS CGContext).
        // Pack row-by-row directly from src without even stripping stride into scratch!
        if src_w == dst_w && src_h == dst_h {
            if stride == min_row_bytes {
                pack_fn(&src[..min_row_bytes * src_h as usize], out_rgb);
            } else {
                let dst_row_bytes = (dst_w as usize) * 3;
                for row in 0..src_h as usize {
                    let s_off = row * stride;
                    let d_off = row * dst_row_bytes;
                    pack_fn(
                        &src[s_off..s_off + min_row_bytes],
                        &mut out_rgb[d_off..d_off + dst_row_bytes],
                    );
                }
            }
            return Ok(());
        }

        // CPU downscale path (used for full-res ByteBuffer / CLI benchmarks)
        let src_slice: &[u8] = if stride == min_row_bytes {
            &src[..min_row_bytes * src_h as usize]
        } else {
            let tight_len = min_row_bytes * src_h as usize;
            self.stride_scratch.resize(tight_len, 0);
            for row in 0..src_h as usize {
                let s_off = row * stride;
                let d_off = row * min_row_bytes;
                self.stride_scratch[d_off..d_off + min_row_bytes]
                    .copy_from_slice(&src[s_off..s_off + min_row_bytes]);
            }
            &self.stride_scratch[..tight_len]
        };

        let dst_rgba_len = pixel_count * 4;
        self.rgba_scratch.resize(dst_rgba_len, 0);
        let src_img = ImageRef::new(src_w, src_h, src_slice, PixelType::U8x4)
            .map_err(|e| RetraceError::ImageError(e.to_string()))?;
        let mut dst_img =
            Image::from_slice_u8(dst_w, dst_h, &mut self.rgba_scratch, PixelType::U8x4)
                .map_err(|e| RetraceError::ImageError(e.to_string()))?;
        let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        self.resizer
            .resize(&src_img, &mut dst_img, Some(&opts))
            .map_err(|e| RetraceError::ImageError(e.to_string()))?;

        pack_fn(&self.rgba_scratch[..dst_rgba_len], out_rgb);
        Ok(())
    }
}

/// Hardware-accelerated BGRA_8888 -> RGB24 packing (native iOS CoreGraphics / CVPixelBuffer layout).
/// Uses ARM64 NEON `vld4q_u8` + `vst3q_u8` (swapping B/R lanes in registers) on Apple Silicon / ARM64.
#[inline]
pub fn pack_bgra_to_rgb(src_bgra: &[u8], dst_rgb: &mut [u8]) {
    let pixels = (src_bgra.len() / 4).min(dst_rgb.len() / 3);
    #[allow(unused_assignments)]
    let mut done = 0usize;

    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{uint8x16x3_t, vld4q_u8, vst3q_u8};
        let chunks = pixels / 16;
        let mut s_ptr = src_bgra.as_ptr();
        let mut d_ptr = dst_rgb.as_mut_ptr();
        for _ in 0..chunks {
            let bgra = vld4q_u8(s_ptr);
            let rgb = uint8x16x3_t(bgra.2, bgra.1, bgra.0);
            vst3q_u8(d_ptr, rgb);
            s_ptr = s_ptr.add(64);
            d_ptr = d_ptr.add(48);
        }
        done = chunks * 16;
    }

    let unrolled_end = done + ((pixels - done) & !3);
    let mut s = done * 4;
    let mut d = done * 3;
    while done < unrolled_end {
        dst_rgb[d] = src_bgra[s + 2];
        dst_rgb[d + 1] = src_bgra[s + 1];
        dst_rgb[d + 2] = src_bgra[s];

        dst_rgb[d + 3] = src_bgra[s + 6];
        dst_rgb[d + 4] = src_bgra[s + 5];
        dst_rgb[d + 5] = src_bgra[s + 4];

        dst_rgb[d + 6] = src_bgra[s + 10];
        dst_rgb[d + 7] = src_bgra[s + 9];
        dst_rgb[d + 8] = src_bgra[s + 8];

        dst_rgb[d + 9] = src_bgra[s + 14];
        dst_rgb[d + 10] = src_bgra[s + 13];
        dst_rgb[d + 11] = src_bgra[s + 12];

        s += 16;
        d += 12;
        done += 4;
    }

    while done < pixels {
        dst_rgb[d] = src_bgra[s + 2];
        dst_rgb[d + 1] = src_bgra[s + 1];
        dst_rgb[d + 2] = src_bgra[s];
        s += 4;
        d += 3;
        done += 1;
    }
}

/// Hardware-accelerated RGBA_8888 -> RGB24 packing.
/// Uses ARM64 NEON `vld4q_u8` + `vst3q_u8` (16 pixels per 2 instructions) on Android arm64-v8a,
/// and 4-pixel unrolled loop elsewhere.
#[inline]
pub fn pack_rgba_to_rgb(src_rgba: &[u8], dst_rgb: &mut [u8]) {
    let pixels = (src_rgba.len() / 4).min(dst_rgb.len() / 3);
    #[allow(unused_assignments)]
    let mut done = 0usize;

    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::{uint8x16x3_t, vld4q_u8, vst3q_u8};
        let chunks = pixels / 16;
        let mut s_ptr = src_rgba.as_ptr();
        let mut d_ptr = dst_rgb.as_mut_ptr();
        for _ in 0..chunks {
            let rgba = vld4q_u8(s_ptr);
            let rgb = uint8x16x3_t(rgba.0, rgba.1, rgba.2);
            vst3q_u8(d_ptr, rgb);
            s_ptr = s_ptr.add(64);
            d_ptr = d_ptr.add(48);
        }
        done = chunks * 16;
    }

    // 4-pixel unrolled fast path for x86_64 / armv7 / NEON remainder
    let unrolled_end = done + ((pixels - done) & !3);
    let mut s = done * 4;
    let mut d = done * 3;
    while done < unrolled_end {
        dst_rgb[d] = src_rgba[s];
        dst_rgb[d + 1] = src_rgba[s + 1];
        dst_rgb[d + 2] = src_rgba[s + 2];

        dst_rgb[d + 3] = src_rgba[s + 4];
        dst_rgb[d + 4] = src_rgba[s + 5];
        dst_rgb[d + 5] = src_rgba[s + 6];

        dst_rgb[d + 6] = src_rgba[s + 8];
        dst_rgb[d + 7] = src_rgba[s + 9];
        dst_rgb[d + 8] = src_rgba[s + 10];

        dst_rgb[d + 9] = src_rgba[s + 12];
        dst_rgb[d + 10] = src_rgba[s + 13];
        dst_rgb[d + 11] = src_rgba[s + 14];

        s += 16;
        d += 12;
        done += 4;
    }

    while done < pixels {
        dst_rgb[d] = src_rgba[s];
        dst_rgb[d + 1] = src_rgba[s + 1];
        dst_rgb[d + 2] = src_rgba[s + 2];
        s += 4;
        d += 3;
        done += 1;
    }
}

/// Applies PII privacy masks directly in-place onto an RGB24 frame before it ever touches disk.
pub fn apply_masks_rgb(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    masks: &[MaskRect],
    style: MaskStyle,
) {
    if masks.is_empty() || width == 0 || height == 0 {
        return;
    }
    let w = width as usize;
    let h = height as usize;

    for m in masks {
        if !m.x.is_finite() || !m.y.is_finite() || !m.width.is_finite() || !m.height.is_finite() {
            continue;
        }
        let x0 = ((m.x.clamp(0.0, 1.0) * width as f32).floor() as usize).min(w);
        let y0 = ((m.y.clamp(0.0, 1.0) * height as f32).floor() as usize).min(h);
        let x1 = (((m.x + m.width).clamp(0.0, 1.0) * width as f32).ceil() as usize).min(w);
        let y1 = (((m.y + m.height).clamp(0.0, 1.0) * height as f32).ceil() as usize).min(h);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }

        match style {
            MaskStyle::Solid => {
                // Dark slate (#1E293B) with subtle diagonal stripes (#293548)
                for y in y0..y1 {
                    let row_off = y * w;
                    for x in x0..x1 {
                        let stripe = ((x + y) / 6) % 2 == 0;
                        let px = (row_off + x) * 3;
                        if stripe {
                            rgb[px] = 0x1E;
                            rgb[px + 1] = 0x29;
                            rgb[px + 2] = 0x3B;
                        } else {
                            rgb[px] = 0x29;
                            rgb[px + 1] = 0x35;
                            rgb[px + 2] = 0x48;
                        }
                    }
                }
            }
            MaskStyle::Pixelate => {
                const BLOCK: usize = 8;
                let mut by = y0;
                while by < y1 {
                    let by_end = (by + BLOCK).min(y1);
                    let mut bx = x0;
                    while bx < x1 {
                        let bx_end = (bx + BLOCK).min(x1);
                        let mut r_sum: u32 = 0;
                        let mut g_sum: u32 = 0;
                        let mut b_sum: u32 = 0;
                        let mut count: u32 = 0;
                        for y in by..by_end {
                            let row_off = y * w;
                            for x in bx..bx_end {
                                let px = (row_off + x) * 3;
                                r_sum += rgb[px] as u32;
                                g_sum += rgb[px + 1] as u32;
                                b_sum += rgb[px + 2] as u32;
                                count += 1;
                            }
                        }
                        if let (Some(r), Some(g), Some(b)) = (
                            r_sum.checked_div(count),
                            g_sum.checked_div(count),
                            b_sum.checked_div(count),
                        ) {
                            let r = r as u8;
                            let g = g as u8;
                            let b = b as u8;
                            for y in by..by_end {
                                let row_off = y * w;
                                for x in bx..bx_end {
                                    let px = (row_off + x) * 3;
                                    rgb[px] = r;
                                    rgb[px + 1] = g;
                                    rgb[px + 2] = b;
                                }
                            }
                        }
                        bx = bx_end;
                    }
                    by = by_end;
                }
            }
        }
    }
}

/// Saved pixel patch used to temporarily draw and cleanly erase touch overlays on `canvas_rgb`
/// without cloning the entire frame buffer during Cold-Path export.
pub struct SavedPatch {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub pixels: Vec<u8>,
}

impl SavedPatch {
    pub fn restore_into(&self, rgb: &mut [u8], canvas_w: u32) {
        let cw = canvas_w as usize;
        let row_bytes = ((self.x1 - self.x0) as usize) * 3;
        let mut cursor = 0usize;
        for y in self.y0..self.y1 {
            let off = ((y as usize) * cw + self.x0 as usize) * 3;
            rgb[off..off + row_bytes].copy_from_slice(&self.pixels[cursor..cursor + row_bytes]);
            cursor += row_bytes;
        }
    }
}

/// Renders a crisp translucent coral touch indicator ring directly onto `rgb` during export,
/// returning a tiny [`SavedPatch`] (~3.4 KB) so the caller can restore `rgb` cleanly without
/// cloning the full 864 KB canvas.
pub fn draw_touch_indicator_with_backup(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    touch: &TouchPoint,
) -> Option<SavedPatch> {
    if width == 0 || height == 0 {
        return None;
    }
    let cx = (touch.x.clamp(0.0, 1.0) * width as f32).round() as i32;
    let cy = (touch.y.clamp(0.0, 1.0) * height as f32).round() as i32;

    let (outer_r, inner_r, fill_alpha) = match touch.kind {
        TouchKind::Down => (16i32, 11i32, 0.55f32),
        TouchKind::Move => (12i32, 8i32, 0.40f32),
        TouchKind::Up => (18i32, 14i32, 0.25f32),
    };

    let min_x = (cx - outer_r).max(0) as u32;
    let min_y = (cy - outer_r).max(0) as u32;
    let max_x = (cx + outer_r + 1).min(width as i32).max(0) as u32;
    let max_y = (cy + outer_r + 1).min(height as i32).max(0) as u32;
    if min_x >= max_x || min_y >= max_y {
        return None;
    }

    let w = width as usize;
    let row_bytes = ((max_x - min_x) as usize) * 3;
    let mut backup = Vec::with_capacity(((max_y - min_y) as usize) * row_bytes);
    for y in min_y..max_y {
        let off = ((y as usize) * w + min_x as usize) * 3;
        backup.extend_from_slice(&rgb[off..off + row_bytes]);
    }

    let outer_r2 = outer_r * outer_r;
    let inner_r2 = inner_r * inner_r;

    for y in min_y..max_y {
        let dy = y as i32 - cy;
        let row_off = (y as usize) * w;
        for x in min_x..max_x {
            let dx = x as i32 - cx;
            let d2 = dx * dx + dy * dy;
            if d2 > outer_r2 {
                continue;
            }
            let px = (row_off + x as usize) * 3;
            let (tr, tg, tb, a) = if d2 >= inner_r2 {
                (255.0f32, 255.0f32, 255.0f32, 0.85f32)
            } else {
                (255.0f32, 77.0f32, 79.0f32, fill_alpha)
            };
            let inv = 1.0 - a;
            rgb[px] = (rgb[px] as f32 * inv + tr * a).round().clamp(0.0, 255.0) as u8;
            rgb[px + 1] = (rgb[px + 1] as f32 * inv + tg * a).round().clamp(0.0, 255.0) as u8;
            rgb[px + 2] = (rgb[px + 2] as f32 * inv + tb * a).round().clamp(0.0, 255.0) as u8;
        }
    }

    Some(SavedPatch {
        x0: min_x,
        y0: min_y,
        x1: max_x,
        y1: max_y,
        pixels: backup,
    })
}

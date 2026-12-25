use image_webp::{ColorType, WebPEncoder};

use crate::tile_diff::DirtyRect;
use crate::RetraceError;

/// A single sub-frame ready to be muxed into an Animated WebP container.
struct EncodedAnmf {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    duration_ms: u32,
    vp8l_chunk: Vec<u8>, // Starts with "VP8L" + 4-byte len + bitstream (even padded)
}

/// Pure-Rust RIFF Animated WebP (`VP8X` + `ANIM` + `ANMF` + `VP8L`) muxer.
///
/// Supports sub-rectangle dirty frames (`dispose = 0`, `blend = overwrite`), keeping
/// UI replay videos crystal sharp and tiny without any C/MediaCodec dependencies.
pub struct AnimatedWebpMuxer {
    canvas_w: u32,
    canvas_h: u32,
    frames: Vec<EncodedAnmf>,
    sub_rgb_scratch: Vec<u8>,
    single_webp_scratch: Vec<u8>,
}

impl AnimatedWebpMuxer {
    pub fn new(canvas_w: u32, canvas_h: u32) -> Self {
        Self {
            canvas_w,
            canvas_h,
            frames: Vec::new(),
            sub_rgb_scratch: Vec::new(),
            single_webp_scratch: Vec::with_capacity(64 * 1024),
        }
    }

    /// Encodes either the full canvas (first frame) or only the dirty sub-rectangle
    /// into a lossless `VP8L` chunk and queues it as an `ANMF` frame.
    pub fn push_frame(
        &mut self,
        canvas_rgb: &[u8],
        dirty: Option<DirtyRect>,
        duration_ms: u32,
    ) -> Result<(), RetraceError> {
        let is_first = self.frames.is_empty();
        let (x, y, w, h) = if is_first {
            (0, 0, self.canvas_w, self.canvas_h)
        } else if let Some(d) = dirty {
            let x0 = (d.x0 & !1).min(self.canvas_w.saturating_sub(2));
            let y0 = (d.y0 & !1).min(self.canvas_h.saturating_sub(2));
            let x1 = d.x1.clamp(x0 + 1, self.canvas_w);
            let y1 = d.y1.clamp(y0 + 1, self.canvas_h);
            (x0, y0, x1 - x0, y1 - y0)
        } else {
            (0, 0, self.canvas_w, self.canvas_h)
        };

        let sub_slice: &[u8] = if x == 0 && y == 0 && w == self.canvas_w && h == self.canvas_h {
            canvas_rgb
        } else {
            let cw = self.canvas_w as usize;
            let row_bytes = (w as usize) * 3;
            self.sub_rgb_scratch.clear();
            self.sub_rgb_scratch.reserve((h as usize) * row_bytes);
            for row in y..(y + h) {
                let off = (row as usize * cw + x as usize) * 3;
                self.sub_rgb_scratch
                    .extend_from_slice(&canvas_rgb[off..off + row_bytes]);
            }
            &self.sub_rgb_scratch
        };

        self.single_webp_scratch.clear();
        WebPEncoder::new(&mut self.single_webp_scratch)
            .encode(sub_slice, w, h, ColorType::Rgb8)
            .map_err(|e| RetraceError::EncodeError(format!("vp8l encode failed: {e}")))?;

        if self.single_webp_scratch.len() < 20
            || &self.single_webp_scratch[0..4] != b"RIFF"
            || &self.single_webp_scratch[8..12] != b"WEBP"
        {
            return Err(RetraceError::EncodeError(
                "unexpected single-frame WebP header".into(),
            ));
        }
        let mut vp8l_chunk = self.single_webp_scratch[12..].to_vec();
        if &vp8l_chunk[0..4] != b"VP8L" {
            return Err(RetraceError::EncodeError("expected VP8L chunk".into()));
        }
        if vp8l_chunk.len() % 2 != 0 {
            vp8l_chunk.push(0);
        }

        self.frames.push(EncodedAnmf {
            x,
            y,
            w,
            h,
            duration_ms: duration_ms.clamp(10, 0x00FF_FFFF),
            vp8l_chunk,
        });
        Ok(())
    }

    /// Updates the duration of the most recently pushed frame (used when collapsing `HeartbeatSkip`).
    pub fn extend_last_duration(&mut self, duration_ms: u32) {
        if let Some(last) = self.frames.last_mut() {
            last.duration_ms = duration_ms.clamp(10, 0x00FF_FFFF);
        }
    }

    /// Finalizes and returns the complete RIFF Animated WebP bytes.
    pub fn finish(self) -> Result<Vec<u8>, RetraceError> {
        if self.frames.is_empty() {
            return Err(RetraceError::EmptyReplay);
        }

        let mut body = Vec::with_capacity(
            64 + self.frames.iter().map(|f| 24 + f.vp8l_chunk.len()).sum::<usize>(),
        );

        // 1. VP8X chunk (10 bytes payload)
        body.extend_from_slice(b"VP8X");
        body.extend_from_slice(&10u32.to_le_bytes());
        body.push(0x02); // Animation flag only (opaque RGB frames)
        body.extend_from_slice(&[0u8; 3]);
        write_u24_le(&mut body, self.canvas_w - 1);
        write_u24_le(&mut body, self.canvas_h - 1);

        // 2. ANIM chunk (6 bytes payload)
        body.extend_from_slice(b"ANIM");
        body.extend_from_slice(&6u32.to_le_bytes());
        body.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF]); // BGRA opaque black background
        body.extend_from_slice(&0u16.to_le_bytes()); // Loop forever

        // 3. ANMF chunks
        for frame in &self.frames {
            let anmf_payload_len = 16 + frame.vp8l_chunk.len();
            body.extend_from_slice(b"ANMF");
            body.extend_from_slice(&(anmf_payload_len as u32).to_le_bytes());
            write_u24_le(&mut body, frame.x / 2);
            write_u24_le(&mut body, frame.y / 2);
            write_u24_le(&mut body, frame.w - 1);
            write_u24_le(&mut body, frame.h - 1);
            write_u24_le(&mut body, frame.duration_ms);
            // Flags: bit 0 = disposal (0 = keep previous canvas), bit 1 = blending (1 = overwrite)
            body.push(0x02);
            body.extend_from_slice(&frame.vp8l_chunk);
            if anmf_payload_len % 2 != 0 {
                body.push(0);
            }
        }

        let mut out = Vec::with_capacity(12 + body.len());
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
        out.extend_from_slice(b"WEBP");
        out.extend_from_slice(&body);
        Ok(out)
    }
}

#[inline]
fn write_u24_le(buf: &mut Vec<u8>, val: u32) {
    buf.push((val & 0xFF) as u8);
    buf.push(((val >> 8) & 0xFF) as u8);
    buf.push(((val >> 16) & 0xFF) as u8);
}

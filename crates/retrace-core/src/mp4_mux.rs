use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, Profile, QpRange,
    RateControlMode, SpsPpsStrategy, UsageType,
};
use openh264::formats::{RgbSliceU8, YUVBuffer};
use openh264::OpenH264API;

use crate::RetraceError;

struct EncodedSample {
    offset: usize,
    size: u32,
    duration_ms: u32,
    is_sync: bool,
}

/// Pure-Rust ISO BMFF (`ftyp` + `moov` + `mdat`, faststart, VFR) MP4 muxer paired with
/// Cisco OpenH264 (software H.264 Baseline encoder — zero MediaCodec/VideoToolbox conflicts).
pub struct Mp4Muxer {
    width: u32,
    height: u32,
    encoder: Encoder,
    yuv_buf: YUVBuffer,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    mdat: Vec<u8>,
    samples: Vec<EncodedSample>,
}

impl Mp4Muxer {
    pub fn new(width: u32, height: u32) -> Result<Self, RetraceError> {
        let w = (width & !1).max(2);
        let h = (height & !1).max(2);

        // Scale target bitrate sensibly for resolution (~600 kbps at 360x800).
        let pixels = (w as u64) * (h as u64);
        let bitrate_bps = ((pixels * 2).clamp(250_000, 1_500_000)) as u32;

        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bufferbased)
            .bitrate(BitRate::from_bps(bitrate_bps))
            .max_frame_rate(FrameRate::from_hz(30.0))
            .profile(Profile::Baseline)
            .complexity(Complexity::Medium)
            .qp(QpRange::new(16, 36))
            .adaptive_quantization(false)
            .background_detection(false)
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .skip_frames(false)
            .debug(false);

        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config)
            .map_err(|e| RetraceError::EncodeError(format!("openh264 init failed: {e}")))?;

        Ok(Self {
            width: w,
            height: h,
            encoder,
            yuv_buf: YUVBuffer::new(w as usize, h as usize),
            sps: None,
            pps: None,
            mdat: Vec::with_capacity(64 * 1024),
            samples: Vec::new(),
        })
    }

    /// Encodes a full RGB24 frame into H.264 and appends its AVCC NAL units to `mdat`.
    pub fn push_frame(&mut self, canvas_rgb: &[u8], duration_ms: u32) -> Result<(), RetraceError> {
        let w = self.width as usize;
        let h = self.height as usize;
        let expected = w * h * 3;
        if canvas_rgb.len() < expected {
            return Err(RetraceError::InvalidFrame(format!(
                "RGB buffer too small for MP4 frame: got {}, need {expected}",
                canvas_rgb.len()
            )));
        }

        if self.samples.is_empty() {
            self.encoder.force_intra_frame();
        }

        self.yuv_buf
            .read_rgb8(RgbSliceU8::new(&canvas_rgb[..expected], (w, h)));

        let bitstream = self
            .encoder
            .encode(&self.yuv_buf)
            .map_err(|e| RetraceError::EncodeError(format!("openh264 encode failed: {e}")))?;

        let frame_type = bitstream.frame_type();
        let sample_start = self.mdat.len();
        let mut is_sync = matches!(frame_type, FrameType::IDR);

        for l in 0..bitstream.num_layers() {
            let Some(layer) = bitstream.layer(l) else {
                continue;
            };
            for n in 0..layer.nal_count() {
                let Some(raw_nal) = layer.nal_unit(n) else {
                    continue;
                };
                let nal = strip_annex_b_start_code(raw_nal);
                if nal.is_empty() {
                    continue;
                }
                let nal_type = nal[0] & 0x1F;
                match nal_type {
                    7 => {
                        if self.sps.is_none() {
                            self.sps = Some(nal.to_vec());
                        }
                    }
                    8 => {
                        if self.pps.is_none() {
                            self.pps = Some(nal.to_vec());
                        }
                    }
                    _ => {
                        if nal_type == 5 {
                            is_sync = true;
                        }
                        self.mdat.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                        self.mdat.extend_from_slice(nal);
                    }
                }
            }
        }

        let sample_size = self.mdat.len() - sample_start;
        if sample_size == 0 {
            // If encoder skipped/emitted no VCL bytes, extend previous sample if any.
            if let Some(last) = self.samples.last_mut() {
                last.duration_ms = last.duration_ms.saturating_add(duration_ms.clamp(10, 60_000));
            }
            return Ok(());
        }

        self.samples.push(EncodedSample {
            offset: sample_start,
            size: sample_size as u32,
            duration_ms: duration_ms.clamp(10, 0x00FF_FFFF),
            is_sync,
        });
        Ok(())
    }

    /// Updates the duration of the most recently pushed frame (used when collapsing `HeartbeatSkip`).
    pub fn extend_last_duration(&mut self, duration_ms: u32) {
        if let Some(last) = self.samples.last_mut() {
            last.duration_ms = duration_ms.clamp(10, 0x00FF_FFFF);
        }
    }

    /// Finalizes and returns a complete faststart ISO BMFF MP4 (`ftyp` + `moov` + `mdat`).
    pub fn finish(self) -> Result<Vec<u8>, RetraceError> {
        if self.samples.is_empty() {
            return Err(RetraceError::EmptyReplay);
        }
        let sps = self
            .sps
            .as_deref()
            .ok_or_else(|| RetraceError::EncodeError("missing H.264 SPS".into()))?;
        let pps = self
            .pps
            .as_deref()
            .ok_or_else(|| RetraceError::EncodeError("missing H.264 PPS".into()))?;

        let total_duration_ms: u32 = self
            .samples
            .iter()
            .fold(0u32, |acc, s| acc.saturating_add(s.duration_ms));

        let ftyp = build_ftyp();
        // Build `moov` once with placeholder stco=0 to know its exact byte size, then patch stco
        // with `ftyp.len() + moov.len() + 8` (start of `mdat` payload).
        let moov_placeholder = build_moov(
            self.width,
            self.height,
            total_duration_ms,
            sps,
            pps,
            &self.samples,
            0,
        );
        let mdat_payload_offset = (ftyp.len() + moov_placeholder.len() + 8) as u32;
        let moov = build_moov(
            self.width,
            self.height,
            total_duration_ms,
            sps,
            pps,
            &self.samples,
            mdat_payload_offset,
        );
        debug_assert_eq!(moov.len(), moov_placeholder.len());

        let mdat_size = (8 + self.mdat.len()) as u32;
        let mut out = Vec::with_capacity(ftyp.len() + moov.len() + 8 + self.mdat.len());
        out.extend_from_slice(&ftyp);
        out.extend_from_slice(&moov);
        out.extend_from_slice(&mdat_size.to_be_bytes());
        out.extend_from_slice(b"mdat");
        out.extend_from_slice(&self.mdat);

        // Keep `offset` field used in debug assertions
        debug_assert!(self.samples.first().map_or(true, |s| s.offset == 0));

        Ok(out)
    }
}

fn strip_annex_b_start_code(nal: &[u8]) -> &[u8] {
    if nal.len() >= 4 && nal[0] == 0 && nal[1] == 0 && nal[2] == 0 && nal[3] == 1 {
        &nal[4..]
    } else if nal.len() >= 3 && nal[0] == 0 && nal[1] == 0 && nal[2] == 1 {
        &nal[3..]
    } else {
        nal
    }
}

fn wrap_box(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let size = (8 + payload.len()) as u32;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(&size.to_be_bytes());
    b.extend_from_slice(fourcc);
    b.extend_from_slice(payload);
    b
}

fn wrap_full_box(fourcc: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let size = (12 + payload.len()) as u32;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(&size.to_be_bytes());
    b.extend_from_slice(fourcc);
    b.push(version);
    b.push(((flags >> 16) & 0xFF) as u8);
    b.push(((flags >> 8) & 0xFF) as u8);
    b.push((flags & 0xFF) as u8);
    b.extend_from_slice(payload);
    b
}

fn build_ftyp() -> Vec<u8> {
    let mut p = Vec::with_capacity(24);
    p.extend_from_slice(b"isom"); // major_brand
    p.extend_from_slice(&0x0000_0200u32.to_be_bytes()); // minor_version
    p.extend_from_slice(b"isom");
    p.extend_from_slice(b"iso2");
    p.extend_from_slice(b"avc1");
    p.extend_from_slice(b"mp41");
    wrap_box(b"ftyp", &p)
}

fn build_moov(
    width: u32,
    height: u32,
    duration_ms: u32,
    sps: &[u8],
    pps: &[u8],
    samples: &[EncodedSample],
    mdat_payload_offset: u32,
) -> Vec<u8> {
    let mvhd = build_mvhd(duration_ms);
    let trak = build_trak(
        width,
        height,
        duration_ms,
        sps,
        pps,
        samples,
        mdat_payload_offset,
    );
    let mut body = Vec::with_capacity(mvhd.len() + trak.len());
    body.extend_from_slice(&mvhd);
    body.extend_from_slice(&trak);
    wrap_box(b"moov", &body)
}

fn build_mvhd(duration_ms: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(96);
    p.extend_from_slice(&0u32.to_be_bytes()); // creation_time
    p.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    p.extend_from_slice(&1000u32.to_be_bytes()); // timescale = 1000 ticks/sec
    p.extend_from_slice(&duration_ms.to_be_bytes()); // duration
    p.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate = 1.0 (16.16)
    p.extend_from_slice(&0x0100u16.to_be_bytes()); // volume = 1.0 (8.8)
    p.extend_from_slice(&[0u8; 10]); // reserved
    write_identity_matrix(&mut p);
    p.extend_from_slice(&[0u8; 24]); // pre_defined
    p.extend_from_slice(&2u32.to_be_bytes()); // next_track_ID
    wrap_full_box(b"mvhd", 0, 0, &p)
}

fn build_trak(
    width: u32,
    height: u32,
    duration_ms: u32,
    sps: &[u8],
    pps: &[u8],
    samples: &[EncodedSample],
    mdat_payload_offset: u32,
) -> Vec<u8> {
    let tkhd = build_tkhd(width, height, duration_ms);
    let mdia = build_mdia(
        width,
        height,
        duration_ms,
        sps,
        pps,
        samples,
        mdat_payload_offset,
    );
    let mut body = Vec::with_capacity(tkhd.len() + mdia.len());
    body.extend_from_slice(&tkhd);
    body.extend_from_slice(&mdia);
    wrap_box(b"trak", &body)
}

fn build_tkhd(width: u32, height: u32, duration_ms: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(80);
    p.extend_from_slice(&0u32.to_be_bytes()); // creation_time
    p.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    p.extend_from_slice(&1u32.to_be_bytes()); // track_ID = 1
    p.extend_from_slice(&0u32.to_be_bytes()); // reserved
    p.extend_from_slice(&duration_ms.to_be_bytes()); // duration
    p.extend_from_slice(&[0u8; 8]); // reserved
    p.extend_from_slice(&0u16.to_be_bytes()); // layer
    p.extend_from_slice(&0u16.to_be_bytes()); // alternate_group
    p.extend_from_slice(&0u16.to_be_bytes()); // volume (0 for video)
    p.extend_from_slice(&0u16.to_be_bytes()); // reserved
    write_identity_matrix(&mut p);
    p.extend_from_slice(&(width << 16).to_be_bytes()); // width (16.16)
    p.extend_from_slice(&(height << 16).to_be_bytes()); // height (16.16)
    // flags: 0x000003 = track_enabled | track_in_movie
    wrap_full_box(b"tkhd", 0, 0x0000_0003, &p)
}

fn build_mdia(
    width: u32,
    height: u32,
    duration_ms: u32,
    sps: &[u8],
    pps: &[u8],
    samples: &[EncodedSample],
    mdat_payload_offset: u32,
) -> Vec<u8> {
    let mdhd = build_mdhd(duration_ms);
    let hdlr = build_hdlr();
    let minf = build_minf(width, height, sps, pps, samples, mdat_payload_offset);
    let mut body = Vec::with_capacity(mdhd.len() + hdlr.len() + minf.len());
    body.extend_from_slice(&mdhd);
    body.extend_from_slice(&hdlr);
    body.extend_from_slice(&minf);
    wrap_box(b"mdia", &body)
}

fn build_mdhd(duration_ms: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(20);
    p.extend_from_slice(&0u32.to_be_bytes()); // creation_time
    p.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    p.extend_from_slice(&1000u32.to_be_bytes()); // timescale = 1000
    p.extend_from_slice(&duration_ms.to_be_bytes()); // duration
    p.extend_from_slice(&0x55C4u16.to_be_bytes()); // language = "und"
    p.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    wrap_full_box(b"mdhd", 0, 0, &p)
}

fn build_hdlr() -> Vec<u8> {
    let mut p = Vec::with_capacity(34);
    p.extend_from_slice(&0u32.to_be_bytes()); // pre_defined
    p.extend_from_slice(b"vide"); // handler_type
    p.extend_from_slice(&[0u8; 12]); // reserved
    p.extend_from_slice(b"Retrace Video\0");
    wrap_full_box(b"hdlr", 0, 0, &p)
}

fn build_minf(
    width: u32,
    height: u32,
    sps: &[u8],
    pps: &[u8],
    samples: &[EncodedSample],
    mdat_payload_offset: u32,
) -> Vec<u8> {
    let vmhd = wrap_full_box(b"vmhd", 0, 1, &[0u8; 8]);
    let url_box = wrap_full_box(b"url ", 0, 1, &[]);
    let mut dref_p = Vec::with_capacity(4 + url_box.len());
    dref_p.extend_from_slice(&1u32.to_be_bytes());
    dref_p.extend_from_slice(&url_box);
    let dinf = wrap_box(b"dinf", &wrap_full_box(b"dref", 0, 0, &dref_p));
    let stbl = build_stbl(width, height, sps, pps, samples, mdat_payload_offset);

    let mut body = Vec::with_capacity(vmhd.len() + dinf.len() + stbl.len());
    body.extend_from_slice(&vmhd);
    body.extend_from_slice(&dinf);
    body.extend_from_slice(&stbl);
    wrap_box(b"minf", &body)
}

fn build_stbl(
    width: u32,
    height: u32,
    sps: &[u8],
    pps: &[u8],
    samples: &[EncodedSample],
    mdat_payload_offset: u32,
) -> Vec<u8> {
    let stsd = build_stsd(width, height, sps, pps);
    let stts = build_stts(samples);
    let stss = build_stss(samples);
    let stsc = build_stsc(samples.len() as u32);
    let stsz = build_stsz(samples);
    let stco = build_stco(mdat_payload_offset);

    let mut body = Vec::with_capacity(
        stsd.len() + stts.len() + stss.len() + stsc.len() + stsz.len() + stco.len(),
    );
    body.extend_from_slice(&stsd);
    body.extend_from_slice(&stts);
    body.extend_from_slice(&stss);
    body.extend_from_slice(&stsc);
    body.extend_from_slice(&stsz);
    body.extend_from_slice(&stco);
    wrap_box(b"stbl", &body)
}

fn build_stsd(width: u32, height: u32, sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let avcc = build_avcc(sps, pps);
    let mut avc1_p = Vec::with_capacity(78 + avcc.len());
    avc1_p.extend_from_slice(&[0u8; 6]); // reserved
    avc1_p.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index = 1
    avc1_p.extend_from_slice(&[0u8; 16]); // pre_defined + reserved
    avc1_p.extend_from_slice(&(width as u16).to_be_bytes());
    avc1_p.extend_from_slice(&(height as u16).to_be_bytes());
    avc1_p.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // horizresolution = 72 dpi
    avc1_p.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // vertresolution = 72 dpi
    avc1_p.extend_from_slice(&0u32.to_be_bytes()); // reserved
    avc1_p.extend_from_slice(&1u16.to_be_bytes()); // frame_count = 1
    avc1_p.extend_from_slice(&[0u8; 32]); // compressorname
    avc1_p.extend_from_slice(&0x0018u16.to_be_bytes()); // depth = 24
    avc1_p.extend_from_slice(&0xFFFFu16.to_be_bytes()); // pre_defined = -1
    avc1_p.extend_from_slice(&avcc);
    let avc1 = wrap_box(b"avc1", &avc1_p);

    let mut stsd_p = Vec::with_capacity(4 + avc1.len());
    stsd_p.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
    stsd_p.extend_from_slice(&avc1);
    wrap_full_box(b"stsd", 0, 0, &stsd_p)
}

fn build_avcc(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let profile = sps.get(1).copied().unwrap_or(66);
    let compat = sps.get(2).copied().unwrap_or(0xC0);
    let level = sps.get(3).copied().unwrap_or(30);

    let mut p = Vec::with_capacity(11 + sps.len() + pps.len());
    p.push(1); // configurationVersion
    p.push(profile); // AVCProfileIndication
    p.push(compat); // profile_compatibility
    p.push(level); // AVCLevelIndication
    p.push(0xFF); // 6 bits reserved (1) + lengthSizeMinusOne = 3 (4-byte NAL length)
    p.push(0xE1); // 3 bits reserved (1) + numOfSequenceParameterSets = 1
    p.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    p.extend_from_slice(sps);
    p.push(1); // numOfPictureParameterSets = 1
    p.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    p.extend_from_slice(pps);
    wrap_box(b"avcC", &p)
}

fn build_stts(samples: &[EncodedSample]) -> Vec<u8> {
    // Run-length encode consecutive identical frame durations for compact VFR timing.
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for s in samples {
        if let Some(last) = runs.last_mut() {
            if last.1 == s.duration_ms {
                last.0 += 1;
                continue;
            }
        }
        runs.push((1, s.duration_ms));
    }

    let mut p = Vec::with_capacity(4 + runs.len() * 8);
    p.extend_from_slice(&(runs.len() as u32).to_be_bytes());
    for (count, delta) in runs {
        p.extend_from_slice(&count.to_be_bytes());
        p.extend_from_slice(&delta.to_be_bytes());
    }
    wrap_full_box(b"stts", 0, 0, &p)
}

fn build_stss(samples: &[EncodedSample]) -> Vec<u8> {
    let mut syncs: Vec<u32> = Vec::new();
    for (idx, s) in samples.iter().enumerate() {
        if s.is_sync {
            syncs.push((idx + 1) as u32);
        }
    }
    if syncs.is_empty() {
        syncs.push(1);
    }
    let mut p = Vec::with_capacity(4 + syncs.len() * 4);
    p.extend_from_slice(&(syncs.len() as u32).to_be_bytes());
    for n in syncs {
        p.extend_from_slice(&n.to_be_bytes());
    }
    wrap_full_box(b"stss", 0, 0, &p)
}

fn build_stsc(sample_count: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(16);
    p.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
    p.extend_from_slice(&1u32.to_be_bytes()); // first_chunk = 1
    p.extend_from_slice(&sample_count.to_be_bytes()); // samples_per_chunk = all
    p.extend_from_slice(&1u32.to_be_bytes()); // sample_description_index = 1
    wrap_full_box(b"stsc", 0, 0, &p)
}

fn build_stsz(samples: &[EncodedSample]) -> Vec<u8> {
    let mut p = Vec::with_capacity(8 + samples.len() * 4);
    p.extend_from_slice(&0u32.to_be_bytes()); // sample_size = 0 (variable)
    p.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    for s in samples {
        p.extend_from_slice(&s.size.to_be_bytes());
    }
    wrap_full_box(b"stsz", 0, 0, &p)
}

fn build_stco(mdat_payload_offset: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(8);
    p.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
    p.extend_from_slice(&mdat_payload_offset.to_be_bytes());
    wrap_full_box(b"stco", 0, 0, &p)
}

fn write_identity_matrix(buf: &mut Vec<u8>) {
    let matrix: [u32; 9] = [
        0x0001_0000,
        0,
        0,
        0,
        0x0001_0000,
        0,
        0,
        0,
        0x4000_0000,
    ];
    for v in matrix {
        buf.extend_from_slice(&v.to_be_bytes());
    }
}

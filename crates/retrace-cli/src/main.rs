use std::env;
use std::path::PathBuf;
use std::process;

use retrace_core::{
    export_directory, inspect_directory, ExportFormat, ExportOptions, MaskRect, RecordKind,
    RecorderConfig, RetraceRecorder, TouchKind, TouchPoint,
};

fn usage() -> ! {
    eprintln!(
        "retrace-cli — Inspect, export, and benchmark Retrace mmap flight recordings\n\
         \n\
         USAGE:\n\
         \tretrace-cli inspect <storage_dir>\n\
         \tretrace-cli export  <storage_dir> <output.webp|output.mp4> [--format webp|mp4] [--max-seconds N] [--no-touches]\n\
         \tretrace-cli bench   [--frames N] [--out demo.webp] [--out-mp4 demo.mp4]"
    );
    process::exit(1);
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        usage();
    }

    match args[1].as_str() {
        "inspect" => {
            if args.len() < 3 {
                usage();
            }
            match inspect_directory(&args[2]) {
                Ok(i) => {
                    println!("Retrace Storage Inspection ({})", args[2]);
                    println!("  Segments           : {}", i.segment_count);
                    println!("  Total records      : {}", i.total_records);
                    println!("  Keyframes          : {}", i.keyframe_count);
                    println!("  Delta frames       : {}", i.delta_count);
                    println!("  Skipped (unchanged): {}", i.skip_count);
                    println!("  Touch events       : {}", i.touch_count);
                    println!("  Timeline duration  : {:.2}s", i.duration_ms as f64 / 1000.0);
                    println!("  Corrupt tail healed: {}", i.skipped_corrupt_tail);
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    process::exit(2);
                }
            }
        }
        "export" => {
            if args.len() < 4 {
                usage();
            }
            let dir = &args[2];
            let out = &args[3];
            let mut opts = ExportOptions::default();
            let mut explicit_format: Option<ExportFormat> = None;
            let mut idx = 4;
            while idx < args.len() {
                match args[idx].as_str() {
                    "--format" if idx + 1 < args.len() => {
                        explicit_format = match args[idx + 1].to_ascii_lowercase().as_str() {
                            "mp4" => Some(ExportFormat::Mp4),
                            "webp" => Some(ExportFormat::Webp),
                            other => {
                                eprintln!("Unknown format '{other}': expected 'webp' or 'mp4'");
                                process::exit(1);
                            }
                        };
                        idx += 2;
                    }
                    "--max-seconds" if idx + 1 < args.len() => {
                        let secs: u64 = args[idx + 1].parse().unwrap_or(30);
                        opts.max_duration_ms = if secs == 0 { None } else { Some(secs * 1000) };
                        idx += 2;
                    }
                    "--no-touches" => {
                        opts.render_touches = false;
                        idx += 1;
                    }
                    _ => idx += 1,
                }
            }
            let format = explicit_format.unwrap_or_else(|| {
                if out.to_ascii_lowercase().ends_with(".mp4") {
                    ExportFormat::Mp4
                } else {
                    ExportFormat::Webp
                }
            });
            let format_label = match format {
                ExportFormat::Webp => "Animated WebP",
                ExportFormat::Mp4 => "H.264 MP4",
            };
            match export_directory(dir, out, format, &opts) {
                Ok(s) => {
                    println!("Exported {format_label} -> {out}");
                    println!("  Resolution : {}x{}", s.width, s.height);
                    println!("  Frames     : {} ({:.2}s)", s.frame_count, s.duration_ms as f64 / 1000.0);
                    println!("  Touches    : {}", s.touch_count);
                    println!("  File size  : {:.1} KB ({} bytes)", s.output_bytes as f64 / 1024.0, s.output_bytes);
                    println!("  Encode time: {} ms", s.encode_elapsed_ms);
                    println!("  Crash tail : skipped={}", s.skipped_corrupt_tail);
                }
                Err(e) => {
                    eprintln!("Export error: {e}");
                    process::exit(2);
                }
            }
        }
        "bench" => {
            let mut frames = 60u32;
            let mut out_path: Option<PathBuf> = None;
            let mut out_mp4_path: Option<PathBuf> = None;
            let mut idx = 2;
            while idx < args.len() {
                match args[idx].as_str() {
                    "--frames" if idx + 1 < args.len() => {
                        frames = args[idx + 1].parse().unwrap_or(60);
                        idx += 2;
                    }
                    "--out" if idx + 1 < args.len() => {
                        out_path = Some(PathBuf::from(&args[idx + 1]));
                        idx += 2;
                    }
                    "--out-mp4" if idx + 1 < args.len() => {
                        out_mp4_path = Some(PathBuf::from(&args[idx + 1]));
                        idx += 2;
                    }
                    _ => idx += 1,
                }
            }
            run_bench(frames, out_path, out_mp4_path);
        }
        _ => usage(),
    }
}

fn run_bench(frames: u32, out_path: Option<PathBuf>, out_mp4_path: Option<PathBuf>) {
    let dir = env::temp_dir().join("retrace-bench-run");
    let _ = std::fs::remove_dir_all(&dir);

    let cfg = RecorderConfig::new(&dir);
    let mut rec = RetraceRecorder::open(cfg).expect("open bench recorder");

    let src_w = 1080u32;
    let src_h = 2400u32;
    let mask = MaskRect::from_pixels(90.0, 420.0, 900.0, 140.0, src_w, src_h);

    // Pre-allocate a single reusable synthetic framebuffer (simulating PixelCopy Bitmap)
    let mut rgba = vec![255u8; (src_w * src_h * 4) as usize];
    // Static UI chrome
    for y in 0..src_h {
        let (r, g, b) = if y < 200 {
            (15u8, 23u8, 42u8)
        } else {
            (248u8, 250u8, 252u8)
        };
        let row = (y * src_w * 4) as usize;
        for x in 0..src_w {
            let p = row + (x * 4) as usize;
            rgba[p] = r;
            rgba[p + 1] = g;
            rgba[p + 2] = b;
            rgba[p + 3] = 255;
        }
    }
    // Simulated password input box (to be redacted in native memory)
    for y in 420..560 {
        for x in 90..990 {
            let p = ((y * src_w + x) * 4) as usize;
            rgba[p] = 254;
            rgba[p + 1] = 226;
            rgba[p + 2] = 226;
        }
    }

    let mut latencies_us = Vec::with_capacity(frames as usize);
    let mut total_compressed = 0usize;
    let mut prev_card_y = 0u32;

    for i in 0..frames {
        // Erase previous moving card
        if i > 0 {
            for y in prev_card_y..(prev_card_y + 220).min(src_h) {
                for x in 100..980 {
                    let p = ((y * src_w + x) * 4) as usize;
                    rgba[p] = 248;
                    rgba[p + 1] = 250;
                    rgba[p + 2] = 252;
                }
            }
        }
        // Keep every 4th frame static to measure HeartbeatSkip behavior
        let card_y = if i % 4 == 3 && i > 0 {
            prev_card_y
        } else {
            700 + (i * 22) % 1200
        };
        prev_card_y = card_y;

        for y in card_y..(card_y + 220).min(src_h) {
            for x in 100..980 {
                let p = ((y * src_w + x) * 4) as usize;
                rgba[p] = 37;
                rgba[p + 1] = 99;
                rgba[p + 2] = 235;
            }
        }

        let ts = 1_000 + (i as u64) * 500;
        let res = rec
            .push_frame_rgba(&rgba, src_w, src_h, src_w * 4, ts, &[mask])
            .expect("push frame");
        latencies_us.push(res.elapsed_us);
        total_compressed += res.compressed_bytes;

        if i % 3 == 0 {
            rec.push_touch(TouchPoint {
                x: 0.5,
                y: (card_y as f32 + 110.0) / src_h as f32,
                timestamp_ms: ts,
                kind: TouchKind::Down,
            })
            .expect("push touch");
        }
        if i == 0 || i == 1 || res.kind == RecordKind::HeartbeatSkip {
            // keep quiet for summary
        }
    }

    latencies_us.sort_unstable();
    let avg_us = latencies_us.iter().sum::<u64>() as f64 / latencies_us.len() as f64;
    let p50_us = latencies_us[latencies_us.len() / 2];
    let p95_us = latencies_us[(latencies_us.len() * 95) / 100];

    println!("=== Retrace Hot-Path Benchmark ({frames} frames @ {src_w}x{src_h} -> 360x800) ===");
    println!("  Avg ingest time : {:.2} ms ({:.0} us)", avg_us / 1000.0, avg_us);
    println!("  p50 ingest time : {:.2} ms ({} us)", p50_us as f64 / 1000.0, p50_us);
    println!("  p95 ingest time : {:.2} ms ({} us)", p95_us as f64 / 1000.0, p95_us);
    println!(
        "  Ring bytes used : {:.1} KB (raw RGBA would be {:.1} MB — {:.0}x smaller)",
        total_compressed as f64 / 1024.0,
        (frames as f64 * src_w as f64 * src_h as f64 * 4.0) / (1024.0 * 1024.0),
        (frames as f64 * src_w as f64 * src_h as f64 * 4.0) / (total_compressed.max(1) as f64)
    );

    let out = out_path.unwrap_or_else(|| dir.join("bench_replay.webp"));
    let stats = rec
        .export_webp_file(&out, &ExportOptions::default())
        .expect("export webp");
    println!("=== Cold-Path Animated WebP Export ===");
    println!("  Output file     : {}", out.display());
    println!("  Frames exported : {} ({:.1}s)", stats.frame_count, stats.duration_ms as f64 / 1000.0);
    println!("  WebP file size  : {:.1} KB", stats.output_bytes as f64 / 1024.0);
    println!("  Encode time     : {} ms", stats.encode_elapsed_ms);

    let out_mp4 = out_mp4_path.unwrap_or_else(|| dir.join("bench_replay.mp4"));
    let mp4_stats = rec
        .export_mp4_file(&out_mp4, &ExportOptions::default())
        .expect("export mp4");
    println!("=== Cold-Path H.264 MP4 Export ===");
    println!("  Output file     : {}", out_mp4.display());
    println!("  Frames exported : {} ({:.1}s)", mp4_stats.frame_count, mp4_stats.duration_ms as f64 / 1000.0);
    println!("  MP4 file size   : {:.1} KB", mp4_stats.output_bytes as f64 / 1024.0);
    println!("  Encode time     : {} ms", mp4_stats.encode_elapsed_ms);

    // Also benchmark Android GPU pre-scaled PixelCopy path (360x800 direct input -> 0 CPU resize!)
    let dir_gpu = env::temp_dir().join("retrace-bench-gpu");
    let _ = std::fs::remove_dir_all(&dir_gpu);
    let mut rec_gpu = RetraceRecorder::open(RecorderConfig::new(&dir_gpu)).expect("open gpu bench");
    let gw = 360u32;
    let gh = 800u32;
    let mut g_rgba = vec![248u8; (gw * gh * 4) as usize];
    let g_mask = MaskRect::from_pixels(30.0, 140.0, 300.0, 48.0, gw, gh);
    let mut gpu_lat_us = Vec::with_capacity(frames as usize);
    let mut prev_gy = 0u32;
    for i in 0..frames {
        if i > 0 {
            for y in prev_gy..(prev_gy + 72).min(gh) {
                for x in 32..328 {
                    let p = ((y * gw + x) * 4) as usize;
                    g_rgba[p] = 248;
                    g_rgba[p + 1] = 248;
                    g_rgba[p + 2] = 248;
                }
            }
        }
        let gy = if i % 4 == 3 && i > 0 {
            prev_gy
        } else {
            230 + (i * 8) % 400
        };
        prev_gy = gy;
        for y in gy..(gy + 72).min(gh) {
            for x in 32..328 {
                let p = ((y * gw + x) * 4) as usize;
                g_rgba[p] = 37;
                g_rgba[p + 1] = 99;
                g_rgba[p + 2] = 235;
            }
        }
        let res = rec_gpu
            .push_frame_rgba(&g_rgba, gw, gh, gw * 4, 1_000 + (i as u64) * 100, &[g_mask])
            .expect("push gpu frame");
        gpu_lat_us.push(res.elapsed_us);
    }
    gpu_lat_us.sort_unstable();
    let g_avg = gpu_lat_us.iter().sum::<u64>() as f64 / gpu_lat_us.len() as f64;
    let g_p50 = gpu_lat_us[gpu_lat_us.len() / 2];
    let g_p95 = gpu_lat_us[(gpu_lat_us.len() * 95) / 100];
    println!("=== Android GPU PixelCopy Fast-Path ({frames} frames @ 360x800 pre-scaled, 0 allocs) ===");
    println!("  Avg ingest time : {:.2} ms ({:.0} us)", g_avg / 1000.0, g_avg);
    println!("  p50 ingest time : {:.2} ms ({} us)", g_p50 as f64 / 1000.0, g_p50);
    println!("  p95 ingest time : {:.2} ms ({} us)", g_p95 as f64 / 1000.0, g_p95);
}

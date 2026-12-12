//! The c41 parity harness.
//!
//! The reference is the vendored LightCraft film crate, called directly. The
//! subject is `c41-ffi`, the only path the app uses. Each fixture is a synthetic
//! negative with a clean border, so the film base, the levels and the conversion
//! all run without a scanner or a device.
//!
//! `film` checks the table path against the exact path. The rest of the harness
//! (the CLI and the GPU pipeline) lands with the app target.

use c41_ffi::{Encoding, Params, ScanSettings};
use lightcraft_film::Converter;

/// The most a table sample may differ from the exact path. The film crate's own
/// figure is under a thousandth of the range.
const TOLERANCE: f32 = 2e-3;

struct Fixture {
    name: &'static str,
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
    params: Params,
    encoding: Encoding,
}

fn negative(width: u32, height: u32, base: [f32; 3], density: f32, border: u32) -> Vec<[f32; 3]> {
    let mut pixels = Vec::with_capacity((width * height) as usize);
    let span_x = width.saturating_sub(2 * border).max(1) as f32;
    let span_y = height.saturating_sub(2 * border).max(1) as f32;
    for y in 0..height {
        for x in 0..width {
            let edge = x < border || y < border || x >= width - border || y >= height - border;
            if edge {
                pixels.push(base);
                continue;
            }
            let dx = (x - border) as f32 / span_x;
            let dy = (y - border) as f32 / span_y;
            let d = density * (0.35 * dx + 0.65 * dy);
            let t = (-d).exp();
            pixels.push([base[0] * t, base[1] * t, base[2] * t]);
        }
    }
    pixels
}

fn fixtures() -> Vec<Fixture> {
    let mut mono = Params::default();
    mono.monochrome = true;
    vec![
        Fixture {
            name: "colour",
            width: 128,
            height: 96,
            pixels: negative(128, 96, [0.92, 0.72, 0.45], 1.8, 8),
            params: Params::default(),
            encoding: Encoding::Srgb,
        },
        Fixture {
            name: "monochrome",
            width: 96,
            height: 96,
            pixels: negative(96, 96, [0.9, 0.9, 0.9], 1.6, 6),
            params: mono,
            encoding: Encoding::Srgb,
        },
        Fixture {
            name: "low-contrast",
            width: 80,
            height: 64,
            pixels: negative(80, 64, [0.88, 0.78, 0.6], 0.7, 5),
            params: Params::default(),
            encoding: Encoding::Srgb,
        },
        Fixture {
            name: "linear-scan",
            width: 80,
            height: 64,
            pixels: negative(80, 64, [0.9, 0.7, 0.42], 1.4, 5),
            params: Params::default(),
            encoding: Encoding::Linear,
        },
    ]
}

struct Stats {
    worst: f32,
    mean: f32,
    finite: bool,
}

fn stats(reference: &[[f32; 3]], subject: &[[f32; 3]]) -> Stats {
    let mut worst = 0.0f32;
    let mut sum = 0.0f64;
    let mut count = 0u64;
    let mut finite = true;
    for (a, b) in reference.iter().zip(subject) {
        for (x, y) in a.iter().zip(b) {
            finite &= y.is_finite();
            let d = (x - y).abs();
            worst = worst.max(d);
            sum += d as f64;
            count += 1;
        }
    }
    Stats {
        worst,
        mean: if count == 0 {
            0.0
        } else {
            (sum / count as f64) as f32
        },
        finite,
    }
}

fn main() -> std::process::ExitCode {
    let mut failed = false;
    println!("parity: film");

    for fixture in fixtures() {
        let measurement = match c41_ffi::measure_scan(
            &fixture.pixels,
            fixture.width,
            fixture.height,
            &ScanSettings::default(),
        ) {
            Ok(m) => m,
            Err(e) => {
                println!("  {}: measure failed: {e}", fixture.name);
                failed = true;
                continue;
            }
        };
        let analysis = match c41_ffi::analysis(&measurement, None) {
            Ok(a) => a,
            Err(e) => {
                println!("  {}: analysis failed: {e}", fixture.name);
                failed = true;
                continue;
            }
        };

        let reference_converter =
            Converter::new(&analysis, &fixture.params, fixture.encoding, None);
        let reference: Vec<[f32; 3]> = fixture
            .pixels
            .iter()
            .map(|p| reference_converter.convert(*p))
            .collect();
        let exact = c41_ffi::convert_scan_exact(
            &fixture.pixels,
            &analysis,
            &fixture.params,
            fixture.encoding,
            None,
        );
        let fast = c41_ffi::convert_scan(
            &fixture.pixels,
            &analysis,
            &fixture.params,
            fixture.encoding,
            None,
        );

        let wiring = stats(&reference, &exact);
        let tables = stats(&exact, &fast);
        let ok = wiring.worst <= 1e-6 && tables.worst <= TOLERANCE && tables.finite;
        if !ok {
            failed = true;
        }
        println!(
            "  {}: exact max {:.2e}, tables max {:.2e}, mean {:.2e}, {}",
            fixture.name,
            wiring.worst,
            tables.worst,
            tables.mean,
            if ok { "ok" } else { "FAIL" }
        );
    }

    if failed {
        println!("parity: failed");
        std::process::ExitCode::FAILURE
    } else {
        println!("parity: ok");
        std::process::ExitCode::SUCCESS
    }
}

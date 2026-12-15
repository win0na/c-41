//! The C-41 parity harness.
//!
//! The reference is the vendored LightCraft engine, called directly or through
//! its headless CLI. The subject is `C41-ffi` or an image C-41 exported. Each
//! check runs without a scanner, a device, or a GPU.
//!
//! `film` checks the table path against the exact path on synthetic negatives.
//! `cli` renders a reference through `lightcraft-cli`, proves the render repeats
//! byte for byte, and compares a candidate image when one is given.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use C41_ffi::{Encoding, Params, ScanSettings};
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
    base: Option<[f32; 3]>,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ok = match args.first().map(String::as_str) {
        None | Some("film") => film(),
        Some("dust") => dust(),
        Some("cli") => match cli(&args[1..]) {
            Ok(ok) => ok,
            Err(e) => {
                eprintln!("parity: {e}");
                false
            }
        },
        Some("export") => match export(&args[1..]) {
            Ok(ok) => ok,
            Err(e) => {
                eprintln!("parity: {e}");
                false
            }
        },
        Some("-h" | "--help") => {
            usage();
            true
        }
        Some(other) => {
            eprintln!("parity: unknown mode `{other}`; use film, cli, or export");
            false
        }
    };
    if ok {
        println!("parity: ok");
        ExitCode::SUCCESS
    } else {
        println!("parity: failed");
        ExitCode::FAILURE
    }
}

fn usage() {
    println!("usage: C41-parity [film|cli|export|dust] [options]");
    println!("  film                 tables against the exact path (the default)");
    println!("  export --cli PATH    exports the fixture from C-41 and compares the CLI render");
    println!(
        "  cli --cli PATH [--input PHOTO] [--settings FILE] [--size N] [--actual PNG] [--tolerance N]"
    );
    println!("                       without --input, renders a generated fixture twice");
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

fn dust() -> bool {
    println!("parity: dust");
    let (width, height) = (64u32, 48u32);
    let mut frame = vec![0u8; (width * height * 4) as usize];
    for pixel in frame.chunks_mut(4) {
        pixel[3] = 255;
    }
    let specks = [(12u32, 10u32), (40, 30), (55, 8)];
    for (sx, sy) in specks {
        for y in sy..sy + 2 {
            for x in sx..sx + 2 {
                let index = ((y * width + x) * 4) as usize;
                frame[index] = 255;
                frame[index + 1] = 255;
                frame[index + 2] = 255;
            }
        }
    }
    let spots = C41_ffi::detect_dust(frame.clone(), width, height, 0.08);
    let mut ok = spots.len() == specks.len();
    for (sx, sy) in specks {
        let found = spots
            .iter()
            .any(|spot| spot.x >= sx && spot.x <= sx + 1 && spot.y >= sy && spot.y <= sy + 1);
        ok &= found;
        println!(
            "  speck ({sx},{sy}): {}",
            if found { "found" } else { "missing" }
        );
    }
    let healed = C41_ffi::heal_dust(frame, width, height, spots.clone());
    let repaired = C41_ffi::detect_dust(healed, width, height, 0.08).is_empty();
    ok &= repaired;
    println!(
        "  healed: {}",
        if repaired { "clean" } else { "spots left" }
    );
    let mut flat = vec![40u8; (32 * 32 * 4) as usize];
    for pixel in flat.chunks_mut(4) {
        pixel[3] = 255;
    }
    let clear = C41_ffi::detect_dust(flat, 32, 32, 0.08).is_empty();
    ok &= clear;
    println!(
        "  flat: {}",
        if clear { "clear" } else { "false positives" }
    );
    ok
}

fn fixtures() -> Vec<Fixture> {
    let mono = Params {
        monochrome: true,
        ..Default::default()
    };
    vec![
        Fixture {
            name: "colour",
            width: 128,
            height: 96,
            pixels: negative(128, 96, [0.92, 0.72, 0.45], 1.8, 8),
            params: Params::default(),
            encoding: Encoding::Srgb,
            base: None,
        },
        Fixture {
            name: "monochrome",
            width: 96,
            height: 96,
            pixels: negative(96, 96, [0.9, 0.9, 0.9], 1.6, 6),
            params: mono,
            encoding: Encoding::Srgb,
            base: None,
        },
        Fixture {
            name: "low-contrast",
            width: 80,
            height: 64,
            pixels: negative(80, 64, [0.88, 0.78, 0.6], 0.7, 5),
            params: Params::default(),
            encoding: Encoding::Srgb,
            base: None,
        },
        Fixture {
            name: "dense",
            width: 96,
            height: 72,
            pixels: negative(96, 72, [0.95, 0.88, 0.7], 3.2, 6),
            params: Params::default(),
            encoding: Encoding::Srgb,
            base: None,
        },
        Fixture {
            name: "thin",
            width: 96,
            height: 72,
            pixels: negative(96, 72, [0.85, 0.65, 0.4], 0.15, 6),
            params: Params::default(),
            encoding: Encoding::Srgb,
            base: None,
        },
        Fixture {
            name: "linear-scan",
            width: 80,
            height: 64,
            pixels: negative(80, 64, [0.9, 0.7, 0.42], 1.4, 5),
            params: Params::default(),
            encoding: Encoding::Linear,
            base: Some([0.9, 0.78, 0.6]),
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

fn film() -> bool {
    let mut ok = true;
    println!("parity: film");

    for fixture in fixtures() {
        let measurement = match C41_ffi::measure_scan(
            &fixture.pixels,
            fixture.width,
            fixture.height,
            &ScanSettings::default(),
        ) {
            Ok(m) => m,
            Err(e) => {
                println!("  {}: measure failed: {e}", fixture.name);
                ok = false;
                continue;
            }
        };
        let analysis = match C41_ffi::analysis(&measurement, fixture.base) {
            Ok(a) => a,
            Err(e) => {
                println!("  {}: analysis failed: {e}", fixture.name);
                ok = false;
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
        let exact = C41_ffi::convert_scan_exact(
            &fixture.pixels,
            &analysis,
            &fixture.params,
            fixture.encoding,
            None,
        );
        let fast = C41_ffi::convert_scan(
            &fixture.pixels,
            &analysis,
            &fixture.params,
            fixture.encoding,
            None,
        );

        let wiring = stats(&reference, &exact);
        let tables = stats(&exact, &fast);
        let passed = wiring.worst <= 1e-6 && tables.worst <= TOLERANCE && tables.finite;
        ok &= passed;
        println!(
            "  {}: exact max {:.2e}, tables max {:.2e}, mean {:.2e}, {}",
            fixture.name,
            wiring.worst,
            tables.worst,
            tables.mean,
            if passed { "ok" } else { "FAIL" }
        );
    }
    ok
}

struct CliArgs {
    cli: PathBuf,
    input: Option<PathBuf>,
    settings: Option<PathBuf>,
    size: u32,
    actual: Option<PathBuf>,
    tolerance: u8,
}

fn parse_cli(args: &[String]) -> Result<CliArgs, String> {
    let mut cli = std::env::var_os("LIGHTCRAFT_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| "lightcraft-cli".into());
    let mut input = None;
    let mut settings = None;
    let mut size = 256u32;
    let mut actual = None;
    let mut tolerance = 2u8;
    let mut i = 0;
    while i < args.len() {
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{} expects a value", args[*i - 1]))
        };
        match args[i].as_str() {
            "--cli" => cli = value(&mut i)?.into(),
            "--input" => input = Some(value(&mut i)?.into()),
            "--settings" => settings = Some(value(&mut i)?.into()),
            "--size" => {
                size = value(&mut i)?
                    .parse()
                    .map_err(|_| "--size expects a number".to_string())?;
            }
            "--actual" => actual = Some(value(&mut i)?.into()),
            "--tolerance" => {
                tolerance = value(&mut i)?
                    .parse()
                    .map_err(|_| "--tolerance expects 0..255".to_string())?;
            }
            other => return Err(format!("unknown option `{other}`")),
        }
        i += 1;
    }
    Ok(CliArgs {
        cli,
        input,
        settings,
        size,
        actual,
        tolerance,
    })
}

/// The deterministic scan: a neutral border and a colour ramp.
///
/// Samples are linear 0..1 so the same values feed the film path and the PNG
/// written for the CLI.
fn fixture_pixels() -> (u32, u32, Vec<[f32; 3]>) {
    let (width, height) = (256u32, 192u32);
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let border = x < 8 || y < 8 || x >= width - 8 || y >= height - 8;
            let [r, g, b] = if border {
                [235, 235, 230]
            } else {
                let fx = ((x - 8) * 255 / (width - 16)) as u8;
                let fy = ((y - 8) * 255 / (height - 16)) as u8;
                let mean = (u16::from(fx) + u16::from(fy)) / 2;
                [fx, fy, mean as u8]
            };
            pixels.push([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
            ]);
        }
    }
    (width, height, pixels)
}

/// Write the scan as an 8-bit PNG for the CLI.
fn write_fixture(path: &Path) -> Result<(), String> {
    let (width, height, pixels) = fixture_pixels();
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let data: Vec<u8> = pixels
        .iter()
        .flat_map(|p| p.iter().map(|v| (v * 255.0).round() as u8))
        .collect();
    writer
        .write_image_data(&data)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn cli(args: &[String]) -> Result<bool, String> {
    let mut args = parse_cli(args)?;
    println!("parity: cli");
    let dir = Path::new("target/parity");
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    if args.input.is_none() {
        let fixture = dir.join("input.png");
        write_fixture(&fixture)?;
        args.input = Some(fixture);
    }

    let first = dir.join("reference-a.png");
    let second = dir.join("reference-b.png");
    render(&args, &first)?;
    render(&args, &second)?;
    let a = std::fs::read(&first).map_err(|e| format!("{}: {e}", first.display()))?;
    let b = std::fs::read(&second).map_err(|e| format!("{}: {e}", second.display()))?;
    if a != b {
        return Err("the CLI rendered the same input twice and the bytes differ".into());
    }

    let (width, height, reference) = decode(&first)?;
    let colours = reference
        .iter()
        .map(|p| (p[0], p[1], p[2]))
        .collect::<std::collections::HashSet<_>>()
        .len();
    if colours < 16 {
        return Err(format!("the CLI reference has only {colours} colours"));
    }
    println!("  reference: {width}x{height}, {colours} colours, deterministic");

    let mut ok = true;
    if let Some(actual) = &args.actual {
        let (aw, ah, candidate) = decode(actual)?;
        if (aw, ah) != (width, height) {
            return Err(format!(
                "{} is {aw}x{ah}; the reference is {width}x{height}",
                actual.display()
            ));
        }
        let stats = pixel_stats(&reference, &candidate);
        let passed = stats.worst <= args.tolerance;
        ok = passed;
        println!(
            "  actual: max {} of 255, mean {:.2}, tolerance {}, {}",
            stats.worst,
            stats.mean,
            args.tolerance,
            if passed { "ok" } else { "FAIL" }
        );
    }
    Ok(ok)
}

fn render(args: &CliArgs, out: &Path) -> Result<(), String> {
    let input = args
        .input
        .as_deref()
        .ok_or_else(|| "render: no input".to_string())?;
    run_cli(&args.cli, input, out, args.size, args.settings.as_deref())
}

fn run_cli(
    cli: &Path,
    input: &Path,
    out: &Path,
    size: u32,
    settings: Option<&Path>,
) -> Result<(), String> {
    let mut command = Command::new(cli);
    command
        .arg("render")
        .arg(input)
        .arg("-o")
        .arg(out)
        .arg("--size")
        .arg(size.to_string());
    if let Some(settings) = settings {
        command.arg("--settings").arg(settings);
    }
    let output = command
        .output()
        .map_err(|e| format!("running {}: {e}", cli.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} exited {}: {}",
            cli.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

/// The reference export: C-41 writes a 16-bit TIFF, the CLI renders the same
/// file, and the two are compared in sRGB 8-bit.
fn export(args: &[String]) -> Result<bool, String> {
    let args = parse_cli(args)?;
    println!("parity: export");
    let dir = Path::new("target/parity");
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    let (width, height, pixels) = fixture_pixels();
    let measurement =
        C41_ffi::measure_scan(&pixels, width, height, &C41_ffi::ScanSettings::default())?;
    let analysis = C41_ffi::analysis(&measurement, None)?;
    let mut ok = true;

    let mono = C41_ffi::Params {
        monochrome: true,
        ..C41_ffi::Params::default()
    };
    for (name, profile, params, exposure) in [
        (
            "srgb",
            C41_ffi::Profile::Srgb,
            C41_ffi::Params::default(),
            0.0,
        ),
        (
            "adobe-rgb",
            C41_ffi::Profile::AdobeRgb,
            C41_ffi::Params::default(),
            0.0,
        ),
        (
            "prophoto",
            C41_ffi::Profile::ProPhoto,
            C41_ffi::Params::default(),
            0.0,
        ),
        ("monochrome", C41_ffi::Profile::Srgb, mono, 0.0),
        (
            "linear",
            C41_ffi::Profile::Srgb,
            C41_ffi::Params::default(),
            0.0,
        ),
    ] {
        let tiff = C41_ffi::export_tiff(
            &pixels,
            width,
            height,
            &analysis,
            &params,
            C41_ffi::ExportOptions {
                encoding: if name == "linear" {
                    C41_ffi::Encoding::Linear
                } else {
                    C41_ffi::Encoding::Srgb
                },
                profile,
                neutral: None,
                exposure,
                contrast: 0.0,
                saturation: 0.0,
            },
        )?;
        let exported = dir.join(format!("C41-{name}.tiff"));
        std::fs::write(&exported, &tiff).map_err(|e| format!("{}: {e}", exported.display()))?;

        let rendered = dir.join(format!("cli-from-{name}.png"));
        run_cli(&args.cli, &exported, &rendered, args.size, None)?;
        ok &= compare_export(name, &tiff, &rendered, args.tolerance)?;
    }

    // Non-identity develop: C-41 applies -1 EV itself; the CLI applies the same
    // setting to C-41's unexposed export. Comparing those two compares the
    // develop stages, not one implementation against itself.
    let options = |exposure, contrast, saturation| C41_ffi::ExportOptions {
        encoding: C41_ffi::Encoding::Srgb,
        profile: C41_ffi::Profile::Srgb,
        neutral: None,
        exposure,
        contrast,
        saturation,
    };
    let base = C41_ffi::export_tiff(
        &pixels,
        width,
        height,
        &analysis,
        &C41_ffi::Params::default(),
        options(0.0, 0.0, 0.0),
    )?;
    let exposed = C41_ffi::export_tiff(
        &pixels,
        width,
        height,
        &analysis,
        &C41_ffi::Params::default(),
        options(-1.0, 0.0, 0.0),
    )?;
    let base_path = dir.join("C41-develop.tiff");
    std::fs::write(&base_path, &base).map_err(|e| format!("{}: {e}", base_path.display()))?;
    let settings = dir.join("exposure.json");
    std::fs::write(&settings, r#"{"light":{"exposure":-1.0}}"#)
        .map_err(|e| format!("{}: {e}", settings.display()))?;
    let rendered = dir.join("cli-from-develop.png");
    run_cli(&args.cli, &base_path, &rendered, args.size, Some(&settings))?;
    ok &= compare_export("exposure", &exposed, &rendered, args.tolerance)?;

    let contrasted = C41_ffi::export_tiff(
        &pixels,
        width,
        height,
        &analysis,
        &C41_ffi::Params::default(),
        options(0.0, 40.0, 0.0),
    )?;
    let settings = dir.join("contrast.json");
    std::fs::write(&settings, r#"{"light":{"contrast":40.0}}"#)
        .map_err(|e| format!("{}: {e}", settings.display()))?;
    let rendered = dir.join("cli-from-contrast.png");
    run_cli(&args.cli, &base_path, &rendered, args.size, Some(&settings))?;
    ok &= compare_export("contrast", &contrasted, &rendered, args.tolerance)?;

    let saturated = C41_ffi::export_tiff(
        &pixels,
        width,
        height,
        &analysis,
        &C41_ffi::Params::default(),
        options(0.0, 0.0, 40.0),
    )?;
    let settings = dir.join("saturation.json");
    std::fs::write(&settings, r#"{"color":{"saturation":40.0}}"#)
        .map_err(|e| format!("{}: {e}", settings.display()))?;
    let rendered = dir.join("cli-from-saturation.png");
    run_cli(&args.cli, &base_path, &rendered, args.size, Some(&settings))?;
    ok &= compare_export("saturation", &saturated, &rendered, args.tolerance)?;

    let app_input = dir.join("app-input.png");
    write_fixture(&app_input)?;
    let scan = std::fs::read(&app_input).map_err(|e| format!("{}: {e}", app_input.display()))?;
    let tiff = C41_ffi::develop_tiff(
        scan,
        0.0,
        0.0,
        0.0,
        false,
        C41_ffi::ProfileChoice::Srgb,
        true,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0,
        false,
        0.0,
        0.0,
        0.0,
        0,
        vec![],
    )
    .map_err(|error| error.to_string())?;
    let app_path = dir.join("app-output.tiff");
    std::fs::write(&app_path, &tiff).map_err(|e| format!("{}: {e}", app_path.display()))?;
    let decoded = C41_ffi::decode_rgb(
        &std::fs::read(&app_input).map_err(|e| format!("{}: {e}", app_input.display()))?,
    )?;
    let measurement = C41_ffi::measure_scan(
        &decoded.pixels,
        decoded.width,
        decoded.height,
        &C41_ffi::ScanSettings::default(),
    )?;
    let analysis = C41_ffi::analysis(&measurement, None)?;
    let reference = C41_ffi::export_tiff(
        &decoded.pixels,
        decoded.width,
        decoded.height,
        &analysis,
        &C41_ffi::Params::default(),
        C41_ffi::ExportOptions {
            encoding: C41_ffi::Encoding::Linear,
            profile: C41_ffi::Profile::Srgb,
            neutral: None,
            exposure: 0.0,
            contrast: 0.0,
            saturation: 0.0,
        },
    )?;
    let reference_path = dir.join("app-reference.tiff");
    std::fs::write(&reference_path, &reference)
        .map_err(|e| format!("{}: {e}", reference_path.display()))?;
    ok &= compare_export("app-path", &tiff, &reference_path, args.tolerance)?;
    Ok(ok)
}

fn compare_export(name: &str, tiff: &[u8], rendered: &Path, tolerance: u8) -> Result<bool, String> {
    let reference = C41_ffi::decode_rgb(tiff)?;
    let candidate = C41_ffi::decode_rgb(
        &std::fs::read(rendered).map_err(|e| format!("{}: {e}", rendered.display()))?,
    )?;
    if (reference.width, reference.height) != (candidate.width, candidate.height) {
        return Err(format!(
            "the CLI wrote {}x{} for {name}; C-41 exported {}x{}",
            candidate.width, candidate.height, reference.width, reference.height
        ));
    }
    let (dw, dh, depth) = (reference.width, reference.height, reference.bit_depth);
    let reference: Vec<[u8; 3]> = reference.pixels.iter().map(|p| to_srgb8(*p)).collect();
    let candidate: Vec<[u8; 3]> = candidate.pixels.iter().map(|p| to_srgb8(*p)).collect();
    let mut worst = 0u8;
    let mut sum = 0u64;
    let mut count = 0u64;
    let mut worst_at = (0usize, [0u8; 3], [0u8; 3]);
    for (i, (a, b)) in reference.iter().zip(&candidate).enumerate() {
        for (x, y) in a.iter().zip(b) {
            let d = x.abs_diff(*y);
            if d > worst {
                worst = d;
                worst_at = (i, *a, *b);
            }
            sum += u64::from(d);
            count += 1;
        }
    }
    if worst > tolerance {
        println!(
            "    worst at {}: {:?} vs {:?}",
            worst_at.0, worst_at.1, worst_at.2
        );
    }
    let mean = sum as f64 / count.max(1) as f64;
    let passed = worst <= tolerance;
    println!(
        "  {name}: {dw}x{dh}, {depth}-bit, max {worst} of 255, mean {mean:.2}, tolerance {tolerance}, {}",
        if passed { "ok" } else { "FAIL" }
    );
    Ok(passed)
}

fn to_srgb8(pixel: [f32; 3]) -> [u8; 3] {
    fn encode(value: f32) -> u8 {
        let value = value.clamp(0.0, 1.0);
        let encoded = if value <= 0.003_130_8 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    }
    [encode(pixel[0]), encode(pixel[1]), encode(pixel[2])]
}

fn decode(path: &Path) -> Result<(u32, u32, Vec<[u8; 4]>), String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut reader = png::Decoder::new(BufReader::new(file))
        .read_info()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| format!("{}: the PNG has no output buffer size", path.display()))?;
    let mut buffer = vec![0; size];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!("{}: only 8-bit PNGs are compared", path.display()));
    }
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        other => {
            return Err(format!(
                "{}: {other:?} PNGs are not compared",
                path.display()
            ));
        }
    };
    let bytes = &buffer[..info.buffer_size()];
    let mut pixels = Vec::with_capacity((info.width * info.height) as usize);
    for px in bytes.chunks_exact(channels) {
        pixels.push([px[0], px[1], px[2], if channels == 4 { px[3] } else { 255 }]);
    }
    Ok((info.width, info.height, pixels))
}

fn pixel_stats(reference: &[[u8; 4]], candidate: &[[u8; 4]]) -> Stats8 {
    let mut worst = 0u8;
    let mut sum = 0u64;
    let mut count = 0u64;
    for (a, b) in reference.iter().zip(candidate) {
        for (x, y) in a.iter().zip(b) {
            let d = x.abs_diff(*y);
            worst = worst.max(d);
            sum += d as u64;
            count += 1;
        }
    }
    Stats8 {
        worst,
        mean: if count == 0 {
            0.0
        } else {
            sum as f64 / count as f64
        },
    }
}

struct Stats8 {
    worst: u8,
    mean: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_is_byte_stable() {
        let dir = std::env::temp_dir().join("C41-parity-fixture");
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.png");
        let b = dir.join("b.png");
        write_fixture(&a).unwrap();
        write_fixture(&b).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        let (width, height, pixels) = decode(&a).unwrap();
        assert_eq!((width, height), (256, 192));
        assert!(pixels.iter().all(|p| p[3] == 255));
        let colours = pixels
            .iter()
            .map(|p| (p[0], p[1], p[2]))
            .collect::<std::collections::HashSet<_>>()
            .len();
        assert!(colours > 16, "the fixture carried {colours} colours");
    }

    #[test]
    fn a_missing_cli_fails_with_its_path() {
        let error = cli(&["--cli".into(), "/nonexistent/lightcraft-cli".into()])
            .expect_err("a missing binary must fail");
        assert!(
            error.contains("running /nonexistent/lightcraft-cli"),
            "{error}"
        );
    }

    #[test]
    fn stats_report_the_worst_channel() {
        let a = vec![[10, 20, 30, 255]];
        let b = vec![[10, 22, 30, 255]];
        let stats = pixel_stats(&a, &b);
        assert_eq!(stats.worst, 2);
        assert!((stats.mean - 0.5).abs() < 1e-9);
    }
}

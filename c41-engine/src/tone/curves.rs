//! Levels, parametric curves, and point curves.

use crate::settings::{CurvePoint, LevelChannel, LevelsSettings, ParametricCurve, PointCurves};
use crate::tone::math::{decode_display_f64, encode_display_f64, finite_f32, slider_unit};

/// Default identity check for one levels channel.
pub(crate) fn level_channel_is_identity(channel: &LevelChannel) -> bool {
    channel.input_black == 0.0
        && channel.input_white == 1.0
        && channel.gamma == 1.0
        && channel.output_black == 0.0
        && channel.output_white == 1.0
}

/// Default identity check for all levels channels.
pub(crate) fn levels_is_identity(levels: &LevelsSettings) -> bool {
    level_channel_is_identity(&levels.master)
        && level_channel_is_identity(&levels.red)
        && level_channel_is_identity(&levels.green)
        && level_channel_is_identity(&levels.blue)
}

fn level_unit(value: f32, fallback: f64) -> f64 {
    if value.is_finite() {
        f64::from(value.clamp(0.0, 1.0))
    } else {
        fallback
    }
}

fn level_gamma(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value.clamp(0.1, 10.0))
    } else {
        1.0
    }
}

fn apply_level_channel_f64(value: f64, channel: &LevelChannel) -> f64 {
    let input_black = level_unit(channel.input_black, 0.0);
    let input_white = level_unit(channel.input_white, 1.0);
    let output_black = level_unit(channel.output_black, 0.0);
    let output_white = level_unit(channel.output_white, 1.0);
    let gamma = level_gamma(channel.gamma);
    let input = if value.is_finite() { value } else { 0.0 };
    let span = input_white - input_black;
    let normalized = if span > 1.0e-9 {
        ((input - input_black) / span).clamp(0.0, 1.0)
    } else {
        // Degenerate settings are outside the validated domain; fall back to a
        // unit input range so the result stays finite.
        input.clamp(0.0, 1.0)
    };
    let corrected = normalized.powf(1.0 / gamma);
    let output = output_black + corrected * (output_white - output_black);
    if output.is_finite() {
        output.clamp(0.0, 1.0)
    } else {
        output_black
    }
}

/// Applies one channel of levels to an encoded scalar in `0..=1`.
///
/// Inputs are clamped to the input black and white points. Gamma uses
/// `normalized^(1 / gamma)`, so gamma values above one lighten midtones and
/// values below one darken them. Output is bounded by the channel output range
/// inside `0..=1`.
pub fn apply_level_channel_encoded(value: f32, channel: &LevelChannel) -> f32 {
    finite_f32(apply_level_channel_f64(f64::from(value), channel))
}

fn apply_levels_encoded_channel(
    encoded: f64,
    master: &LevelChannel,
    channel: &LevelChannel,
) -> f64 {
    let master_identity = level_channel_is_identity(master);
    let channel_identity = level_channel_is_identity(channel);
    if master_identity && channel_identity {
        return encoded;
    }
    let after_master = if master_identity {
        encoded
    } else {
        apply_level_channel_f64(encoded, master)
    };
    if channel_identity {
        after_master
    } else {
        apply_level_channel_f64(after_master, channel)
    }
}

/// Applies master and per-channel levels to an encoded RGB pixel.
///
/// Channels are processed independently in master, red, green, blue order.
/// Each transformed channel is clamped to `0..=1`.
pub fn apply_levels_encoded(pixel: [f32; 3], levels: &LevelsSettings) -> [f32; 3] {
    if levels_is_identity(levels) {
        return pixel;
    }
    let output = [
        apply_levels_encoded_channel(f64::from(pixel[0]), &levels.master, &levels.red),
        apply_levels_encoded_channel(f64::from(pixel[1]), &levels.master, &levels.green),
        apply_levels_encoded_channel(f64::from(pixel[2]), &levels.master, &levels.blue),
    ];
    [
        finite_f32(output[0]),
        finite_f32(output[1]),
        finite_f32(output[2]),
    ]
}

/// Applies master and per-channel levels to one working linear RGB pixel.
///
/// Levels operate in the display-encoded domain. Untouched channels are
/// returned unchanged; transformed channels clamp to the output range inside
/// linear `0..=1`. Default settings return the input pixel unchanged.
pub fn apply_levels_pixel(pixel: [f32; 3], levels: &LevelsSettings) -> [f32; 3] {
    if levels_is_identity(levels) {
        return pixel;
    }
    let master_identity = level_channel_is_identity(&levels.master);
    let transform = |value: f32, channel: &LevelChannel| -> f32 {
        if master_identity && level_channel_is_identity(channel) {
            return value;
        }
        let encoded = encode_display_f64(f64::from(value));
        let mapped = apply_levels_encoded_channel(encoded, &levels.master, channel);
        finite_f32(decode_display_f64(mapped))
    };
    [
        transform(pixel[0], &levels.red),
        transform(pixel[1], &levels.green),
        transform(pixel[2], &levels.blue),
    ]
}

/// Shape-preserving monotone cubic curve through sorted points.
#[derive(Clone, Debug)]
pub(crate) struct MonotoneCurve {
    xs: Vec<f64>,
    ys: Vec<f64>,
    slopes: Vec<f64>,
    identity: bool,
}

impl MonotoneCurve {
    pub(crate) fn identity() -> Self {
        Self {
            xs: Vec::new(),
            ys: Vec::new(),
            slopes: Vec::new(),
            identity: true,
        }
    }

    pub(crate) fn from_points(points: &[CurvePoint]) -> Self {
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut last_x = f64::NEG_INFINITY;
        for point in points.iter().take(64) {
            if !point.input.is_finite() || !point.output.is_finite() {
                continue;
            }
            let x = f64::from(point.input.clamp(0.0, 1.0));
            let y = f64::from(point.output.clamp(0.0, 1.0));
            if x <= last_x {
                continue;
            }
            last_x = x;
            xs.push(x);
            ys.push(y);
        }
        Self::from_xy(xs, ys)
    }

    pub(crate) fn from_xy(xs: Vec<f64>, ys: Vec<f64>) -> Self {
        if xs.is_empty() || xs.len() != ys.len() {
            return Self::identity();
        }
        let identity = xs.len() >= 2
            && xs[0] == 0.0
            && *xs.last().unwrap_or(&0.0) == 1.0
            && xs.iter().zip(&ys).all(|(x, y)| x == y);
        if identity {
            return Self {
                xs,
                ys,
                slopes: Vec::new(),
                identity: true,
            };
        }
        if xs.len() == 1 {
            return Self {
                xs,
                ys,
                slopes: vec![0.0],
                identity: false,
            };
        }
        let n = xs.len();
        let mut secants = vec![0.0f64; n - 1];
        let mut heights = vec![0.0f64; n - 1];
        for index in 0..n - 1 {
            let height = xs[index + 1] - xs[index];
            heights[index] = height;
            secants[index] = if height > 0.0 {
                (ys[index + 1] - ys[index]) / height
            } else {
                0.0
            };
        }
        let mut slopes = vec![0.0f64; n];
        if n == 2 {
            slopes[0] = secants[0];
            slopes[1] = secants[0];
        } else {
            slopes[0] = endpoint_slope(heights[0], heights[1], secants[0], secants[1]);
            slopes[n - 1] = endpoint_slope(
                heights[n - 2],
                heights[n - 3],
                secants[n - 2],
                secants[n - 3],
            );
            for index in 1..n - 1 {
                let left = secants[index - 1];
                let right = secants[index];
                slopes[index] = if left * right <= 0.0 {
                    0.0
                } else {
                    let h_left = heights[index - 1];
                    let h_right = heights[index];
                    let w1 = 2.0 * h_right + h_left;
                    let w2 = h_right + 2.0 * h_left;
                    (w1 + w2) / (w1 / left + w2 / right)
                };
            }
        }
        Self {
            xs,
            ys,
            slopes,
            identity: false,
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        self.identity
    }

    pub(crate) fn eval(&self, x: f64) -> f64 {
        let x = if x.is_finite() {
            x.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.identity || self.xs.is_empty() {
            return x;
        }
        if self.xs.len() == 1 {
            return self.ys.first().copied().unwrap_or(x).clamp(0.0, 1.0);
        }
        let first = self.xs[0];
        let last = self.xs[self.xs.len() - 1];
        if x <= first {
            return self.ys[0];
        }
        if x >= last {
            return self.ys[self.ys.len() - 1];
        }
        let upper = self.xs.partition_point(|&knot| knot <= x);
        let index = upper.saturating_sub(1).min(self.xs.len() - 2);
        let x0 = self.xs[index];
        let x1 = self.xs[index + 1];
        let y0 = self.ys[index];
        let y1 = self.ys[index + 1];
        let height = x1 - x0;
        if height <= 0.0 {
            return y0.clamp(0.0, 1.0);
        }
        let t = ((x - x0) / height).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let m0 = self.slopes[index];
        let m1 = self.slopes[index + 1];
        let value = h00 * y0 + h10 * height * m0 + h01 * y1 + h11 * height * m1;
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            y0.clamp(0.0, 1.0)
        }
    }
}

fn endpoint_slope(h0: f64, h1: f64, d0: f64, d1: f64) -> f64 {
    let mut slope = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
    if d0 == 0.0 || (slope > 0.0 && d0 < 0.0) || (slope < 0.0 && d0 > 0.0) {
        slope = 0.0;
    } else if ((d0 > 0.0 && d1 < 0.0) || (d0 < 0.0 && d1 > 0.0)) && slope.abs() > 3.0 * d0.abs() {
        slope = 3.0 * d0;
    }
    slope
}

/// Evaluates a point curve at an encoded scalar in `0..=1`.
///
/// Empty and identity curves return the clamped input. The curve uses a
/// piecewise monotone cubic Hermite (PCHIP) through strictly increasing inputs;
/// inputs outside the point range clamp to the endpoint outputs, and outputs
/// are bounded to `0..=1`.
pub fn evaluate_point_curve(curve: &[CurvePoint], x: f32) -> f32 {
    let prepared = MonotoneCurve::from_points(curve);
    finite_f32(prepared.eval(f64::from(x)))
}

/// Prepared master and per-channel point curves.
#[derive(Clone, Debug)]
pub(crate) struct PreparedPointCurves {
    master: MonotoneCurve,
    red: MonotoneCurve,
    green: MonotoneCurve,
    blue: MonotoneCurve,
}

impl PreparedPointCurves {
    pub(crate) fn new(curves: &PointCurves) -> Self {
        Self {
            master: MonotoneCurve::from_points(&curves.master),
            red: MonotoneCurve::from_points(&curves.red),
            green: MonotoneCurve::from_points(&curves.green),
            blue: MonotoneCurve::from_points(&curves.blue),
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        self.master.is_identity()
            && self.red.is_identity()
            && self.green.is_identity()
            && self.blue.is_identity()
    }

    fn apply_encoded_channel(&self, value: f64, channel: &MonotoneCurve) -> f64 {
        if self.master.is_identity() && channel.is_identity() {
            return value.clamp(0.0, 1.0);
        }
        let clamped = value.clamp(0.0, 1.0);
        let after_master = if self.master.is_identity() {
            clamped
        } else {
            self.master.eval(clamped)
        };
        if channel.is_identity() {
            after_master
        } else {
            channel.eval(after_master)
        }
    }

    pub(crate) fn apply_encoded(&self, pixel: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return [
                finite_f32(f64::from(pixel[0]).clamp(0.0, 1.0)),
                finite_f32(f64::from(pixel[1]).clamp(0.0, 1.0)),
                finite_f32(f64::from(pixel[2]).clamp(0.0, 1.0)),
            ];
        }
        [
            finite_f32(self.apply_encoded_channel(f64::from(pixel[0]), &self.red)),
            finite_f32(self.apply_encoded_channel(f64::from(pixel[1]), &self.green)),
            finite_f32(self.apply_encoded_channel(f64::from(pixel[2]), &self.blue)),
        ]
    }

    pub(crate) fn apply_linear(&self, pixel: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return pixel;
        }
        let transform = |value: f32, channel: &MonotoneCurve| -> f32 {
            if self.master.is_identity() && channel.is_identity() {
                return value;
            }
            let encoded = encode_display_f64(f64::from(value)).clamp(0.0, 1.0);
            let mapped = self.apply_encoded_channel(encoded, channel);
            finite_f32(decode_display_f64(mapped))
        };
        [
            transform(pixel[0], &self.red),
            transform(pixel[1], &self.green),
            transform(pixel[2], &self.blue),
        ]
    }
}

/// Applies master then per-channel point curves to an encoded RGB pixel.
pub fn apply_point_curves_encoded(pixel: [f32; 3], curves: &PointCurves) -> [f32; 3] {
    PreparedPointCurves::new(curves).apply_encoded(pixel)
}

/// Applies master then per-channel point curves to one working linear RGB pixel.
///
/// Curves operate in the display-encoded domain. Default and identity point
/// curves return the pixel unchanged, including out-of-range values. Active
/// curves clamp transformed channels to `0..=1` and decode back to linear.
pub fn apply_point_curves(pixel: [f32; 3], curves: &PointCurves) -> [f32; 3] {
    PreparedPointCurves::new(curves).apply_linear(pixel)
}

/// Parametric curve knots and weights.
const PARAMETRIC_KNOTS: [f64; 6] = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0];
const PARAMETRIC_AMPLITUDE: f64 = 0.12;
const PARAMETRIC_WEIGHTS: [[f64; 4]; 4] = [
    [0.7, 0.3, 0.0, 0.0],
    [0.3, 0.7, 0.3, 0.0],
    [0.0, 0.3, 0.7, 0.3],
    [0.0, 0.0, 0.3, 0.7],
];

/// Shape-preserving monotone curve for the four parametric region sliders.
#[derive(Clone, Debug)]
pub(crate) struct PreparedParametricCurve {
    curve: Option<MonotoneCurve>,
}

impl PreparedParametricCurve {
    pub(crate) fn new(curves: &ParametricCurve) -> Self {
        let sliders = [
            slider_unit(curves.shadows),
            slider_unit(curves.darks),
            slider_unit(curves.lights),
            slider_unit(curves.highlights),
        ];
        if sliders.iter().all(|value| *value == 0.0) {
            return Self { curve: None };
        }
        let mut ys = PARAMETRIC_KNOTS;
        for (knot, weights) in PARAMETRIC_WEIGHTS.iter().enumerate() {
            let offset = weights
                .iter()
                .zip(sliders.iter())
                .map(|(weight, slider)| weight * slider)
                .sum::<f64>();
            ys[knot + 1] = PARAMETRIC_KNOTS[knot + 1] + PARAMETRIC_AMPLITUDE * offset;
        }
        Self {
            curve: Some(MonotoneCurve::from_xy(
                PARAMETRIC_KNOTS.to_vec(),
                ys.to_vec(),
            )),
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        self.curve.is_none()
    }

    pub(crate) fn eval_encoded(&self, x: f64) -> f64 {
        match &self.curve {
            Some(curve) => curve.eval(x),
            None => {
                if x.is_finite() {
                    x.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
        }
    }

    pub(crate) fn apply_encoded(&self, pixel: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return [
                finite_f32(f64::from(pixel[0]).clamp(0.0, 1.0)),
                finite_f32(f64::from(pixel[1]).clamp(0.0, 1.0)),
                finite_f32(f64::from(pixel[2]).clamp(0.0, 1.0)),
            ];
        }
        [
            finite_f32(self.eval_encoded(f64::from(pixel[0]))),
            finite_f32(self.eval_encoded(f64::from(pixel[1]))),
            finite_f32(self.eval_encoded(f64::from(pixel[2]))),
        ]
    }

    pub(crate) fn apply_linear(&self, pixel: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return pixel;
        }
        let encode_and_eval = |value: f32| -> f32 {
            let encoded = encode_display_f64(f64::from(value)).clamp(0.0, 1.0);
            finite_f32(decode_display_f64(self.eval_encoded(encoded)))
        };
        [
            encode_and_eval(pixel[0]),
            encode_and_eval(pixel[1]),
            encode_and_eval(pixel[2]),
        ]
    }
}

/// Evaluates the parametric curve at an encoded scalar in `0..=1`.
pub fn evaluate_parametric_curve(curve: &ParametricCurve, x: f32) -> f32 {
    let prepared = PreparedParametricCurve::new(curve);
    finite_f32(prepared.eval_encoded(f64::from(x)))
}

/// Applies the parametric curve to an encoded RGB pixel.
pub fn apply_parametric_curves_encoded(pixel: [f32; 3], curves: &ParametricCurve) -> [f32; 3] {
    PreparedParametricCurve::new(curves).apply_encoded(pixel)
}

/// Applies the shadows, darks, lights, and highlights parametric curve to one
/// working linear RGB pixel.
///
/// Slider values in `-100..=100` shift the corresponding smooth region of a
/// monotone cubic curve whose endpoints remain fixed. Default settings return
/// the pixel unchanged; active curves clamp transformed channels to `0..=1`.
pub fn apply_parametric_curves(pixel: [f32; 3], curves: &ParametricCurve) -> [f32; 3] {
    PreparedParametricCurve::new(curves).apply_linear(pixel)
}

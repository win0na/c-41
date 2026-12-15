//! Tone, curves, and levels settings.

use super::Validator;

/// Exposure and base tone adjustments.
#[derive(Clone, Debug, PartialEq)]
pub struct ToneSettings {
    /// Exposure in stops, `-5..=5`.
    pub exposure: f32,
    /// Image-adaptive contrast, `-100..=100`.
    pub contrast: f32,
    /// Highlight recovery, `-100..=100`.
    pub highlights: f32,
    /// Shadow recovery, `-100..=100`.
    pub shadows: f32,
    /// White endpoint, `-100..=100`.
    pub whites: f32,
    /// Black endpoint, `-100..=100`.
    pub blacks: f32,
    /// Global local-tone strength applied through luminosity masks.
    pub local_tone: f32,
    /// Per-channel and master levels.
    pub levels: LevelsSettings,
    /// When set, analysis computes tone endpoints before rendering.
    pub auto_tone: bool,
}

impl Default for ToneSettings {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            local_tone: 0.0,
            levels: LevelsSettings::default(),
            auto_tone: false,
        }
    }
}

impl ToneSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        validator.range("tone.exposure", self.exposure, -5.0, 5.0);
        validator.range("tone.contrast", self.contrast, -100.0, 100.0);
        validator.range("tone.highlights", self.highlights, -100.0, 100.0);
        validator.range("tone.shadows", self.shadows, -100.0, 100.0);
        validator.range("tone.whites", self.whites, -100.0, 100.0);
        validator.range("tone.blacks", self.blacks, -100.0, 100.0);
        validator.range("tone.local_tone", self.local_tone, -100.0, 100.0);
        self.levels.validate(validator);
    }
}

crate::hash_fields!(ToneSettings {
    exposure,
    contrast,
    highlights,
    shadows,
    whites,
    blacks,
    local_tone,
    levels,
    auto_tone,
});

/// One channel of a levels adjustment.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelChannel {
    pub input_black: f32,
    pub input_white: f32,
    pub gamma: f32,
    pub output_black: f32,
    pub output_white: f32,
}

impl Default for LevelChannel {
    fn default() -> Self {
        Self {
            input_black: 0.0,
            input_white: 1.0,
            gamma: 1.0,
            output_black: 0.0,
            output_white: 1.0,
        }
    }
}

impl LevelChannel {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.unit(&format!("{path}.input_black"), self.input_black);
        validator.unit(&format!("{path}.input_white"), self.input_white);
        validator.unit(&format!("{path}.output_black"), self.output_black);
        validator.unit(&format!("{path}.output_white"), self.output_white);
        validator.range(&format!("{path}.gamma"), self.gamma, 0.1, 10.0);
        validator.check(
            self.input_black < self.input_white,
            &format!("{path}.input_black"),
            "must be below input_white",
        );
        validator.check(
            self.output_black < self.output_white,
            &format!("{path}.output_black"),
            "must be below output_white",
        );
    }
}

crate::hash_fields!(LevelChannel {
    input_black,
    input_white,
    gamma,
    output_black,
    output_white,
});

/// Master and per-channel levels.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct LevelsSettings {
    pub master: LevelChannel,
    pub red: LevelChannel,
    pub green: LevelChannel,
    pub blue: LevelChannel,
}

impl LevelsSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        self.master.validate(validator, "tone.levels.master");
        self.red.validate(validator, "tone.levels.red");
        self.green.validate(validator, "tone.levels.green");
        self.blue.validate(validator, "tone.levels.blue");
    }
}

crate::hash_fields!(LevelsSettings {
    master,
    red,
    green,
    blue,
});

/// Four-region parametric curve strengths.
#[derive(Clone, Debug, PartialEq)]
pub struct ParametricCurve {
    pub shadows: f32,
    pub darks: f32,
    pub lights: f32,
    pub highlights: f32,
}

impl Default for ParametricCurve {
    fn default() -> Self {
        Self {
            shadows: 0.0,
            darks: 0.0,
            lights: 0.0,
            highlights: 0.0,
        }
    }
}

impl ParametricCurve {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.shadows"), self.shadows, -100.0, 100.0);
        validator.range(&format!("{path}.darks"), self.darks, -100.0, 100.0);
        validator.range(&format!("{path}.lights"), self.lights, -100.0, 100.0);
        validator.range(
            &format!("{path}.highlights"),
            self.highlights,
            -100.0,
            100.0,
        );
    }
}

crate::hash_fields!(ParametricCurve {
    shadows,
    darks,
    lights,
    highlights,
});

/// One control point on a point curve.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvePoint {
    pub input: f32,
    pub output: f32,
}

impl Default for CurvePoint {
    fn default() -> Self {
        Self {
            input: 0.0,
            output: 0.0,
        }
    }
}

impl CurvePoint {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.unit(&format!("{path}.input"), self.input);
        validator.unit(&format!("{path}.output"), self.output);
    }
}

crate::hash_fields!(CurvePoint { input, output });

/// Point curves for the master channel and each RGB channel.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PointCurves {
    pub master: Vec<CurvePoint>,
    pub red: Vec<CurvePoint>,
    pub green: Vec<CurvePoint>,
    pub blue: Vec<CurvePoint>,
}

impl PointCurves {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validate_curve(validator, &format!("{path}.master"), &self.master);
        validate_curve(validator, &format!("{path}.red"), &self.red);
        validate_curve(validator, &format!("{path}.green"), &self.green);
        validate_curve(validator, &format!("{path}.blue"), &self.blue);
    }
}

crate::hash_fields!(PointCurves {
    master,
    red,
    green,
    blue,
});

fn validate_curve(validator: &mut Validator, path: &str, points: &[CurvePoint]) {
    if points.len() > 64 {
        validator.issue(path, "must have at most 64 points");
    }
    for (index, point) in points.iter().enumerate() {
        point.validate(validator, &format!("{path}[{index}]"));
        if index > 0 && point.input <= points[index - 1].input {
            validator.issue(
                &format!("{path}[{index}].input"),
                "point inputs must be strictly increasing",
            );
        }
    }
}

/// Parametric and point curve settings.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CurvesSettings {
    pub parametric: ParametricCurve,
    pub point: PointCurves,
}

impl CurvesSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        self.parametric.validate(validator, "curves.parametric");
        self.point.validate(validator, "curves.point");
    }
}

crate::hash_fields!(CurvesSettings { parametric, point });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_curves_and_levels_are_reported() {
        let mut validator = Validator::new();
        let curves = PointCurves {
            master: vec![
                CurvePoint {
                    input: 0.5,
                    output: 0.4,
                },
                CurvePoint {
                    input: 0.5,
                    output: 0.6,
                },
            ],
            ..PointCurves::default()
        };
        curves.validate(&mut validator, "curves.point");
        assert!(validator.finish().is_err());

        let mut validator = Validator::new();
        let levels = LevelsSettings {
            master: LevelChannel {
                input_black: 0.8,
                input_white: 0.2,
                ..LevelChannel::default()
            },
            ..LevelsSettings::default()
        };
        levels.validate(&mut validator);
        assert!(validator.finish().is_err());
    }
}

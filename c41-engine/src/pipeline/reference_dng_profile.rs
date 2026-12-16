//! Calibrated reference DNG rendering profile.
//!
//! The synthetic LinearRaw DNG probes are rendered through Lightroom's
//! embedded camera profile path, which applies a tone/color rendering absent
//! from the untagged TIFF path. These compact fitted coefficients reproduce
//! the calibrated pointwise transform in working ProPhoto linear RGB.

use crate::frame::LinearImage;

const DEGREE: usize = 5;
const COEFF_COUNT: usize = 50;

const NEUTRAL_COEFFS: [f64; 6] = [
    6.821033456164e+01,
    6.538741793412e+01,
    -3.920348092848e+01,
    -6.771392826808e+00,
    2.101430560704e+01,
    -8.601447458106e+00,
];

const COEFF_L: [f64; COEFF_COUNT] = [
    1.409901789625e+01,
    3.295169398303e+01,
    -1.755593137174e+02,
    -2.105030013044e+02,
    7.945669374599e+01,
    -2.517384757075e+01,
    -2.070285378483e+01,
    1.257735193177e+02,
    1.070708212866e+02,
    2.108377574811e+02,
    -5.586199072999e+00,
    4.062753380602e+01,
    -3.527706449338e+02,
    3.545815617209e+01,
    1.875452145118e+02,
    -1.079898631134e+02,
    1.170376373486e+02,
    -1.774354806662e+02,
    6.290727642756e+01,
    5.828862008429e+01,
    -6.619826342258e+01,
    2.275932137452e+02,
    7.795135197485e+02,
    3.793331184006e+02,
    1.301599476259e+00,
    8.318598623189e+01,
    -6.806835040896e+02,
    -1.491615377961e+02,
    2.772622654922e+02,
    -1.865811418472e+02,
    9.708654386055e+02,
    -8.853675077622e+02,
    1.234763595291e+02,
    2.366486933817e+02,
    5.576194940753e+01,
    -1.087923758512e+03,
    -9.780422105483e+02,
    3.647855188988e+02,
    -1.860177014906e+02,
    4.384460950651e+02,
    -1.152781042399e+03,
    -8.058463855046e+02,
    5.432760060009e+02,
    2.324697431205e+02,
    8.991447637177e+02,
    -7.332198598510e+02,
    -1.696661997341e+02,
    1.182253917360e+03,
    -1.748376042446e+02,
    6.548108331639e+02,
];

const COEFF_A: [f64; COEFF_COUNT] = [
    2.598910502786e+01,
    6.611791574797e+01,
    -2.629257681669e+02,
    -4.366491441652e+02,
    -8.922403970413e+01,
    6.902421710844e+01,
    -3.810121245973e+01,
    1.673048339267e+02,
    4.863329387382e+02,
    1.387122037857e+02,
    -6.432173421056e+01,
    -2.952862606359e+01,
    -3.517055481543e+02,
    -1.093721053393e+02,
    4.614700726628e+02,
    2.575867696592e+02,
    2.099201278396e+02,
    -8.804705656245e+01,
    -2.578414200397e+02,
    -2.566147631180e+02,
    -1.576629021144e+02,
    2.925936921675e+02,
    1.886724875341e+03,
    1.335064262479e+03,
    -1.496787286302e+02,
    1.173580519531e+02,
    -1.308674295952e+03,
    -3.867242643625e+02,
    7.986128349147e+02,
    6.216475780042e+02,
    1.011027852506e+03,
    -1.171727949527e+03,
    -1.397867383743e+03,
    -3.065441274597e+02,
    1.139274605651e+02,
    -2.497964868444e+03,
    -2.816531599756e+03,
    8.942939811056e+02,
    7.054164974923e+02,
    6.890916933756e+02,
    -2.086296113455e+03,
    -2.481720116342e+03,
    7.345498020438e+02,
    7.929337809924e+02,
    2.422384040955e+03,
    -1.691737466503e+03,
    -1.178480462374e+03,
    2.349316081918e+03,
    -6.717677947727e+02,
    1.480881447761e+03,
];

const COEFF_B: [f64; COEFF_COUNT] = [
    9.859748770359e+01,
    1.523986298571e+01,
    2.641008869613e+02,
    1.705866259196e+02,
    -1.143762415913e+02,
    2.179501866979e+01,
    3.794106561513e+01,
    1.393913209011e+02,
    -5.023534321423e+02,
    3.248160996250e+01,
    5.909306626007e+01,
    5.228524114816e+01,
    -2.266984549022e+02,
    3.753167201613e+02,
    -3.270240515706e+02,
    -2.738859087263e+02,
    -4.025595784034e+01,
    1.271432210615e+02,
    1.913802618216e+02,
    1.564900875619e+02,
    -1.578516180007e+01,
    -3.005303743021e+02,
    -1.424056535106e+03,
    -2.314015563103e+02,
    4.136561100652e+01,
    -8.307163534473e+01,
    6.651635649999e+02,
    4.132983423171e+02,
    -6.209796595334e+02,
    -7.989897832557e+01,
    -3.145574946084e+02,
    8.706512071908e+02,
    6.269766351666e+02,
    -1.154021474636e+02,
    1.343821804023e+02,
    2.243953787882e+03,
    1.436596446187e+03,
    -5.190447909805e+02,
    -6.044687369199e+02,
    -4.396457721944e+02,
    1.061873908047e+03,
    5.946660573462e+02,
    -7.950283154520e+02,
    -1.170345969356e+03,
    -1.957147135705e+03,
    6.827533336694e+02,
    6.541625041321e+02,
    -1.024820075603e+03,
    9.222402526349e+02,
    -4.850815065865e+02,
];

const NEUTRAL_CURVE: [(f64, f64); 14] = [
    (0.0000000000, 0.0000000000),
    (0.0343327993, 0.0368659399),
    (0.0908369574, 0.1606512030),
    (0.1250019074, 0.2487613679),
    (0.1946135653, 0.4096682083),
    (0.3515373465, 0.6602754159),
    (0.4921950103, 0.7975364406),
    (0.5000076295, 0.8036073700),
    (0.5078202487, 0.8095487186),
    (0.5775844968, 0.8569573219),
    (0.7500114443, 0.9397461716),
    (0.8750133516, 0.9770467494),
    (0.8962691691, 0.9817001676),
    (1.0000000000, 1.0000000000),
];

const PRO: [[f64; 3]; 3] = [
    [0.7976749, 0.1351917, 0.0313534],
    [0.2880402, 0.7118741, 0.0000857],
    [0.0, 0.0, 0.82521],
];
const PRO_INV: [[f64; 3]; 3] = [
    [1.3459433, -0.2556075, -0.0511118],
    [-0.5445989, 1.5081673, 0.0205351],
    [0.0, 0.0, 1.2118128],
];
const WHITE: [f64; 3] = [0.96422, 1.0, 0.82521];

fn multiply(matrix: [[f64; 3]; 3], value: [f64; 3]) -> [f64; 3] {
    [
        matrix[0][0] * value[0] + matrix[0][1] * value[1] + matrix[0][2] * value[2],
        matrix[1][0] * value[0] + matrix[1][1] * value[1] + matrix[1][2] * value[2],
        matrix[2][0] * value[0] + matrix[2][1] * value[1] + matrix[2][2] * value[2],
    ]
}

pub(super) fn work_to_lab(work: [f64; 3]) -> [f64; 3] {
    let xyz = multiply(PRO, work);
    let epsilon = (6.0 / 29.0_f64).powi(3);
    let f = |value: f64| -> f64 {
        if value > epsilon {
            value.cbrt()
        } else {
            value / (3.0 * (6.0 / 29.0_f64).powi(2)) + 4.0 / 29.0
        }
    };
    let fx = f(xyz[0] / WHITE[0]);
    let fy = f(xyz[1] / WHITE[1]);
    let fz = f(xyz[2] / WHITE[2]);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

pub(super) fn lab_to_work(lab: [f64; 3]) -> [f64; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let delta = 6.0 / 29.0;
    let invert = |value: f64| -> f64 {
        if value > delta {
            value * value * value
        } else {
            3.0 * delta * delta * (value - 4.0 / 29.0)
        }
    };
    multiply(
        PRO_INV,
        [
            WHITE[0] * invert(fx),
            WHITE[1] * invert(fy),
            WHITE[2] * invert(fz),
        ],
    )
}

fn neutral_curve(value: f32) -> f64 {
    let value = f64::from(value.clamp(0.0, 1.0));
    if value <= 0.0 {
        return 0.0;
    }
    for window in NEUTRAL_CURVE.windows(2) {
        let (x0, y0) = window[0];
        let (x1, y1) = window[1];
        if value <= x1 {
            let fraction = (value - x0) / (x1 - x0);
            return y0 + fraction * (y1 - y0);
        }
    }
    1.0
}

fn features(l: f64, a: f64, b: f64, out: &mut [f64; COEFF_COUNT]) {
    let mut index = 0usize;
    let mut li = 1.0;
    for i in 0..=DEGREE {
        let mut aj = 1.0;
        for j in 0..=(DEGREE - i) {
            let mut bk = 1.0;
            for k in 0..=(DEGREE - i - j) {
                if j != 0 || k != 0 {
                    out[index] = li * aj * bk;
                    index += 1;
                }
                bk *= b;
            }
            aj *= a;
        }
        li *= l;
    }
}

fn eval_poly(coefficients: &[f64; COEFF_COUNT], f: &[f64; COEFF_COUNT]) -> f64 {
    coefficients
        .iter()
        .zip(f.iter())
        .map(|(coefficient, feature)| coefficient * feature)
        .sum()
}

fn neutral_lab_lightness(input: f64) -> f64 {
    let l = (input - 50.0) / 50.0;
    let mut power = 1.0;
    let mut sum = 0.0;
    for coefficient in NEUTRAL_COEFFS {
        sum += coefficient * power;
        power *= l;
    }
    sum
}

/// Applies the calibrated embedded-profile color rendering used by the
/// reference LinearRaw DNG path in place on a working ProPhoto linear image.
pub fn apply_reference_dng_profile(image: &mut LinearImage) {
    for pixel in &mut image.pixels {
        let spread =
            (pixel[0].max(pixel[1]).max(pixel[2]) - pixel[0].min(pixel[1]).min(pixel[2])).abs();
        if spread < 1.0e-6 {
            let mapped = neutral_curve(pixel[1]) as f32;
            *pixel = [mapped, mapped, mapped];
            continue;
        }
        let work = [
            f64::from(pixel[0]),
            f64::from(pixel[1]),
            f64::from(pixel[2]),
        ];
        let lab = work_to_lab(work);
        let l = (lab[0] - 50.0) / 50.0;
        let a = lab[1] / 100.0;
        let b = lab[2] / 100.0;
        let mut f = [0.0f64; COEFF_COUNT];
        features(l, a, b, &mut f);
        let out_lab = [
            neutral_lab_lightness(lab[0]) + eval_poly(&COEFF_L, &f),
            eval_poly(&COEFF_A, &f),
            eval_poly(&COEFF_B, &f),
        ];
        let out = lab_to_work(out_lab);
        *pixel = [
            out[0].clamp(0.0, 1.0) as f32,
            out[1].clamp(0.0, 1.0) as f32,
            out[2].clamp(0.0, 1.0) as f32,
        ];
    }
}

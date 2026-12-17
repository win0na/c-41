//! Calibrated reference DNG rendering profile.
//!
//! The synthetic LinearRaw DNG probes are rendered through Lightroom's
//! embedded camera profile path, which applies a tone/color rendering absent
//! from the untagged TIFF path. These compact fitted coefficients reproduce
//! the calibrated pointwise transform in working ProPhoto linear RGB.

#![allow(clippy::excessive_precision)]

use crate::frame::LinearImage;

const DEGREE: usize = 5;
const COEFF_COUNT: usize = 50;

const NEUTRAL_COEFFS: [f64; 6] = [
    68.21033456164118,
    65.38741793412174,
    -39.20348092847785,
    -6.7713928268081744,
    21.01430560704279,
    -8.601447458105717,
];

const COEFF_L: [f64; COEFF_COUNT] = [
    14.099017896248267,
    32.95169398302943,
    -175.55931371740485,
    -210.50300130439723,
    79.45669374598879,
    -25.17384757074713,
    -20.702853784830268,
    125.77351931770667,
    107.0708212866324,
    210.83775748111725,
    -5.586199072999243,
    40.62753380602467,
    -352.770644933779,
    35.45815617208764,
    187.54521451183228,
    -107.98986311339758,
    117.03763734856443,
    -177.43548066620178,
    62.907276427563204,
    58.2886200842879,
    -66.19826342258324,
    227.59321374524143,
    779.5135197485412,
    379.33311840064476,
    1.301599476258604,
    83.18598623189246,
    -680.6835040895633,
    -149.16153779609996,
    277.2622654922275,
    -186.5811418472329,
    970.865438605456,
    -885.3675077621837,
    123.47635952905205,
    236.6486933817267,
    55.76194940753362,
    -1087.9237585117878,
    -978.0422105483226,
    364.7855188988326,
    -186.01770149061304,
    438.4460950650845,
    -1152.7810423987225,
    -805.8463855045661,
    543.2760060008563,
    232.46974312047962,
    899.1447637177346,
    -733.2198598509721,
    -169.66619973414447,
    1182.2539173601785,
    -174.8376042446278,
    654.8108331639139,
];

const COEFF_A: [f64; COEFF_COUNT] = [
    25.989105027858233,
    66.11791574796861,
    -262.9257681668831,
    -436.6491441651698,
    -89.22403970412559,
    69.02421710844311,
    -38.101212459729936,
    167.30483392669385,
    486.3329387381821,
    138.712203785733,
    -64.32173421055514,
    -29.52862606359455,
    -351.70554815431433,
    -109.37210533930886,
    461.4700726627549,
    257.58676965924406,
    209.92012783955408,
    -88.04705656244622,
    -257.84142003973454,
    -256.61476311804086,
    -157.66290211443186,
    292.593692167531,
    1886.7248753411322,
    1335.0642624793572,
    -149.67872863017107,
    117.3580519530743,
    -1308.6742959522323,
    -386.7242643625358,
    798.6128349146604,
    621.6475780041546,
    1011.0278525062323,
    -1171.7279495271418,
    -1397.8673837426632,
    -306.5441274596627,
    113.92746056507343,
    -2497.9648684436206,
    -2816.5315997558496,
    894.2939811055658,
    705.416497492333,
    689.0916933755666,
    -2086.2961134554735,
    -2481.7201163417376,
    734.549802043751,
    792.9337809923666,
    2422.384040955026,
    -1691.7374665026712,
    -1178.480462374464,
    2349.31608191806,
    -671.767794772695,
    1480.8814477609808,
];

const COEFF_B: [f64; COEFF_COUNT] = [
    98.59748770358745,
    15.239862985710964,
    264.10088696132937,
    170.58662591956912,
    -114.37624159129294,
    21.795018669790757,
    37.941065615126405,
    139.39132090112082,
    -502.3534321422937,
    32.481609962498574,
    59.093066260066664,
    52.28524114815542,
    -226.69845490217207,
    375.31672016131984,
    -327.02405157056677,
    -273.8859087262569,
    -40.25595784033942,
    127.14322106148686,
    191.38026182155573,
    156.49008756192825,
    -15.785161800074913,
    -300.53037430214755,
    -1424.056535106278,
    -231.40155631025834,
    41.36561100652166,
    -83.07163534473489,
    665.1635649998731,
    413.2983423170656,
    -620.9796595333942,
    -79.89897832556991,
    -314.5574946083758,
    870.6512071908244,
    626.9766351666452,
    -115.40214746361067,
    134.38218040234207,
    2243.953787882041,
    1436.596446186864,
    -519.0447909805412,
    -604.4687369198845,
    -439.64577219444675,
    1061.8739080466185,
    594.6660573462091,
    -795.0283154519851,
    -1170.3459693555008,
    -1957.1471357053347,
    682.7533336694203,
    654.1625041321396,
    -1024.8200756033978,
    922.2402526349251,
    -485.0815065864574,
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

const NEUTRAL_X: [f64; 52] = [
    0.0,
    1.5259021896696422e-05,
    3.0518043793392844e-05,
    4.5777065690089265e-05,
    6.1036087586785687e-05,
    7.6295109483482109e-05,
    9.1554131380178531e-05,
    0.00012207217517357137,
    0.00015259021896696422,
    0.00018310826276035706,
    0.00024414435034714275,
    0.00030518043793392844,
    0.00036621652552071412,
    0.00042725261310749981,
    0.0004882887006942855,
    0.00061036087586785687,
    0.00073243305104142824,
    0.00085450522621499962,
    0.00097657740138857099,
    0.0012207217517357137,
    0.0014648661020828565,
    0.001953154802777142,
    0.0024414435034714275,
    0.002929732204165713,
    0.003906309605554284,
    0.005859464408331426,
    0.0078126192111085679,
    0.011718928816662852,
    0.015625238422217136,
    0.023437857633325704,
    0.031250476844434272,
    0.03906309605554284,
    0.046875715266651408,
    0.062500953688868544,
    0.066407263294422827,
    0.070313572899977111,
    0.078126192111085679,
    0.093751430533302815,
    0.10156404974441138,
    0.10937666895551995,
    0.11718928816662852,
    0.12500190737773709,
    0.14062714579995422,
    0.15625238422217136,
    0.18750286106660563,
    0.2187533379110399,
    0.25000381475547417,
    0.31250476844434272,
    0.37500572213321126,
    0.50000762951094835,
    0.75001144426642252,
    1.0,
];
const NEUTRAL_Y: [f64; 52] = [
    0.0,
    3.8147554741741054e-06,
    8.850232700083923e-06,
    1.3122758831158922e-05,
    1.739528496223392e-05,
    2.166781109330892e-05,
    2.4109254596780347e-05,
    3.692683299000534e-05,
    4.5777065690089265e-05,
    5.462729839017319e-05,
    6.988632028686962e-05,
    0.00010040436408026246,
    0.0001309224078736553,
    0.00016144045166704814,
    0.00019836728465705348,
    0.0002702372777904936,
    0.0003433279926756695,
    0.0004119935912108034,
    0.000503547722590982,
    0.0006433374109322317,
    0.0008122317390077672,
    0.001157497871281095,
    0.0015121928552209276,
    0.0018688984721495856,
    0.0025602266991718438,
    0.003908671409582492,
    0.005356411683774789,
    0.00879399429208475,
    0.013056343324846554,
    0.0237611973462963,
    0.03190014006091572,
    0.04615052169109128,
    0.06138638048055058,
    0.09899392936322171,
    0.10766363204294205,
    0.11648651626048574,
    0.12933023679510885,
    0.1684323041756991,
    0.190020311407825,
    0.21185654080816285,
    0.23372577789882196,
    0.2514984887606395,
    0.2901182376156707,
    0.3270999575635931,
    0.3958400413408208,
    0.45846135522311127,
    0.5166794988929148,
    0.607640062612479,
    0.6845416493200607,
    0.8036127381066255,
    0.9357491977176554,
    1.0,
];
const NEUTRAL_SLOPES: [f64; 52] = [
    0.21000000000000005,
    0.2844827586206896,
    0.3029508196721311,
    0.28,
    0.28,
    0.20363636363636367,
    0.2207299270072993,
    0.34309859154929584,
    0.29000000000000004,
    0.27074688796680507,
    0.3333333333333335,
    0.49999999999999983,
    0.49999999999999983,
    0.5475113122171946,
    0.597668375670007,
    0.5937078947368423,
    0.5800592034445641,
    0.6428571428571429,
    0.6592095825496116,
    0.6265552538859969,
    0.6985039883299315,
    0.716619188124646,
    0.7284572807038164,
    0.7202960356440233,
    0.7000158424090679,
    0.7149097673637721,
    0.7970990075269397,
    0.9742684033068824,
    1.199740113784736,
    1.183623743655815,
    1.3261322521336494,
    1.884982705936104,
    2.1297653141765505,
    2.2907686901052404,
    2.238845260859958,
    1.936787537683641,
    1.9397298913711167,
    2.6409328840916113,
    2.7790179303784908,
    2.797105578910535,
    2.5099534088436113,
    2.358309316531183,
    2.4180744062243593,
    2.289473802522961,
    2.097190197451926,
    1.930834761864178,
    1.6567269383842098,
    1.3334569918745347,
    1.0892015526259848,
    0.7021872113406765,
    0.34584983652264595,
    0.24586017229276805,
];

/// Calibrated embedded-profile baseline neutral response for normalized raw.
pub(super) fn reference_neutral_curve(value: f64) -> f64 {
    let x = value.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let mut low = 0usize;
    let mut high = NEUTRAL_X.len() - 1;
    while high - low > 1 {
        let mid = (low + high) / 2;
        if NEUTRAL_X[mid] <= x {
            low = mid;
        } else {
            high = mid;
        }
    }
    pchip_segment(low, x)
}

fn pchip_segment(index: usize, x: f64) -> f64 {
    let x0 = NEUTRAL_X[index];
    let x1 = NEUTRAL_X[index + 1];
    let h = x1 - x0;
    let t = (x - x0) / h;
    let t2 = t * t;
    let t3 = t2 * t;
    (2.0 * t3 - 3.0 * t2 + 1.0) * NEUTRAL_Y[index]
        + (t3 - 2.0 * t2 + t) * h * NEUTRAL_SLOPES[index]
        + (-2.0 * t3 + 3.0 * t2) * NEUTRAL_Y[index + 1]
        + (t3 - t2) * h * NEUTRAL_SLOPES[index + 1]
}

/// Inverts the baseline neutral response back to normalized raw coordinates.
pub(super) fn reference_neutral_inverse(value: f64) -> f64 {
    let y = value.clamp(0.0, 1.0);
    if y <= 0.0 {
        return 0.0;
    }
    if y >= 1.0 {
        return 1.0;
    }
    let mut low = 0usize;
    let mut high = NEUTRAL_Y.len() - 1;
    while high - low > 1 {
        let mid = (low + high) / 2;
        if NEUTRAL_Y[mid] <= y {
            low = mid;
        } else {
            high = mid;
        }
    }
    let mut x0 = NEUTRAL_X[low];
    let mut x1 = NEUTRAL_X[high];
    for _ in 0..32 {
        let mid = 0.5 * (x0 + x1);
        if pchip_segment(low, mid) < y {
            x0 = mid;
        } else {
            x1 = mid;
        }
    }
    0.5 * (x0 + x1)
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

const ENDPOINT_CENTER: [f64; 2] = [54.289_774_331_661_18, 80.812_493_880_493_83];
const ENDPOINT_B: [f64; 5] = [46.0, 52.0, 58.0, 64.0, 69.0];
const ENDPOINT_COEFFICIENTS: [[f64; 5]; 3] = [
    [
        -0.001_777_001_685_446_298_7,
        8.369_621_079_503_902e-05,
        9.437_695_546_966_251e-05,
        0.005_287_622_097_759_594,
        -0.006_330_885_114_094_82,
    ],
    [
        0.013_396_708_099_819_415,
        0.018_357_363_905_778_06,
        0.021_570_495_324_338_08,
        0.019_098_040_880_038_48,
        -0.002_741_538_200_101_004,
    ],
    [
        -0.000_424_044_128_707_950_16,
        0.002_270_186_634_883_501_2,
        0.003_096_992_279_675_545,
        0.001_872_771_857_925_579_8,
        -0.000_384_853_956_400_836_6,
    ],
];

const NEAR_NEUTRAL_LAB_WIDTH: f64 = 6.0;
const NEAR_NEUTRAL_BIAS: f64 = 0.000_35;

fn chromatic_near_neutral_correction(lab: &[f64; 3], work: &[f64; 3], out: &mut [f64; 3]) {
    let chroma_squared = lab[1] * lab[1] + lab[2] * lab[2];
    let weight = (-(chroma_squared / (NEAR_NEUTRAL_LAB_WIDTH * NEAR_NEUTRAL_LAB_WIDTH))).exp();
    if weight <= 1.0e-12 {
        return;
    }
    for channel in 0..3 {
        let target = reference_neutral_curve(work[channel]) + NEAR_NEUTRAL_BIAS;
        out[channel] += weight * (target - out[channel]);
    }
}

fn chromatic_endpoint_correction(lab: &[f64; 3]) -> [f64; 3] {
    let dl = (lab[0] - ENDPOINT_CENTER[0]) / 5.0;
    let da = (lab[1] - ENDPOINT_CENTER[1]) / 5.0;
    let base = dl * dl + da * da;
    let mut correction = [0.0; 3];
    for (index, center) in ENDPOINT_B.iter().enumerate() {
        let db = (lab[2] - center) / 4.0;
        let weight = (-(base + db * db)).exp();
        for channel in 0..3 {
            correction[channel] += ENDPOINT_COEFFICIENTS[channel][index] * weight;
        }
    }
    correction
}

/// Applies the calibrated embedded-profile color rendering used by the
/// reference LinearRaw DNG path in place on a working ProPhoto linear image.
pub fn apply_reference_dng_profile(image: &mut LinearImage) {
    apply_reference_dng_profile_inner(image, true);
}

/// Applies the profile response used when tone or color adjustments are active.
///
/// The calibrated adjustment models are anchored to the unblended chromatic
/// profile, so near-neutral profile blending is reserved for the base path.
pub fn apply_reference_dng_profile_adjusted(image: &mut LinearImage) {
    apply_reference_dng_profile_inner(image, false);
}

fn apply_reference_dng_profile_inner(image: &mut LinearImage, near_neutral: bool) {
    for pixel in &mut image.pixels {
        let spread =
            (pixel[0].max(pixel[1]).max(pixel[2]) - pixel[0].min(pixel[1]).min(pixel[2])).abs();
        if spread < 1.0e-6 {
            let mapped = reference_neutral_curve(f64::from(pixel[1])).clamp(0.0, 1.0) as f32;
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
        let mut out = lab_to_work(out_lab);
        let endpoint = chromatic_endpoint_correction(&lab);
        for channel in 0..3 {
            out[channel] += endpoint[channel];
        }
        if near_neutral {
            chromatic_near_neutral_correction(&lab, &work, &mut out);
        }
        *pixel = [
            out[0].clamp(0.0, 1.0) as f32,
            out[1].clamp(0.0, 1.0) as f32,
            out[2].clamp(0.0, 1.0) as f32,
        ];
    }
}

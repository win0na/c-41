//! Display histograms and clipping counts for analysis.

use crate::frame::LinearImage;

/// 256-bin channel and luminance histogram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    pub red: [u32; 256],
    pub green: [u32; 256],
    pub blue: [u32; 256],
    pub luminance: [u32; 256],
    pub total_pixels: u64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
            luminance: [0; 256],
            total_pixels: 0,
        }
    }
}

impl Histogram {
    /// Builds a histogram from scene-referred linear RGB pixels.
    pub fn from_linear_rgb(image: &LinearImage) -> Self {
        let mut histogram = Self {
            total_pixels: image.pixels.len() as u64,
            ..Self::default()
        };
        for pixel in &image.pixels {
            let encoded = [
                srgb_encode(pixel[0]),
                srgb_encode(pixel[1]),
                srgb_encode(pixel[2]),
            ];
            let luminance = 0.2126 * encoded[0] + 0.7152 * encoded[1] + 0.0722 * encoded[2];
            histogram.red[bin(encoded[0])] = histogram.red[bin(encoded[0])].saturating_add(1);
            histogram.green[bin(encoded[1])] = histogram.green[bin(encoded[1])].saturating_add(1);
            histogram.blue[bin(encoded[2])] = histogram.blue[bin(encoded[2])].saturating_add(1);
            histogram.luminance[bin(luminance)] =
                histogram.luminance[bin(luminance)].saturating_add(1);
        }
        histogram
    }

    /// Largest bin count across all channels.
    pub fn max_bin(&self) -> u32 {
        self.red
            .iter()
            .chain(self.green.iter())
            .chain(self.blue.iter())
            .chain(self.luminance.iter())
            .copied()
            .max()
            .unwrap_or(0)
    }
}

/// Channel and pixel clipping counts in scene-referred linear values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClippingData {
    pub total_pixels: u64,
    pub shadow_pixels: u64,
    pub highlight_pixels: u64,
    pub shadow_channels: [u64; 3],
    pub highlight_channels: [u64; 3],
}

impl ClippingData {
    /// Counts clipping on scene-referred linear RGB pixels.
    ///
    /// A channel clips in shadow at or below zero and in highlight at or above
    /// one. A shadow pixel needs all three channels clipped; a highlight pixel
    /// needs any channel clipped.
    pub fn from_linear_rgb(image: &LinearImage) -> Self {
        let mut data = Self {
            total_pixels: image.pixels.len() as u64,
            ..Self::default()
        };
        for pixel in &image.pixels {
            let mut shadowed = true;
            let mut highlighted = false;
            for (channel, value) in pixel.iter().enumerate() {
                if *value <= 0.0 {
                    data.shadow_channels[channel] += 1;
                } else {
                    shadowed = false;
                }
                if *value >= 1.0 {
                    data.highlight_channels[channel] += 1;
                    highlighted = true;
                }
            }
            if shadowed {
                data.shadow_pixels += 1;
            }
            if highlighted {
                data.highlight_pixels += 1;
            }
        }
        data
    }
}

fn srgb_encode(value: f32) -> f32 {
    let clamped = value.clamp(0.0, 1.0);
    if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

fn bin(value: f32) -> usize {
    (value.clamp(0.0, 1.0) * 255.0).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Metadata;

    #[test]
    fn histogram_and_clipping_count_pixels() {
        let image = LinearImage::new(
            2,
            1,
            vec![[0.0, 0.0, 0.0], [2.0, 0.5, 0.5]],
            Metadata::default(),
        )
        .unwrap();
        let histogram = Histogram::from_linear_rgb(&image);
        assert_eq!(histogram.total_pixels, 2);
        assert_eq!(histogram.red[0], 1);
        assert_eq!(histogram.red[255], 1);
        let clipping = ClippingData::from_linear_rgb(&image);
        assert_eq!(clipping.shadow_pixels, 1);
        assert_eq!(clipping.highlight_pixels, 1);
        assert_eq!(clipping.highlight_channels, [1, 0, 0]);
        assert_eq!(clipping.shadow_channels, [1, 1, 1]);
    }
}

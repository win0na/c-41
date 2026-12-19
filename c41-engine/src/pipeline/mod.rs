//! Stage order, tile scheduling, preview pyramid, cache keys, and analysis data.

pub mod histogram;
pub mod reference_adjustments;
pub mod reference_bw_model;
mod reference_chromatic_profile;
pub mod reference_dng_profile;
pub mod reference_dng_render;
pub mod reference_effects_model;
pub mod reference_grading_model;
pub mod reference_local_detail_model;
pub mod reference_mixer_model;
pub mod reference_sharpening_noise_model;
mod reference_smooth_tone;
pub use reference_smooth_tone::apply_reference_smooth_tone_correction;
pub mod reference_tone_model;
pub mod reference_transfer;
pub mod reference_wb_model;
pub mod render;

pub use reference_adjustments::apply_reference_vibrance_saturation;
pub use reference_bw_model::apply_reference_black_and_white;
pub use reference_dng_profile::{
    apply_reference_dng_profile, apply_reference_dng_profile_adjusted,
};
pub use reference_effects_model::apply_reference_effects;
pub use reference_grading_model::apply_reference_color_grading;
pub use reference_local_detail_model::apply_reference_local_detail;
pub use reference_mixer_model::apply_reference_color_mixer;
pub use reference_sharpening_noise_model::{
    apply_reference_noise_reduction, apply_reference_sharpening, apply_reference_sharpening_noise,
};
pub use reference_tone_model::apply_reference_tone_model;
pub use reference_transfer::{encode_reference_prophoto, encode_reference_prophoto_channel};
pub use reference_wb_model::apply_reference_white_balance;
pub use render::{
    GLOBAL_DEVELOP_STAGES, InputDomain, RenderError, RenderResult, StageTrace,
    decode_tiff_to_working, encode_encoded_tiff_default, encode_linear_tiff,
    encode_reference_linear_tiff, encode_working_tiff16, frame_to_linear_image,
    linear_image_to_encoded_frame, linear_image_to_reference_encoded_frame, render_cache_key,
    render_global_develop, render_global_develop_with_backend,
};

pub use histogram::{ClippingData, Histogram};

use crate::frame::{ContentHash, HashBuilder, PixelRect, PixelSize, StableHash};
use crate::settings::ProcessVersion;
use std::fmt;

/// Pipeline stages in execution order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    Decode,
    InputProfile,
    FlatField,
    Repair,
    DustCleanup,
    FilmInversion,
    WhiteBalance,
    BaseTone,
    Curves,
    ColorOperations,
    Mixers,
    Detail,
    NoiseReduction,
    Effects,
    Optics,
    LocalAdjustments,
    Geometry,
    Proof,
    Output,
}

impl Stage {
    /// Every stage in execution order.
    pub const ALL: [Self; 19] = [
        Self::Decode,
        Self::InputProfile,
        Self::FlatField,
        Self::Repair,
        Self::DustCleanup,
        Self::FilmInversion,
        Self::WhiteBalance,
        Self::BaseTone,
        Self::Curves,
        Self::ColorOperations,
        Self::Mixers,
        Self::Detail,
        Self::NoiseReduction,
        Self::Effects,
        Self::Optics,
        Self::LocalAdjustments,
        Self::Geometry,
        Self::Proof,
        Self::Output,
    ];

    /// Stable stage name for cache keys and manifests.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Decode => "decode",
            Self::InputProfile => "input-profile",
            Self::FlatField => "flat-field",
            Self::Repair => "repair",
            Self::DustCleanup => "dust-cleanup",
            Self::FilmInversion => "film-inversion",
            Self::WhiteBalance => "white-balance",
            Self::BaseTone => "base-tone",
            Self::Curves => "curves",
            Self::ColorOperations => "color-operations",
            Self::Mixers => "mixers",
            Self::Detail => "detail",
            Self::NoiseReduction => "noise-reduction",
            Self::Effects => "effects",
            Self::Optics => "optics",
            Self::LocalAdjustments => "local-adjustments",
            Self::Geometry => "geometry",
            Self::Proof => "proof",
            Self::Output => "output",
        }
    }

    /// Position in the stage order.
    pub fn ordinal(self) -> u32 {
        self as u32
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl StableHash for Stage {
    fn hash_into(&self, builder: &mut HashBuilder) {
        self.ordinal().hash_into(builder);
    }
}

/// Returns true when each stage appears strictly later than the previous one.
pub fn stages_are_ordered(stages: &[Stage]) -> bool {
    stages.windows(2).all(|pair| pair[0] < pair[1])
}

/// A failure in tile or pyramid planning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineError {
    EmptyImage,
    InvalidTileSize,
    TooManyTiles,
    InvalidLevelCount,
}

impl fmt::Display for PipelineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::InvalidTileSize => formatter.write_str("tile size must be nonzero"),
            Self::TooManyTiles => formatter.write_str("tile count exceeds u32"),
            Self::InvalidLevelCount => formatter.write_str("pyramid needs at least one level"),
        }
    }
}

impl std::error::Error for PipelineError {}

/// One tile task with output and expanded input regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileTask {
    pub index: u32,
    pub output: PixelRect,
    pub input: PixelRect,
}

/// Tiled schedule for a full image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileGrid {
    pub full_size: PixelSize,
    pub tile_size: u32,
    pub halo: u32,
}

impl TileGrid {
    /// Creates a tile grid.
    pub fn new(full_size: PixelSize, tile_size: u32, halo: u32) -> Result<Self, PipelineError> {
        if full_size.is_empty() {
            return Err(PipelineError::EmptyImage);
        }
        if tile_size == 0 {
            return Err(PipelineError::InvalidTileSize);
        }
        let grid = Self {
            full_size,
            tile_size,
            halo,
        };
        let columns = u64::from(full_size.width).div_ceil(u64::from(tile_size));
        let rows = u64::from(full_size.height).div_ceil(u64::from(tile_size));
        if columns.saturating_mul(rows) > u64::from(u32::MAX) {
            return Err(PipelineError::TooManyTiles);
        }
        Ok(grid)
    }

    /// Number of output tiles.
    pub fn tile_count(&self) -> usize {
        let columns = u64::from(self.full_size.width).div_ceil(u64::from(self.tile_size));
        let rows = u64::from(self.full_size.height).div_ceil(u64::from(self.tile_size));
        usize::try_from(columns.saturating_mul(rows)).unwrap_or(0)
    }

    /// Enumerates tiles in row-major order.
    pub fn tiles(&self) -> Vec<TileTask> {
        let mut tasks = Vec::with_capacity(self.tile_count());
        let mut index = 0u32;
        let mut y = 0u32;
        while y < self.full_size.height {
            let height = self.tile_size.min(self.full_size.height - y);
            let mut x = 0u32;
            while x < self.full_size.width {
                let width = self.tile_size.min(self.full_size.width - x);
                let output = PixelRect::new(x, y, width, height);
                let input = output.expand(self.halo, self.full_size);
                tasks.push(TileTask {
                    index,
                    output,
                    input,
                });
                index = index.wrapping_add(1);
                x = x.saturating_add(self.tile_size);
            }
            y = y.saturating_add(self.tile_size);
        }
        tasks
    }
}

/// One level of the source pyramid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PyramidLevel {
    pub level: u32,
    pub size: PixelSize,
}

/// Halving source pyramid for preview tiling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePyramid {
    pub base_size: PixelSize,
    pub levels: Vec<PyramidLevel>,
}

impl SourcePyramid {
    /// Builds levels from full size down to 1x1, capped at `max_levels`.
    pub fn new(base_size: PixelSize, max_levels: u32) -> Result<Self, PipelineError> {
        if base_size.is_empty() {
            return Err(PipelineError::EmptyImage);
        }
        if max_levels == 0 {
            return Err(PipelineError::InvalidLevelCount);
        }
        let mut levels = Vec::new();
        let mut width = base_size.width;
        let mut height = base_size.height;
        for level in 0..max_levels {
            levels.push(PyramidLevel {
                level,
                size: PixelSize::new(width, height),
            });
            if width == 1 && height == 1 {
                break;
            }
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        Ok(Self { base_size, levels })
    }

    /// Picks the smallest level that still covers the requested preview size.
    pub fn select_for_size(&self, requested: PixelSize) -> Option<PyramidLevel> {
        if requested.is_empty() {
            return None;
        }
        self.levels
            .iter()
            .rev()
            .find(|level| {
                level.size.width >= requested.width && level.size.height >= requested.height
            })
            .copied()
    }
}

/// Deterministic key for one cached stage plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey(pub ContentHash);

impl CacheKey {
    /// Raw digest bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0.0
    }
}

/// Inputs that identify one cached stage plane.
pub struct CacheKeyInputs<'a> {
    pub process_version: &'a ProcessVersion,
    pub stage: Stage,
    pub settings_hash: ContentHash,
    pub input_hash: ContentHash,
    pub code_revision: &'a str,
}

/// Builds a cache key that includes process version, stage, settings, input,
/// and code revision.
pub fn stage_cache_key(inputs: &CacheKeyInputs<'_>) -> CacheKey {
    let mut builder = HashBuilder::new("c41-engine.cache-key.v1");
    inputs.process_version.hash_into(&mut builder);
    inputs.stage.hash_into(&mut builder);
    inputs.settings_hash.hash_into(&mut builder);
    inputs.input_hash.hash_into(&mut builder);
    inputs.code_revision.hash_into(&mut builder);
    CacheKey(builder.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_order_is_complete_and_strict() {
        assert_eq!(Stage::ALL.len(), 19);
        assert!(stages_are_ordered(&Stage::ALL));
        assert!(!stages_are_ordered(&[Stage::Curves, Stage::BaseTone]));
        for (index, stage) in Stage::ALL.iter().enumerate() {
            assert_eq!(stage.ordinal() as usize, index);
        }
    }

    #[test]
    fn tiles_cover_every_pixel_once_with_clamped_halos() {
        let grid = TileGrid::new(PixelSize::new(10, 7), 4, 2).unwrap();
        let tasks = grid.tiles();
        assert_eq!(tasks.len(), 6);
        let mut covered = vec![0u32; 10 * 7];
        for task in &tasks {
            let rect = task.output;
            assert!(rect.right() <= 10 && rect.bottom() <= 7);
            assert!(
                task.input.x <= rect.x
                    && task.input.y <= rect.y
                    && task.input.right() >= rect.right()
                    && task.input.bottom() >= rect.bottom()
            );
            for y in rect.y..rect.y + rect.height {
                for x in rect.x..rect.x + rect.width {
                    covered[(y * 10 + x) as usize] += 1;
                }
            }
        }
        assert!(covered.iter().all(|count| *count == 1));
        assert!(TileGrid::new(PixelSize::new(10, 10), 0, 0).is_err());
    }

    #[test]
    fn pyramid_halves_and_selects_covering_level() {
        let pyramid = SourcePyramid::new(PixelSize::new(1000, 600), 16).unwrap();
        assert_eq!(pyramid.levels[0].size, PixelSize::new(1000, 600));
        assert_eq!(pyramid.levels[1].size, PixelSize::new(500, 300));
        assert_eq!(pyramid.levels[2].size, PixelSize::new(250, 150));
        assert_eq!(
            pyramid
                .select_for_size(PixelSize::new(300, 180))
                .unwrap()
                .size,
            PixelSize::new(500, 300)
        );
        assert!(pyramid.select_for_size(PixelSize::new(2000, 100)).is_none());
        assert!(SourcePyramid::new(PixelSize::new(1, 1), 0).is_err());
    }

    #[test]
    fn cache_keys_track_all_inputs() {
        let settings = ContentHash::of_bytes("settings", b"a");
        let input = ContentHash::of_bytes("input", b"b");
        let base = CacheKeyInputs {
            process_version: &ProcessVersion::Pv6,
            stage: Stage::BaseTone,
            settings_hash: settings,
            input_hash: input,
            code_revision: "rev1",
        };
        let first = stage_cache_key(&base);
        assert_eq!(first, stage_cache_key(&base));

        let older = ProcessVersion::Unsupported("11.0".into());
        assert_ne!(
            first,
            stage_cache_key(&CacheKeyInputs {
                process_version: &older,
                ..base
            })
        );
        assert_ne!(
            first,
            stage_cache_key(&CacheKeyInputs {
                stage: Stage::Curves,
                ..base
            })
        );
        assert_ne!(
            first,
            stage_cache_key(&CacheKeyInputs {
                code_revision: "rev2",
                ..base
            })
        );
        assert_ne!(
            first,
            stage_cache_key(&CacheKeyInputs {
                settings_hash: ContentHash::of_bytes("settings", b"c"),
                ..base
            })
        );
        assert_ne!(
            first,
            stage_cache_key(&CacheKeyInputs {
                input_hash: ContentHash::of_bytes("input", b"d"),
                ..base
            })
        );
    }
}

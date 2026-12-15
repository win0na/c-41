# Specification: PV6 rendering reference

- Spec ID: `pv6-reference-lightroom-15.5.1-win64`
- Gate status: `waived` by user direction (`phase0/gate-record.waived.json` SHA-256 `d8b020867285ed03edf534edfc961dc16a8a7286483994460690b36cb227a8ea`); the private candidate record stays unapproved
- Permission reference: `USER-DIRECTED-IGNORE-PERMISSION-RECORD-2026-12-15`
- Counsel rule version: `NOT-COLLECTED-USER-DIRECTED`
- REA version and status report hash: `7.1.0`; `5d0a82d69d65ec068aef70496c65315e071164f9ae8f579d91b5c593647aebb3`
- Reference build and OS: Adobe Lightroom Classic `15.5.1` (`202608131348-cab7eed5`) with internal Camera Raw `18.5.1 [2687]` on Windows 11 `10.0.26300.10251` (host `APC`, AMD Radeon RX 9070 XT driver `32.0.31044.16`, Zako Display Adapter `100.0.18.2`)
- Reference binaries: `Lightroom.exe` SHA-256 `c660ee76afbf5e70aa8b19bbed624c484d02e35815c773f01a9b2c912af1214c`; `CameraRaw.dll` SHA-256 `a5b18e75528ba57d24ed4914a47ec7c399f58721341fe9881efedea4e45e2800`; static-only Photoshop Camera Raw Plug-in `19.0` `Camera Raw.8bi` SHA-256 `717300ffd57feef3f2f435d67840d0892db28c4632ad465b7a981a4b18d655a6`
- Fixture hashes: probe catalog `1f0a6007db152cb4adca75484707a9d872f30a502426eae6592bf4b5bbfe0fea`; build pins `375aeb0e675a1345f4eaa211fd3d1fbe74578c3b08d6c7fe92d4fab9d532c80d` (Lightroom Classic 15.5.1) and `13e7d6bec7a6196946558177414e6a0f757fb0bd2cf280573a555eded7e3e122` (Camera Raw 19.0 static pin); matrix `4b5a0882b16545b2eaca39a8abe4f10753b1e69d99d5ad754fd01133d6a1c7ef`; coverage `4825ae0e87857500e43ed212ee425f2ad8aa33dbcbe79b3c7a1d9db952b6d2aa`; metrics `6b6b34e4e70ac40d0d6c13ef650deee8db4019cbe7e70663a272fee2637b28a7`; static analysis `541ba6674c41ee255073724ef9589a5c48c3fc47efdd11043f51954849f50219`

## Scope

This specification defines the Process Version 6 behavior observed through
Adobe Lightroom Classic 15.5.1 and its internal Camera Raw 18.5.1 renderer on
Windows 11. Process Version 6 is `crs:ProcessVersion="15.4"`. Static REA
analysis of `CameraRaw.dll` 18.5.1 and the installed Camera Raw 19.0 plug-in
provides the process-version table, stage inventory, mixer shader hints, and
control names.

It excludes the original Camera Raw 15.4 runtime, which is not installed on the
reference host, and the Camera Raw 19.0 runtime, which has no Photoshop host.
It also excludes local mask and spot blobs, Point Color swatches, Auto Tone,
soft proof simulation, HDR output, PDF layout, film inversion, and app-owned
interface code. Those cells are recorded as unavailable in the matrix coverage
record with evidence hashes.

## Inputs and domains

The public probe generator emits 15 deterministic probes as matching
16-bit TIFF and linear DNG files. Each file stores little-endian unsigned 16-bit
RGB samples in the linear sRGB D65 domain with values in `[0, 65535]`. The TIFF
files are uncompressed, chunky, and untagged. The DNG files use
`PhotometricInterpretation=LinearRaw` (34892), `DNGVersion=1.4.0.0`,
`BlackLevel=[0, 0, 0]`, `WhiteLevel=[65535, 65535, 65535]`,
`AsShotNeutral=[1, 1, 1]`, `CalibrationIlluminant1=21` (D65), an `ActiveArea`
matching the image, and `ColorMatrix1` holding the CIE XYZ D65 to linear sRGB
matrix. DNG `ColorMatrix1` maps XYZ to camera-native values, so the matrix is
the inverse of the sRGB-to-XYZ transform. The raw IFD sets
`NewSubFileType=0`.

| Probe | Size | Content |
| --- | --- | --- |
| `colorchecker24` | 192x128 | ColorChecker-like 24-patch linear sRGB chart, 6x4 patches of 32x32 px |
| `saturated_primaries` | 192x32 | Six saturated RGB primary and secondary color patches, 32 px each |
| `near_neutrals` | 256x32 | Eight near-neutral gray and subtle-tint patches around mid gray, dark, and bright levels |
| `neutral_ramp` | 2048x16 | Smooth horizontal neutral 16-bit ramp from 0 to 65535 |
| `low_amplitude_ramp` | 2048x16 | Smooth low-amplitude horizontal neutral ramp 32256 to 33280 around mid gray |
| `hue_ramp` | 2048x16 | Smooth horizontal saturated hue ramp through six RGB primaries and secondaries |
| `highlight_shoulder_ramp` | 1024x16 | Horizontal highlight ramp with a decreasing-slope shoulder from 49151 to 65535 |
| `shadow_toe_ramp` | 1024x16 | Horizontal shadow ramp with a toe curve from 0 to 16384 |
| `noise_field` | 128x128 | Deterministic SplitMix64 RGB noise field centered at mid gray with signed 13-bit deviations |
| `fine_lines` | 256x128 | Fine vertical and horizontal line bands at 2, 4, 8, and 16 px periods |
| `checkerboard` | 128x128 | Fine checkerboard quadrants with 1, 2, 4, and 8 px cells |
| `slanted_edge` | 160x128 | High-contrast binary slanted edge with slope dx/dy = 1/32 through (80, 64) |
| `slanted_edge_tone` | 160x128 | Mid-contrast slanted edge with 8192 and 49152 levels for sharpening and clarity |
| `siemens_star` | 192x192 | 32-spoke Siemens star centered at (96.0, 96.0) |
| `geometry_grid` | 256x192 | Geometry, crop, and perspective target grid with grid lines, border, corner markers, and crosshair |

Every reference render starts from an imported copy with
`ProcessVersion="15.4"` unless the row explicitly changes it. Lightroom
reports `"15.4"` as the default process version for imported DNG and TIFF
probes. Lightroom assumes its default rendering for untagged TIFF files and
uses the embedded linear camera profile for the DNG files. The two containers
share raw samples but render differently, so every probe has separate baseline
DNG and TIFF rows.

## Observed behavior

### Process version

Static REA decompilation shows the supported process-version table at VA
`0x182e3cdc0`: six 24-byte entries for `5.0` (`0x05000000`, 2003),
`5.7` (`0x05070000`, 2010), `6.7` (`0x06070000`, 2012), `10.0`
(`0x0a000000`, 2017), `11.0` (`0x0b000000`, 2018), and `15.4`
(`0x0f040000`, 2023). `sub_18119ec30` maps these entries to the 1-based
Process Version numbers 1 through 6. `15.4` is PV6, `11.0` is PV5, and
`10.0` is PV4. `processVersionRequiresControlSet2012` and the preparation
check select the 2012 tone-curve slot when the packed version is strictly
newer than `5.7` (`0x05070000`). `AppendStage_ColorMask` and Range Mask take
the PV4-and-earlier branch when the numeric version is at most 4 and the
PV5-and-later branch when it is at least 5.

`MakeSupportedVersion` clamps a requested version to the table by scanning
down from the newest entry, with a floor of `5.0` and a ceiling of the current
version. Existing public helper names include `autoUpdateProcessVersion`,
`safeToConvertToCurrentProcessVersion`,
`convertProcessVersionSettingsToCurrentVersion`, and
`processVersionIs2012OrNewer`.

Runtime rows record Lightroom behavior for four version strings. Lightroom
stores the requested string in `getDevelopSettings`: `"15.3"`, `"11.0"`, and
`"99.9"` are preserved rather than rewritten. The `15.3` and `11.0` rows produce identical pixels, and both differ from the `15.4` baseline. The `99.9`
row produces pixels identical to the `15.4` baseline. This behavior matches
table clamping: `15.3` snaps down to `11.0`, and `99.9` clamps to `15.4`.
The engine contract still blocks older and unknown process versions before
rendering and requires an explicit conversion.

### Pipeline stages and mixers

The binary exposes 218 unique `cr_stage_*` names and 343 stage classes with
methods. No global serialized stage-order table was found. Per-feature code
shows raw conversion and mask prepasses, color mask before the main pass for
PV4 and earlier and after it for PV5 and later, and output stages for
quantization, output sharpening, grain, vignette, watermark, soft proof, and
gamut warning. Stage names relevant to PV6 include `HSLTuner`, `GrayMixer`,
`LuminanceTuner`, `LocalHue`, `LocalColorToning`, `SplitTone`,
`cr_stage_exposure`, `cr_stage_white_balance_3`,
`cr_stage_tone_map_1a` through `1d`, `cr_stage_curve_tone_map`,
`cr_stage_rgb_curve`, `cr_stage_texture_direct_gf_ycc`,
`cr_stage_local_contrast`, `cr_stage_local_whites_blacks`,
`cr_stage_dehaze`, `cr_stage_denoise`, `cr_stage_sharpen`,
`cr_stage_output_sharpen`, `cr_stage_grain`, `cr_stage_post_crop_vignette`,
`cr_stage_warp`, and `cr_stage_quantize_bit_depth`.

`ColorMixer` appears only as a Lua and settings key (`colorMixer`,
`colorAdjustments`), not as a C++ stage name. `HSLTuner` owns a 240-byte
uniform block with constants `0.9972299`, `0.00138504`, `0.9986150`, `360.0`,
and `1.0`, and samples `hslTable` through a 1D texture (`hslo1DTex`).
`GrayMixer` has a stage 1D LUT and `GrayMixerRed` through `GrayMixerMagenta`
controls. Point Color has table-buffer uniforms and Lua helpers, with no
separate PV6 branch recovered. Generic shader strings show 32-cubed and
64-cubed 3D LUT samplers and a 16x16xN manual linear blend. Dithering appears
only in `CopyTextureToTextureWithDither`; no mixer dithering was found.

### White balance

Setting `WhiteBalance="Custom"` applies `Temperature` and `Tint`, and the
incremental keys `IncrementalTemperature` and `IncrementalTint` apply relative
white-balance shifts. The rows cover 5500 K, 7500 K, tint +30, and an
incremental shift. All four rows change pixels relative to the `15.4`
baseline and remain distinct from one another.

### Tone and curves

`Exposure2012`, `Contrast2012`, `Highlights2012`, `Shadows2012`, `Whites2012`,
and `Blacks2012` apply from the develop table. Parametric tone uses
`ParametricShadows`, `ParametricDarks`, `ParametricLights`,
`ParametricHighlights`, `ParametricShadowSplit`, `ParametricMidtoneSplit`,
and `ParametricHighlightSplit`. `ToneCurvePV2012` and the per-channel
`ToneCurvePV2012Red`, `ToneCurvePV2012Green`, and `ToneCurvePV2012Blue` accept
point-pair arrays. Auto Tone and a separate Levels panel are not exposed by
`applyDevelopSettings`; those cells are recorded as unavailable. Tone rows
cover exposure from -2 to +2 EV, contrast -50 to +50, highlights and shadows
-100 to +100, whites and blacks -50 to +50, parametric tone, and RGB and
per-channel curves.

### Color and mixers

`Vibrance` and `Saturation` apply across the full range. The Color Mixer uses
`HueAdjustment*`, `SaturationAdjustment*`, and `LuminanceAdjustment*` for the
eight bands Red, Orange, Yellow, Green, Aqua, Blue, Purple, and Magenta.
Split toning and three-way grading use `SplitToning*` and `ColorGrade*` keys.
Point Color swatches and generic LUTs are not accepted through
`applyDevelopSettings`; those cells are recorded as unavailable.

Black and white uses `ConvertToGrayscale=true` and the eight `GrayMixer*`
keys. Banding rows cover the 16-bit and 8-bit Color Mixer extremes and the
16-bit B&W Mixer extreme across the smooth hue ramp, plus low-amplitude ramp
banding rows.

### Detail, noise, effects, and optics

`Texture`, `Clarity2012`, `Dehaze`, `Sharpness`, `SharpenRadius`,
`SharpenDetail`, and `SharpenEdgeMasking` apply to the probe rows. Noise
reduction uses `LuminanceSmoothing`, `LuminanceNoiseReductionDetail`,
`LuminanceNoiseReductionContrast`, `ColorNoiseReduction`,
`ColorNoiseReductionDetail`, and `ColorNoiseReductionSmoothness`. Grain uses
`GrainAmount`, `GrainSize`, and `GrainFrequency`, and post-crop vignette uses
the `PostCropVignette*` keys. Manual optics use
`LensManualDistortionAmount`, `VignetteAmount`, `VignetteMidpoint`,
`PerspectiveVertical`, `PerspectiveHorizontal`, `PerspectiveRotate`,
`PerspectiveScale`, `AutoLateralCA`, and `Defringe*`.

Lightroom Classic 15.5.1 has no glow, bloom, or halation controls in the PV6
develop settings. Local mask corrections and healing spots are stored as
opaque blobs and are not exposed through `applyDevelopSettings`. Lens Profile
application for synthetic inputs, soft proof simulation, HDR export, PDF
output, planar TIFF layout, 32-bit float TIFF, and a profile-embed toggle are
not exposed through the scripted SDK path. These cells are recorded as
unavailable in the matrix coverage record.

### Output and export

The export rows verify TIFF 8-bit and 16-bit output in sRGB, Adobe RGB, and
ProPhoto RGB; TIFF compression none and ZIP at 16-bit and none, LZW, and ZIP
at 8-bit; JPEG in sRGB and Adobe RGB; PSD 8-bit and 16-bit; PNG 16-bit sRGB;
DNG preserve; long-edge resize to 64 px; screen output sharpening; and
copyright-only metadata. The correct SDK key is `LR_tiff_compressionMethod`.
The key `LRtiff_compressionMethod` is ignored. Lightroom 15.5.1 ignores the
LZW setting at 16-bit and writes Compression=1 (uncompressed); the 16-bit LZW
cell is recorded as unavailable. Output TIFFs use little-endian byte order,
chunky unsigned samples, and embedded destination ICC profiles. The embedded
profiles identify `ProPhoto RGB`, `Adobe RGB (1998)`, and
`sRGB IEC61966-2.1` as expected.

`### Runtime record

The reference matrix contains 145 rows: 131 exported and 14 unavailable. Every exported row has a manifest, an output hash, and a stored render. Only the following control rows match their matching baseline pixels: `process-version-99-9` and `export-tiff16-metadata-copyright`. The metadata row changes metadata only. Baseline DNG and TIFF pixel data also match each other for the binary probes `checkerboard`, `fine_lines`, `siemens_star`, and `slanted_edge`; the other probes have separate DNG and TIFF baselines.

The process-version rows store the requested version string. The `15.3` and `11.0` rows have identical pixel hashes and differ from the `15.4` baseline with maximum absolute difference 1908 and mean absolute difference 227.13 at 16-bit. The `99.9` row is pixel-identical to the `15.4` baseline.

White balance rows are distinct after supplying both keys for each custom white balance. Relative to the 16-bit ProPhoto RGB ColorChecker baseline, `color-temperature-5500` has max 6582 and mean 2834.53, `color-temperature-7500` has max 5201 and mean 2066.17, `color-tint-plus30` has max 7621 and mean 1887.82, and `color-incremental-wb` has max 1293 and mean 529.98. A preliminary run with only `Temperature` or only `Tint` under `WhiteBalance="Custom"` rendered all three rows identically to the default Custom white balance. All three rows in the final matrix supply both keys.

Detail rows change pixels against their matching baseline. On `slanted_edge_tone`, Texture plus 50 has max 2370 and mean 132.24, Texture minus 50 has max 1985 and mean 108.04, Clarity plus 50 has max 19415 and mean 8778.14, Clarity minus 50 has max 15394 and mean 188.52, Sharpness 60 has max 3821 and mean 35.87, and Sharpness 80 with masking 80 has max 4679 and mean 43.78. Dehaze plus 50 on the ColorChecker has max 17592 and mean 5574.33; Dehaze minus 50 has max 20203 and mean 9367.29. Luminance noise reduction has max 1024 and mean 291.64 on the noise field; color noise reduction has max 677 and mean 72.13.

Export checks show TIFF 8-bit and 16-bit outputs with little-endian byte order, chunky samples, and embedded `ProPhoto RGB`, `Adobe RGB (1998)`, or `sRGB IEC61966-2.1` profiles. TIFF Compression values are 1 for none, 5 for 8-bit LZW, and 8 for ZIP. JPEG carries `ICC_PROFILE` with sRGB or Adobe RGB descriptions, PSD carries ProPhoto or sRGB profile descriptions, and PNG carries an `iCCP` chunk with sRGB. Long-edge resize produces 64x43 from 192x128. The DNG preserve row has an 8-bit preview main IFD and a 16-bit `LinearRaw` SubIFD with Compression=7.

Banding reference statistics at 16-bit: baseline `hue_ramp` DNG has 2047 distinct full-row levels, max adjacent step 1091, and mean step 58.17; the TIFF baseline has 2047 distinct levels, max step 222, and mean step 55.97. The 16-bit Color Mixer extreme has 2047 distinct levels, max step 2870, and mean step 93.02. The 8-bit Color Mixer extreme has 1281 distinct full-row levels, max step 11, and mean step 0.51. The 16-bit B&W Mixer extreme has 752 distinct levels, max step 5438, and mean step 258.60. Baseline `low_amplitude_ramp` DNG has 461 distinct levels, max step 3, mean step 0.28, and is not monotonic non-decreasing; the Color Mixer low-ramp row has max step 4, mean 0.31, and the B&W Mixer low-ramp row has max step 5, mean 0.59.

The matrix also records 14 unavailable cells with evidence hashes: Levels, Point Color, generic LUT, Auto Tone, local masks, heal and clone, soft proof, HDR export, PDF layout, 16-bit LZW TIFF, planar TIFF, 32-bit float TIFF, profile-embed toggle, and glow, bloom, and halation.
`

## Numeric contract

The reference metrics report in the restricted store records per-row
container metadata, probe patch samples, ramp samples, full-row step
statistics, and output changes against the matching baseline. Acceptance
targets for an engine implementation compared against a reference row:

- ColorChecker patch error: CIEDE2000 mean at or below 2.0 and maximum at or
  below 4.0 for global tone and color rows.
- Tone error: mean absolute error at or below 0.10 stops and maximum at or
  below 0.25 stops across the neutral ramp samples.
- Ramp smoothness: compare adjacent-step mean and maximum and distinct level
  counts against the matching reference row. Keep the mean adjacent step within
  0.25 code values of the reference. Keep the maximum adjacent step within two
  code values at 16-bit and within two code values at 8-bit.
- Banding: match the reference hue-ramp step statistics within those step
  limits at 16-bit and 8-bit.
- Gamut and hue shift: mean hue shift at or below 1.0 degree and maximum at or
  below 3.0 degrees; chroma shift at or below 2 percent mean.
- Aligned luminance and chroma differences: mean absolute difference at or
  below 1.5 code values at 16-bit for detail and noise rows, with any edge
  exceptions recorded per row.

## Invariants and failure cases

- `crs:ProcessVersion` selects rendering. PV6 is `15.4`. Older, newer, missing,
  and unknown process versions load metadata, report unsupported, and block
  rendering until an explicit conversion.
- Unknown XMP fields and non-PV6 metadata survive a metadata round trip.
  Adobe local-correction blobs stay opaque and report unsupported.
- A DNG `LinearRaw` IFD requires `NewSubFileType=0`. Camera Raw reports
  `dng_error_unsupported_raw` when the tag is missing.
- DNG `ColorMatrix1` maps XYZ to camera-native values. Inverting the matrix
  distorts color patches and clips channels while leaving neutrals unchanged.
- TIFF compression tag 1 is none, 5 is LZW, and 8 is ZIP in Lightroom
  outputs. Lightroom Classic 15.5.1 ignores the LZW setting for 16-bit TIFF.
- Export conversion clamps to the destination profile and bit depth. Pixel
  data is reproducible for the pinned build, input hash, settings hash, OS,
  GPU, and color settings. Output file metadata records export timestamps.
- Packaged commits contain no Adobe binaries, extracted profiles, model
  weights, or restricted renders. Only hashes, synthetic probes, specs, and
  approved fixtures enter the repository.

## Approved fixtures

The synthetic probe catalog and build pins are public artifacts regenerated by
`reference/harness/probes.py` and recorded by SHA-256. Restricted outputs and
per-row manifests live under `~/.local/share/c41-reference-store` with
owner-only permissions. The private waived gate record records the user's
direction to ignore the permission record; the candidate gate record remains
unapproved. Fixture manifest IDs use `synthetic-probe/<probe>/<dng|tiff>` and
the probe catalog hashes identify exact bytes.

## Implementation tests

The public harness tests cover strict JSON, schema validation, restricted
store path safety, gate and waiver validation, probe generation, matrix
execution under fake drivers, Lightroom Lua serialization, and reference
metrics parsing. Implementation lanes consume this specification, the build
pins, the probe catalog hashes, and the row tolerances; they do not open the
restricted store or Adobe installations.

Run the public harness tests:

```sh
python3 -m unittest discover -s reference/harness/tests -t reference/harness
```

Regenerate the public probes and verify their catalog hash:

```sh
python3 reference/harness/c41ref.py generate-probes --output build/reference-probes
sha256sum build/reference-probes/probe-catalog.json
```

Regenerate the PV6 reference matrix in the restricted store:

```sh
python3 reference/harness/pv6_matrix.py --catalog build/reference-probes/probe-catalog.json --output ~/.local/share/c41-reference-store/matrices/pv6-lightroom-15.5.1.json --evidence-dir ~/.local/share/c41-reference-store/evidence/pv6
```

Run the matrix against the pinned Lightroom Classic build with the waived
gate record and the saved REA snapshot, then summarize the stored outputs:

```sh
python3 reference/harness/c41ref.py matrix-run --matrix ~/.local/share/c41-reference-store/matrices/pv6-lightroom-15.5.1.json --gate ~/.local/share/c41-reference-store/phase0/gate-record.waived.json --snapshot ~/.local/share/c41-reference-store/rea-status/5d0a82d69d65ec068aef70496c65315e071164f9ae8f579d91b5c593647aebb3.json --command python3 reference/harness/lightroom_driver.py --input '<input>' --settings '<settings>' --output '<output>' --row-id '<row_id>' --build-id '<build_id>' --cell '<cell>'
python3 reference/harness/reference_metrics.py --store ~/.local/share/c41-reference-store --build-id lightroom-classic-15.5.1-win64 --catalog build/reference-probes/probe-catalog.json --output ~/.local/share/c41-reference-store/reference-metrics/lightroom-classic-15.5.1-win64/metrics.json
```

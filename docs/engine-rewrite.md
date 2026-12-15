# Engine rewrite plan

[PLANNED] This plan replaces the vendored LightCraft engine in C-41 with a
self-contained, pure-Rust, cross-platform engine. The new engine renders Adobe
Camera Raw Process Version 6 (PV6) semantics and C-41's film pipeline. The app,
the SwiftUI interface, and the C41Engine module stay in Swift. Implementation
starts after this plan is approved.

## Decisions

| Topic | Decision |
| --- | --- |
| Target crate | One crate named `c41-engine` during the parallel phase. At cutover it moves to `engine/` after the LightCraft submodule is removed. |
| Dependencies | No LightCraft crates, no LightCraft submodule, and no C, C++, Objective-C, or Swift code in the engine. Use pure-Rust crates with MIT, Apache-2.0, or BSD licenses and Apple platform code only outside the engine. GPL, LGPL, AGPL, and non-commercial code stay out. |
| Language | The engine is pure Rust on Linux and Apple targets. The crate forbids `unsafe` unless a later approved change names an isolated module and safety case. |
| Platforms | Linux runs the full Rust test suite. iOS builds through UniFFI and simulator CI. macOS builds and tests the Rust crate as the bridge for Apple tooling. Engine source has no platform-specific imaging path. |
| Engine boundary | The engine owns byte decoding, TIFF, color and ICC, film inversion, develop math, masks and local math, repair math, classical dust and scratch detection, grain, proofing, settings types, the XMP codec, export encoding, and the portable backend trait. |
| App boundary | Swift owns file IO, the catalog, sidecar file writes, history and snapshot storage, SwiftUI, contact sheet and PDF layout, Core ML or other model inference, the Metal backend implementation, and Metal presentation. |
| Settings and XMP | The engine owns the typed settings model and the bidirectional `crs:` XMP codec, including preservation of unknown fields. Swift passes XMP bytes to and from the engine and writes files. |
| Process versions | The engine renders only `crs:ProcessVersion="15.4"` (PV6). It reads, preserves, and reports older or unknown process versions as unsupported. Conversion to PV6 is explicit and never silent. |
| Inputs at cutover | The cutover gate accepts 16-bit RGB and grayscale TIFF. It covers all TIFF 6.0 and BigTIFF features: byte orders, strip and tile layouts, chunky and planar samples, all TIFF 6.0 compressions, signed and unsigned integers, IEEE floating point, multiple pages, orientation, and embedded ICC, EXIF, and XMP. PNG and JPEG are test fixtures only. DNG, camera raw, Apple ProRAW, HEIF, and AVIF decoding are outside this plan until a later scope decision. |
| Outputs | The engine encodes the roadmap exports and proofing targets, including TIFF, JPEG, PSD, HDR output, and ICC-tagged exports. Swift lays out contact sheets and print-ready PDF pages from proofed engine output. |
| Completion bar | Every must, should, and nice engine requirement in `docs/roadmap.md` is in scope. The plan maps each requirement ID to an owner, phase, and gate. |
| Cutover gate | A new suite gates cutover. The old LightCraft parity harness stops being a gate. Cutover requires the new requirement, PV6 reference, banding, corruption, performance, and app integration suites. |
| Backend | The engine defines a portable compute backend trait and a Rust CPU reference backend. The iOS app implements the Metal backend and any Metal presentation or acceleration. No Metal, Objective-C, or Apple framework code sits in the engine crate. |
| Clean room | A strong wall separates the reference and specification role from the implementation role. A written Adobe permission and counsel-approved rules cover reference work. Implementation roles never read Adobe binaries, installations, profiles, model weights, or extracted assets. |
| REA workflow | All reverse-engineering and clean-room implementation work runs through REA 7.1.0: the `rea` CLI, its MCP server, and the bundled `reverse-engineer-anything` skill. The anix configuration installs and checks the pinned packages. `anix rea status --json` must pass before a reference or implementation session starts. No lane uses analysis tools outside the REA workflow. |
| Reference target | Camera Raw 15.4 establishes the original PV6 behavior. The current Camera Raw 19.x line is the shipping compatibility target. Pin exact builds, operating system, GPU, color settings, and license environment in every reference manifest. |
| Plan status | This file is committed as the approval artifact. No engine code, FFI change, Swift change, dependency, or submodule change starts before approval. |

## Architecture

### Crate layout

The engine is one crate at `c41-engine/` with internal modules. Cargo unit tests
and integration tests live with the crate. The existing `C41-ffi` crate keeps the
UniFFI boundary outside the engine crate.

```text
c41-engine/
  Cargo.toml
  src/
    lib.rs
    frame.rs
    settings/
    xmp/
    tiff/
    color/
    film/
    pipeline/
    tone/
    color_ops/
    detail/
    effects/
    masks/
    local/
    heal/
    dust/
    geometry/
    proof/
    encode/
    backend/
    job.rs
  tests/
    fixtures/
```

| Module | Responsibility |
| --- | --- |
| `frame.rs` | Image and tile buffers, sample formats, planes, metadata, normalized coordinates, hashing, and memory limits. |
| `settings/` | Typed settings schema, control ranges and defaults, process-version rules, film settings, masks, spots, geometry, proof, and export settings. Every setting validates before a job runs. |
| `xmp/` | Pure-Rust XML and RDF handling for XMP bytes. Maps `crs:` PV6 fields to and from typed settings. Preserves unknown fields and packets. Maps C-41 film extensions in the `https://c-41.dev/ns/1.0/` namespace. |
| `tiff/` | Full TIFF 6.0 and BigTIFF reader and writer. Handles both byte orders, strips, tiles, planar and chunky data, integer and float samples, multipage selection, orientation, all TIFF 6.0 compression codes, and metadata tags. |
| `color/` | Working space conversions, linear ProPhoto RGB with D50 white, ICC v2 and v4 parser, TRC and matrix and LUT evaluation, rendering intents, black point compensation, gamut checks, and scanner or camera profile application. |
| `film/` | Border sampling, film base and fog measurement, density conversion, orange mask handling, neutral picking, color negative and black-and-white negative inversion, positive scans, presets, and exact and table conversion paths. |
| `pipeline/` | Stage graph, stage order, tile scheduling, source pyramid, cache keys, cancellation, histograms, clipping data, and the public render plan. |
| `tone/` | Exposure, contrast, highlights, shadows, whites, blacks, local tone, parametric and point curves, levels, auto tone, and clipping calculations. |
| `color_ops/` | White balance, vibrance and saturation, Color Mixer with PV6 interpolation and banding controls, B&W Mixer, Point Color, color grading, split toning, LUT application, and hue-preserving operations. |
| `detail/` | Texture, clarity, dehaze, sharpening with masking and threshold, capture and output sharpening, luminance and chroma noise reduction, and defringe or chromatic aberration controls. |
| `effects/` | Grain add or preserve, glow, bloom, halation, and vignette. |
| `masks/` | Brush, linear, radial, luminosity, range, AI-mask coverage import, intersect and subtract algebra, feathering, and mask compositing. |
| `local/` | Local exposure, tone, color, detail, noise, moire, and dodge and burn application. |
| `heal/` | Deterministic heal, clone, and patch repair from reviewed spots and masks. |
| `dust/` | Classical dust and scratch detection fallback, optional infrared-channel cleanup, and model suggestion import. No trained model ships in the crate. |
| `geometry/` | Crop, straighten, rotate, flip, perspective and keystone transforms, resize and resample, and coordinate mapping between preview and export. |
| `proof/` | Soft proof through ICC output profiles, rendering intent, paper and ink simulation data, gamut warnings, and proof copies. |
| `encode/` | TIFF, JPEG, PSD, and HDR output encoding, embedded profiles, bit depth conversion, dithering, resizing, output sharpening order, and metadata payloads. |
| `backend/` | Portable pass and tile descriptor, buffer contract, resource limits, CPU reference backend, and catchable backend error type. |
| `job.rs` | Immutable render request, stage plan, progress and cancellation contract, and deterministic output fingerprint. |

The crate has no upward dependency on `C41-ffi`, Swift, Core ML, or Metal. The
FFI crate translates values and calls the engine. It does not own image math.

### Dependency register

No crate enters `c41-engine` until this table lists it, CI checks its license
and source provenance, and the change records why the dependency is needed.
Every entry is pure Rust with MIT, Apache-2.0, BSD, or Zlib-compatible terms.
Entries that wrap C libraries, compile native code, or call Apple SDKs are
rejected. Apple framework bindings stay in Swift and the FFI layer.

| Dependency | Purpose | License target | Status |
| --- | --- | --- | --- |
| Rust standard library | Core types, threads, formatting, and math | MIT or Apache-2.0 | Allowed |
| `rayon` | Tile worker pool with deterministic reduction boundaries | MIT or Apache-2.0 | Proposed, audit before use |
| `flate2` with `miniz_oxide` Rust backend | TIFF Deflate compression and decompression | MIT or Apache-2.0 | Allowed: flate2 1.1 with `rust_backend`, audited pure Rust |
| `weezl` | TIFF LZW encoding and decoding | MIT or Apache-2.0 | Allowed: weezl 0.2.1, audited pure Rust |
| `fax` | TIFF CCITT Group 3 and Group 4 decoding and encoding | MIT | Allowed: fax 0.3.0, audited pure Rust |
| `roxmltree` | Read-only XMP XML parsing before the engine's preserving writer | MIT or Apache-2.0 | Proposed, audit before use |
| `sha2` | Content hashes for cache keys and manifests | MIT or Apache-2.0 | Allowed: sha2 0.10.9, audited with its MIT or Apache-2.0 RustCrypto dependencies |
| `zune-jpeg` | JPEG payload decoding for JPEG-in-TIFF probes | MIT or Apache-2.0 | Allowed: zune-jpeg 0.5.15, audited pure Rust |
| `jpeg-encoder` | JPEG output encoding if the owned encoder does not meet gates | MIT or Apache-2.0 | Proposed, audit before use |
| `png` | PNG fixture decoding in tests only | MIT or Apache-2.0 | Proposed, dev-only |

The engine writes its own TIFF container, ICC parser and transforms, curves,
color operations, masks, repair, geometry, proofing, PSD container, and film
math. A crate that implements imaging or develop algorithms does not enter the
register.

### Processing model

The working frame is scene-referred linear RGB in ProPhoto RGB primaries with
D50 white. Pixels stay in `f32` with negative values and values above one kept
until an output stage asks for a bound. Curve tables and LUT construction use
`f64`, then quantize to declared table precision. Each stage states its input
domain, range behavior, and rounding rule.

A render follows this order unless the reference specification records a
different dependency order for one stage:

1. Decode bytes and apply the input ICC profile to the working space.
2. Apply flat-field or scanner input correction when a scan profile requests it.
3. Measure and invert a negative scan in scene-referred linear light.
4. Apply white balance and input or camera profile transforms.
5. Run the PV6 base tone map, curves, color operations, and PV6 mixers.
6. Run detail, noise, effects, and optics operations.
7. Apply masks and local adjustments in normalized image coordinates.
8. Apply geometry and resampling.
9. Apply soft proof, output profile conversion, dithering, and encoding.

Stage fusion can change execution cost. It cannot change the declared stage
order or visible result. Every cached plane includes the process version, stage
parameters, input hash, and code revision in its key.

Previews use a tiled source pyramid. A preview request names a resolution and
viewport. The engine returns tiles or a display buffer without requiring a
full-resolution CPU copy. Exports run at source resolution or the requested
resize. The iOS app presents engine output through Metal. The engine itself
stays portable and CPU-first.

### Portable backend trait

The engine exposes a portable pass contract for alternate compute backends. A
pass names its stage, input and output buffers, tile rectangle, pixel format,
parameters, and bounds. The trait supports capability queries, asynchronous
submission, completion, cancellation, and deterministic error reporting.

The Rust CPU backend implements every pass and remains the reference for tests
and for fallback. The iOS app implements the Metal backend through the UniFFI
callback surface and presents frames through Metal. `C41Engine` owns that Swift
adapter. The engine falls back to CPU for a stage or tile when the backend
reports no implementation. Backend agreement tests compare output against the
CPU backend under stated tolerances. Correctness runs in simulator CI. Device
frame-time and thermal evidence stays a manual follow-up as agreed.

## PV6 and XMP contract

PV6 arrived in Camera Raw 15.4 and Lightroom Classic 12.4 in June 2023. Adobe's
published change for PV6 is reduced banding in Color Mixer and B&W Mixer
adjustments. PV5 changed low-light and high-ISO shadow rendering and Dehaze.
PV3 or PV2012 introduced the current tone controls and tone-mapping model. HDR
output, Adaptive profiles, Point Color, Refine Saturation, Texture, Dehaze, AI
Denoise, Raw Details, and Super Resolution are separate features. The reference
specification must characterize the full PV6 pipeline because those stages
still define the rendering contract.

The XMP selector is the string `crs:ProcessVersion="15.4"`. `crs:Version` is the
writer version and does not select rendering. New documents use PV6. A document
with a missing, older, or newer process version loads its metadata, reports the
version as unsupported, and blocks rendering until the user runs an explicit
PV6 conversion. Conversion lists mapped fields, dropped fields, and fields kept
only as opaque metadata. The engine never rewrites an unsupported process
version silently.

The XMP codec is bidirectional for fields that PV6 supports and C-41 can map.
It reads `crs:` settings, maps supported values to typed settings, writes the
supported PV6 fields back, and preserves every unknown property, comment,
namespace binding, and packet wrapper byte. Film-specific state, polarity,
stock, base reference, scanner profile, C-41 mask extensions, and unmapped
local corrections live in the C-41 namespace with stable field names. Adobe
local-correction blobs that cannot be mapped stay preserved and are reported as
unsupported. Sidecar or embedded XMP bytes enter and leave the engine. Swift
owns file discovery, reads, atomic writes, backups, and catalog indexing.

## Film pipeline and models

Film inversion runs before develop in scene-referred linear light. The engine
measures the border and film base, supports an explicit neutral picker and base
override, converts density per channel, removes the orange mask for color
negatives, and supports monochrome negatives with channel selection and B&W
Mixer behavior. Positive scans skip inversion. Color and monochrome negatives
share measurement and validation. Presets store film stock, base policy,
polarity, and related defaults without changing the original file.

The engine crate carries no trained model. The app or a separate model layer
supplies AI masks and dust or scratch suggestions as coverage grids or spot
lists. The engine validates, stores, combines, and applies those suggestions.
The engine ships a deterministic classical dust and scratch detector as
fallback, supports optional infrared-channel cleanup when the input provides
that channel, and applies reviewed heal, clone, and patch spots. Model inference
and model weights remain outside the crate.

## Reference process and clean room

A written Adobe permission now covers broader reference work on ACR binaries
and metadata. Counsel-approved rules still govern every step. The plan keeps a
strong role wall because the product needs a clean-room implementation record.

- The reference and specification role may operate licensed ACR 15.4 and current
  19.x builds under the permission and counsel rules. It may inspect binaries
  or metadata only where those rules allow it. It writes behavioral
  specifications, numeric tolerances, and approved fixture manifests.
- The implementation role reads only written specifications, public standards,
  public papers, own captures, and approved fixtures. It never opens Adobe
  binaries, installations, extracted profiles, model weights, or private
  reference stores.
- The build and repository never receive Adobe binaries, extracted profiles,
  model weights, or copied code. The product ships no Adobe assets.
- Every reference artifact records operator, permission reference, REA version,
  tool versions, workflow session evidence, app build, operating system, GPU,
  color settings, input hash, settings hash, export matrix row, and output
  hash. Restricted reference renders stay in an access controlled store and are
  not committed to the public repository unless counsel approves them.
- Amendments to the permission scope or counsel rules update this section and
  the reference manifest before a new kind of analysis runs.

### REA workflow

Every reverse-engineering task and every clean-room implementation task runs
through REA. Reference work uses the `rea` 7.1.0 CLI, the `rea` MCP server in
OpenCode, and the bundled `reverse-engineer-anything` skill files under
`~/.config/opencode/skills/reverse-engineer-anything`. The anix configuration
installs and pins the supporting packages: Kuna 1.1000, JADX headless MCP
0.8.0, the native binary toolchain, optional Ghidra and JDK 25, and the
user-provided IDA Free install with the pinned `ida-free-mcp` plugin.

Run `anix rea status --json` before a session and record its report in the
session manifest. On a host that needs IDA Free, run
`anix rea setup --ida-installer PATH --accept-ida-license`. If a required tool
is missing or reports an action needed, that lane stays blocked. Do not replace
it with an unmanaged tool. If the workflow needs a capability that REA does not
expose, add the package or integration to anix and update the pinned REA setup
first.

Implementation roles run under the same REA workflow with a different input
set. They receive written specifications, approved fixture hashes, and
clean-room handoff manifests from the reference role. They never open ACR
binaries, installations, extracted profiles, model weights, or restricted
reference stores through REA or any other tool. A passing REA status report
records tool readiness; it does not relax the role wall.

Reference probes include synthetic 16-bit TIFF and matching DNG pairs with known
values, synthetic ramps and gradients for banding, HDR and shadow probes, noise
fields, edges, and own ColorChecker and other chart captures under controlled
lighting. Reference exports cover the full matrix of formats, color spaces, bit
depths, and sample layouts that the two pinned ACR builds expose. A manifest
records resize, sharpening, noise reduction, auto tone, lens correction, and
process-version settings for every row. Metrics include CIEDE2000 patch error,
tone error in stops by zone, ramp smoothness and step detection for banding,
gamut and hue shift, and aligned luminance and chroma differences.

## Phases and gates

Each phase ends with a gate. A phase cannot close on code alone; its tests,
reference manifests, and docs must land together.

### Phase 0: permission, roles, and reference harness

Record the written permission, counsel rules, role wall, and artifact handling.
Run `anix rea status --json` and record the REA version, tool versions, and
workflow configuration. Pin Camera Raw 15.4 and the current 19.x build and
platform manifests. Build the probe generator, export-matrix driver, chart
capture procedure, hash manifest, and restricted fixture store. Define written
specification templates and the implementation handoff checklist.

Gate: signed permission and counsel record, a passing REA status report with
pinned tool versions, pinned build manifests, working probe manifests, and the
first approved reference set.

### Phase 1: pure-Rust foundation and backend contract

Create `c41-engine/` as a workspace member beside the LightCraft submodule.
Define frame and tile types, settings schema, validation, process-version
types, job and cancellation contracts, cache keys, portable backend trait, CPU
reference backend, and test helpers. Add dependency policy checks, license
checks, docs, and Linux CI.

Gate: Linux fmt, clippy with denied warnings, unit and property tests pass;
the crate contains no unsafe code, platform imaging code, or LightCraft
dependencies; CPU and fake-backend contract tests agree.

### Phase 2: TIFF, ICC, and color core

Implement the full TIFF 6.0 and BigTIFF reader and writer matrix. Parse TIFF
fields, tags, orientation, multipage selection, ICC, EXIF, and XMP payloads.
Reject malformed inputs with bounded errors. Implement working space, ICC v2
and v4 parsing, matrix, TRC, and LUT evaluation, rendering intents, black point
compensation, gamut checks, and scanner and camera profile application.

Gate: generated and corpus TIFF files across byte orders, strips, tiles, sample
layouts, compressions, integer and float formats, multipages, and metadata pass
roundtrip and reference checks. Corrupt-input sweeps fail cleanly. ICC transform
tests match independent reference calculations within tolerance.

### Phase 3: film inversion and film lab

Implement film measurement, base and fog handling, density conversion, orange
mask handling, neutral picker, color and monochrome inversion, positive scans,
presets, and exact and table paths. Implement grain add or preserve, glow, bloom,
halation, vignette, classical dust and scratch detection, optional infrared
cleanup, and model suggestion import types.

Gate: synthetic negative and positive scans across density ranges pass exact and
table agreement and invariant checks. Chart captures and film samples pass
approved tolerances. Dust, scratch, infrared, and grain tests cover clean
plates, false positives, and repeatability.

### Phase 4: global develop and PV6 rendering

Implement exposure, contrast, highlights, shadows, whites, blacks, local tone,
parametric and point curves, levels, histogram and clipping, auto tone, white
balance, vibrance and saturation, Color Mixer, B&W Mixer, Point Color, color
grading, split toning, LUT application, and 16-bit pipeline guarantees. Add PV6
mixer precision, interpolation, and dithering tests with synthetic ramps and
strong selective edits.

Gate: PV6 reference suite passes approved metrics, banding tests pass at 16-bit
and 8-bit outputs, older and unknown process versions stay blocked and
preserved, and stage cache keys prove invalidation across process versions.

### Phase 5: detail, effects, and optics

Implement Texture, Clarity, Dehaze, capture and output sharpening with masking
and threshold, luminance and chroma noise reduction, defringe and chromatic
aberration, lens correction parameters, and the remaining detail and effects
order contracts.

Gate: detail and noise sweeps pass reference tolerances, edge and halo tests
hold, noise reduction preserves luminance detail within approved bounds, and
lens and chromatic aberration controls pass synthetic geometry and color tests.

### Phase 6: local adjustments, repair, and geometry

Implement brush, linear, radial, luminosity, range, external AI mask, intersect,
and subtract mask models. Implement local tone, color, detail, noise, moire,
dodge and burn. Implement heal, clone, and patch. Implement crop, straighten,
rotate, flip, perspective and keystone transforms, and resize and resample.
Provide settings replay and stable identifiers for app-owned history and
snapshots.

Gate: mask algebra, feathering, coordinate normalization, brush geometry, local
adjustment bounds, repair quality, and geometry roundtrips pass unit, property,
and reference tests. Preview and export coordinates agree at multiple sizes.

### Phase 7: proofing and export

Implement soft proofing through output ICC profiles, rendering intents, paper
and ink simulation data, gamut warnings, and proof copies. Implement export
encoding for TIFF, JPEG, PSD, HDR output, and ICC-tagged files across output
spaces, bit depths, and dithering rules. Provide proofed raster and profile
outputs to the app for contact sheet and print-ready PDF composition.

Gate: every export matrix row passes profile, tag, bit depth, bit order,
orientation, resize, sharpening order, and roundtrip tests. Proofing tests cover
in-gamut and out-of-gamut colors, intents, black point compensation, and proof
copies.

### Phase 8: XMP and settings compatibility

Implement the bidirectional `crs:` mapping for PV6-supported fields, unknown
field preservation, process-version blocking and explicit conversion, C-41
namespace extensions, film fields, unsupported local correction reporting, and
settings schema validation and migration. Build roundtrip preservation tests
against approved XMP fixtures.

Gate: supported fields roundtrip without loss, unknown namespaces and fields
survive byte-for-byte where required, unsupported process versions never render
or silently upgrade, and conversion reports match approved fixtures.

### Phase 9: FFI, Swift integration, and app Metal backend

Extend `C41-ffi` with the new settings, session, render, tile, export, XMP,
film, dust, and repair surface while keeping temporary compatibility wrappers
for current Swift callers. Regenerate UniFFI bindings. Update `C41Engine` and
Swift call sites. Implement the Metal backend and Metal presentation in the iOS
app through the portable backend callback surface. Connect app-owned Core ML or
model mask and dust suggestions to engine import APIs. Connect proofed engine
output to contact sheets and print layout.

Gate: Swift unit tests and simulator UI tests pass on the iPad and iPhone
targets. Metal backend correctness matches the CPU reference in simulator CI.
A build with the new FFI and Swift layer passes the existing app flows before
cutover.

### Phase 10: new suite, cutover, and cleanup

Replace the LightCraft parity gate with the new engine suite. Run every
requirement gate, reference suite, corruption sweep, property test, export
matrix, app integration test, and Linux or Apple build gate. Switch `C41-ffi`
fully to `c41-engine`. Remove temporary compatibility wrappers after Swift
migration. Move `c41-engine/` to `engine/`, remove the LightCraft submodule and
`.gitmodules`, remove LightCraft and craft dependencies, and update CI, scripts,
docs, notices, and licenses.

Gate: the new suite passes with no LightCraft dependency, the submodule is gone,
the app builds and tests in simulator CI, Linux checks pass, and the requirement
coverage table is complete for all engine must, should, and nice items.

## Requirement coverage

| Requirement | Engine ownership and phase |
| --- | --- |
| T1 Exposure | Engine tone stage, phase 4. |
| T2 Contrast, image-adaptive | Engine tone stage, phase 4. |
| T3 Highlights and shadows without halos | Engine tone stage and detail tests, phase 4. |
| T4 Whites and blacks | Engine tone stage, phase 4. |
| T5 Curves, RGB and per-channel | Engine curve stage, phase 4. |
| T6 Levels, histogram, clipping | Engine tone and histogram data, phase 4. |
| T7 Local tone via luminosity masks | Engine local tone and mask stages, phases 4 and 6. |
| T8 Auto tone | Engine analysis and tone stage, phase 4. |
| C1 Temperature and tint | Engine white balance stage, phase 4. |
| C2 Vibrance and saturation | Engine color stage, phase 4. |
| C3 HSL and eight-band color mixer | Engine Color Mixer with PV6 banding work, phase 4. |
| C4 Point color and targeted ranges | Engine color stage, phase 4. |
| C5 Three-way color grading | Engine color stage, phase 4. |
| C6 Split toning | Engine color stage, phase 4. |
| C7 LUT and film emulation | Engine LUT stage and film presets, phases 3 and 4. |
| C8 Soft proof with ICC | Engine proof and output stages, phase 7. |
| C9 16-bit color pipeline | Engine working precision and output tests, phases 2, 4, and 7. |
| C10 Camera and scan profiles | Engine ICC and profile stage, phase 2. |
| C11 Black-and-white channel control | Engine film and B&W Mixer stages, phases 3 and 4. |
| D1 Texture | Engine detail stage, phase 5. |
| D2 Clarity with mask | Engine detail and mask stages, phases 5 and 6. |
| D3 Dehaze | Engine detail stage, phase 5. |
| D4 Sharpening with masking and threshold | Engine detail and output sharpen stages, phases 5 and 7. |
| D5 Luminance and chroma noise reduction | Engine detail stage, phase 5. |
| D6 Grain add or preserve | Engine effects stage, phase 3. |
| D7 Glow, bloom, halation | Engine effects stage, phase 3. |
| D8 Vignette | Engine effects stage, phase 3. |
| D9 Defringe and chromatic aberration | Engine detail and optics stage, phase 5. |
| D10 Lens correction and perspective | Engine optics and geometry parameters, phases 5 and 6. |
| D11 Dust and scratch removal | Engine classical detector, IR path, repair, and model import, phases 3 and 6. |
| L1 Brush masks | Engine masks, phase 6. |
| L2 Linear and radial gradients | Engine masks, phase 6. |
| L3 Luminosity masks | Engine masks and local tone, phases 4 and 6. |
| L4 AI subject and sky masks | App supplies inference; engine mask import and algebra, phase 6. |
| L5 Intersect and subtract masks | Engine mask algebra, phase 6. |
| L6 Dodge and burn, range-limited | Engine local stage, phase 6. |
| L7 Heal, clone, patch | Engine repair stage and review spots, phases 3 and 6. |
| L8 History and undo | Engine deterministic settings replay and IDs; app stores history, phases 1 and 9. |
| L9 Snapshots and versions | Engine serializable settings; app stores versions, phases 1 and 8. |
| G1 Crop | Engine geometry, phase 6. |
| G2 Straighten | Engine geometry, phase 6. |
| G3 Rotate and flip | Engine geometry, phase 6. |
| G4 Perspective and keystone | Engine geometry, phase 6. |
| G5 Resize and resample | Engine geometry and encode stage, phases 6 and 7. |
| O1 16-bit TIFF with ICC | Engine TIFF encoder, phase 7. |
| O2 sRGB JPEG | Engine JPEG encoder, phase 7. |
| O3 PSD | Engine PSD encoder, phase 7. |
| O4 Print-ready PDF | App page layout from engine proofed output, phase 9. |
| O5 Color-managed lab handoff | Engine ICC proof and export metadata, phase 7. |
| O6 HDR export | Engine HDR output encoder and metadata, phase 7. |

## Estimates

These estimates assume two to four parallel coding agents, daily human review,
a licensed ACR reference environment, a person who can capture charts and film
samples, and simulator CI access. They are planning ranges, not commitments.
AI-speed build work is the code, tests, docs, and iteration an agent can draft.
Human and external gates cover counsel or permission work, reference runs,
sample capture, review, simulator jobs, and device follow-up. The external
gates dominate the calendar.

| Phase | AI-speed build | Human and external gate | Main bottleneck |
| --- | --- | --- | --- |
| 0 | 0.5 to 1 day | 1 to 3 weeks | counsel record and licensed reference setup |
| 1 | 2 to 4 days | 2 to 4 days | review and CI wiring |
| 2 | 5 to 10 days | 1 to 2 weeks | TIFF corpus review and reference checks |
| 3 | 5 to 10 days | 2 to 4 weeks | film captures and calibration review |
| 4 | 10 to 20 days | 3 to 6 weeks | ACR reference and tuning cycles |
| 5 | 6 to 12 days | 2 to 4 weeks | reference comparison and review |
| 6 | 5 to 10 days | 2 to 4 weeks | mask, repair, and geometry review |
| 7 | 4 to 8 days | 1 to 2 weeks | ICC and export matrix review |
| 8 | 3 to 6 days | 1 to 2 weeks | XMP fixture review |
| 9 | 6 to 12 days | 2 to 4 weeks | Swift, simulator, and app Metal correctness |
| 10 | 4 to 8 days | 2 to 4 weeks | full acceptance and cutover cleanup |

The AI-speed total is about 50 to 110 agent-days, which parallel work can
compress. The overall plan is a 4 to 8 month range with the stated assumptions.
Unavailable permission, slower review, missing sample scans or charts, or
simulator delays move the end date more than coding speed does.

## Migration checklist

### Parallel phase

- Add `c41-engine/Cargo.toml` and modules. Add `c41-engine` to the root
  `Cargo.toml` workspace members. Keep the `engine/` submodule and LightCraft
  workspace dependencies untouched until cutover.
- Add owner-produced fixtures, synthetic probes, corruption inputs, and tests
  under `c41-engine/tests/`.
- Add the new requirement and reference suite. Keep the LightCraft parity
  harness only while the old engine is still present; it is not a cutover gate.
- Add `c41-engine` as a dependency of `ffi/Cargo.toml` during integration and
  keep compatibility wrappers in `ffi/src/lib.rs` until Swift moves.
- Add new UniFFI types and callback traits for settings, render jobs, XMP
  bytes, tiles, export, film, dust, repair, and the backend contract. Regenerate
  `Sources/C41Engine/Generated/C41_ffi.swift`,
  `Sources/C41Engine/Generated/C41_ffiFFI.h`, and
  `Sources/C41Engine/Generated/module.modulemap`.
- Update `Sources/C41Engine/EnginePreview.swift`,
  `Sources/C41Engine/EngineProfile.swift`, `Sources/C41UI/DevelopView.swift`,
  `Sources/C41UI/DevelopDefaults.swift`, `Sources/C41UI/ContactSheetView.swift`,
  and `Sources/C41UI/PrintThumbnail.swift` to the new typed settings, render,
  proof, and export calls.
- Add the iOS Metal backend and presentation adapter in Swift under
  `Sources/C41Engine`, implementing the portable backend callback contract.
  Keep all Metal code and Apple framework calls out of `c41-engine/`.
- Add Swift model adapters for Core ML or other inference outputs to send mask
  and dust suggestions to the engine. Keep model files and inference outside the
  engine crate.
- Update `Tests/C41EngineTests`, `Tests/C41LibraryTests`, `UITests`, and add
  engine integration tests for film, TIFF, XMP, proofing, export, and simulator
  Metal agreement.
- Update `scripts/check.sh` and `scripts/parity.sh` to run the new engine
  package, FFI, parity or spec harness, Linux tests, and docs gate. Keep the
  LightCraft-only commands only while the submodule exists.

### Cutover

- Move `c41-engine/` to `engine/` and update root `Cargo.toml`, workspace
  dependencies, and path references.
- Remove the `engine` entry from `.gitmodules` and detach the LightCraft
  submodule. Delete LightCraft and craft git or path dependencies from
  `Cargo.toml`, `ffi/Cargo.toml`, `parity/Cargo.toml`, and `Cargo.lock`.
- Remove temporary compatibility wrappers from `ffi/src/lib.rs` after Swift
  callers move to the new settings and job API. Remove old LightCraft film and
  CLI checks from `parity/src/main.rs` and `parity/Cargo.toml`.
- Update `scripts/check.sh` to lint and test `c41-engine`, `C41-ffi`, and
  `C41-parity`, and to run the new suite. Remove LightCraft engine cargo build
  and CLI commands from the gate.
- Update `.github/workflows/ci.yml`: drop recursive submodule checkout when the
  submodule is gone, point cache keys at `engine/Cargo.lock` after the move,
  test the new engine on Linux, and keep the iOS simulator build and UI tests.
- Check `project.yml`, `Package.swift`, and `Package.resolved` for source,
  framework, and static library references after the FFI bindings regenerate.
- Update `docs/architecture.md`, `README.md`, `docs/writing.md`,
  `scripts/docs_budget.py` when a tracked doc or term changes, and remove
  `[PLANNED]` from this page when the cutover ships.
- Audit `NOTICE`, license files, and `Sources/C41UI/LicencesView.swift` for
  LightCraft and third-party attributions. Remove attributions for code no
  longer shipped and add attributions required by new dependencies.

## Stop point

This plan is the approval boundary. After this document is committed, wait for
explicit approval before creating `c41-engine/`, editing FFI or Swift code,
changing dependencies, removing the submodule, or starting Phase 0 reference
work.

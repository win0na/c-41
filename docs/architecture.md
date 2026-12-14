# Architecture

C-41 is a native film-scan editor for iPhone and iPad. The app owns the
interface; the engine owns the image math. The boundary is one Swift module and
one generated UniFFI target, so the UI never reaches into Rust.

## Boundaries

The repository is a Swift package plus a vendored engine:

- `C41App` is the thin app target. It owns the scene, the tabs, and the
  full-screen editor presentation.
- `C41UI` holds shared views, tokens, and the design system.
- `C41Library`, `C41Develop`, `C41Film`, and `C41Print` are feature modules.
  Each owns its views, state, and tests.
- `C41Catalog` wraps GRDB, XMP, file bookmarks, and folder watching.
- `C41Engine` is the only Swift module that calls Rust. It wraps the UniFFI
  session, command calls, render jobs, and error mapping.

The package ships `C41App`, `C41UI`, and `C41Engine` today. The feature modules
join as their views land.
- `engine/` is a git submodule at a pinned LightCraft revision. Local patches
  live in `patches/` and are rebased when the pin moves.
- `ffi/` holds `C41-ffi`, a small crate with its own workspace. It depends on
  the engine by path, wraps the film and render calls, and is the only place
  that knows about Swift. UniFFI bindings are generated from it.

The engine has no C ABI upstream. `C41-ffi` exposes the session and render jobs
through UniFFI. It stays outside the UI modules.

## Display

The engine returns an Rgba8 result from a render job. The display path shares an
IOSurface with Metal through wgpu-hal. `FramePresenter` hides the transport, so
the editor does not know whether a frame arrived by zero-copy or by readback.

The preview is adaptive: 2560 px for the working view, full-resolution tiles on
zoom, and full size only on export. `CAMetalDisplayLink` drives the canvas with
a 30 to 120 Hz range. The renderer keeps one command buffer per frame and
avoids a full-resolution CPU copy.

Zero-copy is the first target, not a proven result. If the IOSurface path fails
on a device or simulator, the fallback is an offscreen readback. It is slower,
and it does not change the presenter contract.

## Film pipeline

Inversion runs before develop, in scene-referred linear space. The engine's
`lightcraft-film` crate holds the negative model: the film base, levels in
density space, the orange mask, presets, B&W, and tone. C-41 wraps that crate in
`C41-ffi` and does not reimplement the maths. The app supplies the border
sample and the neutral picker, and owns the review queue and the presentation.

The parity harness compares the table path in `C41-ffi` with the crate's exact
path on synthetic negatives. The CLI mode renders a generated fixture through
the vendored `lightcraft-cli` twice, proves the bytes repeat, and compares a
candidate PNG when one is given. The export mode writes a 16-bit TIFF in sRGB,
Adobe RGB, or ProPhoto from the C-41 boundary, renders each file through the
CLI, and compares the two. Three cases apply one stop of exposure, 40 points
of contrast, and 40 points of saturation in C-41 while the CLI applies the same
settings to the unexposed base, so a non-identity develop is compared across
implementations.
`./scripts/check.sh` builds the CLI and runs all three, so the reference and
the boundary are checked together. The GPU pipeline joins when the Metal path
lands.

Dust and scratch detection uses a compact Core ML model trained on labeled
scans. The compact model ships with the app; a larger model downloads on
request. Detection runs across a roll, then a review queue offers accept,
reject, and brush-to-fix. Manual heal, clone, and patch remain available when
the model misses.

## Catalog and files

The catalog is a GRDB SQLite database. XMP sidecars are written on save and
watched for external changes. Files are referenced in place through
security-scoped bookmarks; copying into the app container is an option for
removable or offline sources.

Structured film fields (stock, ISO, roll, developer, scanner, lab, notes) live
in XMP and are indexed by the catalog. Batch entry applies to a whole roll.
Auto-stacking groups by capture time and filename; a perceptual hash suggests
near duplicates. The user can merge or split a stack.

Edit history is a non-linear per-image list in the catalog. XMP carries the
current state so another app sees the latest look. Copy and paste moves all
settings or a selected group, and a look applies across a roll.

## Interface

The root is a tab bar with Library, Develop, and Settings. A contact sheet
opens from a row in Library and from the Develop menu. The library is a list on
iPhone and an adaptive grid on iPad. The editor is a canvas, a floating top tool
strip, a bottom filmstrip, and a trailing inspector, stacked on compact width.

Liquid Glass covers the chrome. The canvas surround stays opaque and neutral,
because glass over a scan changes local contrast. The input order is pointer
first, touch second, and Pencil for drawing and navigation. Menus and keyboard
shortcuts cover the major commands. Custom controls are limited to the curve
editor, color wheel, histogram, and canvas overlays.

## Performance

The target is 30 MP at 60 fps and a 120 Hz interface. 61 MP is usable, and 100 MP
imports with a tiled preview. The floor is M1 iPad and A17 Pro iPhone on iOS 26.

Memory limits come from `os_proc_available_memory`. The app reduces preview
resolution and live effects under thermal pressure, caps work in Low Power
Mode, and runs batch exports in a `BGProcessingTask`. Images are never fully
materialized as RGBA16F in memory.

## Build and signing

GitHub Actions is the build and simulator path. The `xcode-27` runner image
ships Xcode 27.2, which the workflow selects exactly. XcodeGen 2.49.1 reads
`project.yml`; the generated project is ignored. The engine is a submodule at a
pinned revision, so a fresh clone runs `git submodule update --init`.

The simulator job builds `C41App`, `C41UI`, and `C41Engine`, then runs
`C41EngineTests` and `C41UITests` on an iPad Pro 13-inch (M5) and an iPhone 18
Pro Max. A Debug-only launch argument seeds one demo roll, so XCUITest captures
the populated Library, the contact sheet, the Colour, Detail, and Crop
inspectors, and Settings, in light and dark appearance on both devices. The
workflow exports the attachments and uploads them with the result bundle.
Simulator builds are ad-hoc signed; CI holds no signing certificate and no
secret.

Locally, `./scripts/check.sh` runs Rust format, clippy, crate tests, Swift format,
Swift unit tests, the engine tests, the parity harness, and the docs gate.
`anix ios build` remains an optional Linux build through xtool and the local SDK.
The native Linux simulator is unsupported and no longer part of the loop. Device
builds stay manual: a free personal team signs them for seven days, and the IPA
installs with `pymobiledevice3`.

## Legal

C-41 is MIT OR Apache-2.0. LightCraft is MIT OR Apache-2.0, and its copyright and
NOTICE travel with the binary. The LightCraft name appears in legal notices and
repository docs, not in the app name, icon, or store copy.

GPL, AGPL, and non-commercial dependencies are excluded from the app. ArtCraft
brand assets and the `rawnind` model weights are not used. The App Store build
must contain no downloaded executable code and no JIT.

## Open questions

- Zero-copy at 4K and 120 Hz is unproven on device.
- The simulator runs only on GitHub Actions; a local device loop is manual.
- Free-team device signing needs a device spike.
- The dust model needs a labeled scan set and a quality target.

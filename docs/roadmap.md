# Roadmap

C-41 builds the film-scan editor that the December 2026 selection brief could not
find. This page keeps that brief in full, then orders the work against it. Each
stage leaves the app usable and ends at a gate.

Everything after the shell is planned. A stage loses that status in the pull
request that ships its gate.

## Stages

### Shell

The app opens to Library, Print, and Settings. Library and Print show empty
states. GitHub Actions builds the app, runs the unit and UI tests, and captures
the three screens on an iPad Pro 13-inch (M5).

Gate: a green simulator job with three screenshots.

### Develop

Open a scan full screen: a canvas, a floating tool strip, a bottom filmstrip,
and a trailing inspector. Inversion runs before develop in linear space, with a
border sample and a neutral picker. Colour and B&W share the inversion; B&W adds
a channel mixer. The tone, colour, detail, local, and geometry controls follow
the requirement IDs below.

C-41 adds inversion to the brief. The brief assumed the lab delivered positives,
so it left negative conversion out of scope. C-41 inverts the scan itself.

Gate: a developed frame matches the CLI reference within tolerance, the export
writes a 16-bit TIFF with an embedded profile, and CI shows the editor at iPad
size.

### Library

Import by reference. Security-scoped bookmarks keep access to the chosen folder,
and the original files stay in place. GRDB holds the catalog; XMP carries the
film fields and the current look. Stacks group a roll, and search covers stock,
ISO, camera, and notes. A copy into the app container is available for offline
or removable sources.

Gate: import a roll, reopen it after a relaunch, and round-trip XMP with another
app.

### Film lab

Dust and scratch detection with a review queue, then manual heal, clone, and
patch. Grain, scanner ICC, and soft proof sit in the same inspector. The compact
model ships with the app; a larger model downloads on request.

Gate: an accepted dust pass and a proofed export on a labelled scan set.

### Print

Contact sheets lay out a roll with frame numbers and captions. Print settings
cover paper, margins, and the output profile.

Gate: a contact sheet PDF and a lab-ready export.

### Release

Device builds install on the iPad with a seven-day profile. Performance holds
30 MP at 60 fps with a 120 Hz interface, and the app measures memory and thermal
limits. The iPhone layout ships when it meets the iPad bar.

Gate: a device screenshot, a frame-time trace, and a full accessibility pass.

## Requirements

Source: the iPadOS film-scan workflow requirements and selection brief, v1.1,
4 December 2026. The status, date, scope, and out-of-scope line are kept as
written. The brief selected a third-party app; C-41 implements the requirements
instead.

**Status:** v1.1. Interview and 24-agent research complete.

**Date:** 4 December 2026.

**Scope:** Select the best iPadOS photo app, or two-app stack, for a Lightroom
Classic user editing 30 MP+ lab-inverted film scans. Affinity for iPad is
excluded by decision.

**Out of scope:** desktop-only apps with no iPad app, video, tethered capture,
in-house printing, and negative inversion (the lab delivers positives). C-41
reverses the last item, because it inverts the scan itself.

### Confirmed context

| Dimension | Confirmed answer |
|---|---|
| Device | iPad only. No Mac in the workflow. M4/M5 iPad Pro, 1–2 TB (16 GB RAM). Apple Pencil Pro and Magic Keyboard. |
| Input | Lab-inverted 16-bit TIFFs, 30 MP minimum. Colour negative and black-and-white are balanced; slides occasional. |
| Negative conversion | Not required in the brief. The lab inverts. Residual cast correction and grading remain. |
| Archive | 5,000–20,000 images searchable on the iPad. |
| Current storage | A folder synced in iCloud Drive; no SSD or NAS today. |
| Backup | Willing to add a NAS; iCloud alone is not acceptable long-term. |
| Library needs | Collections, ratings/flags, stacks. Smart albums are useful alongside manual albums. Keywords, virtual copies, map, print/book, and publish services are not used today. |
| Batch pattern | Varies. Often base-grade the whole roll, then refine selects. Not individual editing of every frame. |
| Interface | Native polish first. Speed, animation and haptics, native gestures, typography, and spacing. Willing to trade shortcut depth for feel. Mostly keyboard input, but the app must still feel Apple-native. |
| App count | Two apps are acceptable, a library/culling app plus an editor, if each is excellent. |
| Delivery | Lab print, web and social, client delivery, and personal archive: all four. |
| Budget | No ceiling. Price is scored, not used as a filter. |
| Biggest Lightroom gaps | AI masking, retouch and dust, batch and presets, library and search, interface feel. Tone depth, soft proof, and raw speed are not the main pain points. |

### Hard gates

Any app failing one is disqualified or relegated to a companion role. C-41 must
pass all seven.

1. Native iPad app, current on iPadOS 26/27.
2. Non-destructive editing of 16-bit TIFFs.
3. Stable at 30 MP+ with live adjustments and masks.
4. Albums and collections, ratings and flags, stacks.
5. 16-bit TIFF export with an embedded ICC profile.
6. Works with iCloud Drive and Files, or provides a reliable library with
   iCloud backup.
7. Hardware keyboard shortcuts for culling and develop.

Priority key: **M** must, **S** should, **N** nice.

### Tone

| ID | Requirement | Priority |
|---|---|---|
| T1 | Exposure | M |
| T2 | Contrast, image-adaptive preferred | M |
| T3 | Highlights and shadows recovery without halos | M |
| T4 | Whites and blacks endpoints | M |
| T5 | Curves, RGB and per-channel | M |
| T6 | Levels, histogram, and clipping warnings | S |
| T7 | Local tone via luminosity masks | S |
| T8 | Auto tone | N |

### Colour

| ID | Requirement | Priority |
|---|---|---|
| C1 | Temperature and tint | M |
| C2 | Vibrance and saturation | M |
| C3 | HSL and colour mixer, ideally 8 bands | M |
| C4 | Point colour and targeted colour range | S |
| C5 | Three-way colour grading | M |
| C6 | Split toning | N |
| C7 | LUT and film emulation | N |
| C8 | Soft proof with ICC | S |
| C9 | 16-bit colour pipeline | M |
| C10 | Camera and scan profiles | S |
| C11 | Black-and-white conversion with channel control | M |

### Detail and effects

| ID | Requirement | Priority |
|---|---|---|
| D1 | Texture | M |
| D2 | Clarity, maskable | M |
| D3 | Dehaze | S |
| D4 | Sharpening with masking and threshold, capture and output | M |
| D5 | Luminance and chroma noise reduction | M |
| D6 | Grain, add or preserve | S |
| D7 | Glow, bloom, and halation | S |
| D8 | Vignette | S |
| D9 | Defringe and chromatic aberration | S |
| D10 | Lens correction and perspective | N |
| D11 | Dust and scratch removal | **M** |

### Local adjustments and repair

| ID | Requirement | Priority |
|---|---|---|
| L1 | Brush masks | M |
| L2 | Linear and radial gradients | M |
| L3 | Luminosity masks | S |
| L4 | AI subject and sky masks | **M** |
| L5 | Intersect and subtract masks | S |
| L6 | Dodge and burn, range-limited preferred | M |
| L7 | Heal, clone, and patch | **M** |
| L8 | History and undo | M |
| L9 | Snapshots and versions | S |

### Geometry

| ID | Requirement | Priority |
|---|---|---|
| G1 | Non-destructive crop, returnable to full frame | M |
| G2 | Straighten | M |
| G3 | Rotate and flip | M |
| G4 | Perspective and keystone | N |
| G5 | Resize and resample | S |

### Library and workflow

| ID | Requirement | Priority |
|---|---|---|
| W1 | Import from Files, SD, iCloud Drive, and external SSD | M |
| W2 | Ratings and flags | **M** |
| W3 | Albums and collections | **M** |
| W4 | Stacks, versions, and near-duplicates | **M** |
| W5 | Smart albums and saved rules | S |
| W6 | Search across the library | S |
| W7 | Keywords, hierarchical | N (not used today) |
| W8 | Virtual copies | N |
| W9 | XMP sidecars | N |
| W10 | Works with an iCloud Drive folder, or a reliable library with iCloud backup | M |
| W11 | Presets | M |
| W12 | Copy and paste settings | M |
| W13 | Batch apply a base grade to a roll | **M** |
| W14 | Export presets | M |
| W15 | Watermark | N |
| W16 | Client proofing and galleries | S |
| W17 | Lab-ready print export | M |

### Output

| ID | Requirement | Priority |
|---|---|---|
| O1 | 16-bit TIFF with embedded ICC (Adobe RGB or ProPhoto) | M |
| O2 | sRGB JPEG for web | M |
| O3 | PSD | N |
| O4 | Print-ready PDF | N |
| O5 | Colour-managed lab handoff | M |
| O6 | HDR export | N |

### Platform and interface

| ID | Requirement | Priority |
|---|---|---|
| P1 | Magic Keyboard shortcuts | M |
| P2 | Apple-native design and HIG feel | **M** |
| P3 | Speed and responsiveness | M |
| P4 | Typography, spacing, motion, and haptics | **M** |
| P5 | Native gestures and sheets | S |
| P6 | Pencil Pro pressure and tilt | S |
| P7 | Pencil hover, squeeze, and barrel roll | N |
| P8 | Dark mode | S |
| P9 | Files and iCloud integration | M |
| P10 | Stage Manager and external display | N |
| P11 | No mandatory account | S |

### Performance and reliability

| ID | Requirement | Priority |
|---|---|---|
| R1 | 30 MP 16-bit with live edits, stable | M |
| R2 | 61 MP | S |
| R3 | 100 MP | N |
| R4 | Crash safety and no data loss | M |
| R5 | Responsive brush, zoom, and slider feedback | M |
| R6 | Reasonable battery and thermals | S |

## Interview conclusions

- iPad-only is the defining constraint. There is no desktop fallback for
  batch, conversion, printing, or backup. Batch behaviour, stability, and backup
  must work on-device.
- Negative inversion was out of scope for the selection. Lab-inverted TIFFs
  removed the hardest film workflow from the choice. C-41 brings inversion back
  in.
- The library is lightweight but real. Albums, ratings, and stacks are
  must-haves. Smart albums are useful. Keywords and virtual copies are not used.
  A 5,000–20,000 image archive needs search, not an enterprise DAM.
- Base-grading a roll matters more than editing every frame. Presets and
  apply-to-many are more important than full batch editing.
- Interface is the headline. Native polish wins over shortcut depth when
  forced. Speed, motion, haptics, typography, and native gestures are the stated
  ingredients. A dense pro interface is not the goal.
- The biggest functional gaps are concrete: AI masking, retouch and dust, batch
  and presets, library and search, and interface feel. Tone depth and soft proof
  are not the main pain points.
- Two apps are acceptable. A library and culling app plus a separate editor is a
  valid architecture. The library can be lightweight if the editor is
  excellent.
- iCloud Drive is the incumbent. File-based apps that open and save in place
  have an advantage. Catalog apps must prove they handle iCloud and NAS backup
  gracefully.
- B&W is balanced with colour. A channel mixer or equivalent black-and-white
  conversion is a real requirement.
- There is no budget ceiling. Price is scored for value, not used to exclude.

## Evaluation rubric

| Criterion | Weight | What good looks like |
|---|---|---|
| Interface and Apple-native feel | **30%** | HIG adherence, clarity, typography, motion, haptics, gestures, keyboard, joy of use |
| Workflow fit | **30%** | Covers the tone, colour, detail, local, and geometry requirements, especially AI masks, retouch and dust, and batch |
| Image quality and non-destructive depth | 10% | 16-bit, live adjustments, masking, soft proof |
| Library and organisation | 10% | Albums, ratings, stacks, smart albums, search, iCloud |
| Performance and reliability | 10% | 30 MP+ stability, speed, crash safety |
| Price and business model | 5% | TCO, subscription versus one-time |
| Ecosystem and company health | 5% | Roadmap, support, longevity |

Scores run 1–5, weighted to a total out of 5. Ties break on interface, then
workflow fit. Hard-gate failures cap the total at 2.5 or disqualify.

## Candidate research

### Triage

| App | Why it is in | Known strengths | Known gaps to test |
|---|---|---|---|
| Nitro Photo | File-based, iCloud-friendly, one-time | Keywords, smart albums, 4-up compare, Apple RAW, XMP | Stacks? AI masks? Batch? Polish? |
| Darkroom | Best-regarded feel on iPad | Speed, Pencil, colour, lifetime option | No catalog or keywords; stacks? iCloud Drive? batch? |
| Capture One Mobile + Pro | Closest pro replacement | Sessions and catalogs, colour engine, layers | Pro density, subscription, flat keywords, stacks? iCloud? |
| Lightroom (cloud) | The benchmark | AI masks, retouch, sync, polish | Catalog ownership, smart collections and stacks on iPad, subscription |
| Photomator | Strong develop and AI masks | 750+ RAW, subject and sky masks, batch | No library; feature-frozen post-Apple |
| RAW Power | Cheap, honest file-based editor | Curves, folder trees, ratings, one-time | No AI masks, limited retouch, no stacks? |
| Pixelmator Pro | Best Apple-native design and compositing | Layers, Pencil, polish | No library, no batch RAW; companion only |
| Mylio | Local-first library hub | Keywords, smart albums, Vaults, cross-device | Weak editing, subscription, reliability reports |

Screened out: Luminar Mobile (no library, no real RAW pipeline); Evoto (no RAW
development, credit-based cloud retouch); Snapseed, Polarr, Radiant, ACDSee,
and NeoFinder (no credible DAM or workflow); Affinity for iPad (excluded by
decision).

### Method

For each of the eight candidates, three librarian agents ran.

1. Interface agent: HIG adherence, layout, navigation, typography, motion,
   haptics, gestures, keyboard shortcuts, Pencil, dark mode, onboarding, App
   Store design sentiment, and direct comparisons with Apple Photos, Darkroom,
   and Pixelmator.
2. Workflow agent: every hard gate and every requirement, film-scan specifics
   (dust, grain, B&W, batch, stacks, search, export, soft proof), iCloud and NAS
   behaviour, and workarounds.
3. Evidence agent: 30 MP and 61 MP performance, stability, pricing and TCO,
   real-user reports from 2025–26, roadmap, company health, and file-format
   fidelity.

Output per agent: verdict, score 1–5, 3–5 strengths, 3–5 gaps against the
requirements, 3–5 dated source URLs, and explicit uncertainty. Maximum 500
words, no padding.

Reconciliation: a weighted matrix, a conflict check against primary sources,
then the top two with rationale and a runner-up. Interface score is the
tie-breaker.

### Decision log

- 4 Dec 2026: Affinity for iPad excluded. Requirements brief created. Four
  interview rounds completed, 26 questions.
- 4 Dec 2026: Confirmed iPad-only, lab-inverted TIFFs, a 5,000–20,000 image
  archive, iCloud Drive folder, NAS backup, a lightweight library with albums,
  ratings, and stacks, native polish first, mostly keyboard, two apps
  acceptable, and no budget ceiling.
- 4 Dec 2026: Eight candidates advanced to three-agent research. Luminar, Evoto,
  and minor editors screened out.
- 12 Dec 2026: C-41 started as a native app over the LightCraft engine, so the
  requirements no longer depend on a third-party selection.
- 12 Dec 2026: The repository became public. GitHub Actions owns the simulator,
  the UI tests, and the screenshots. The local simulator and WHPX paths were
  dropped.

### Results

Each app was assessed independently for interface, workflow fit, and evidence.
Scores are 1–5 against this brief.

| App | Interface | Workflow | Evidence | Hard gates failed | Best role |
|---|---|---|---|---|---|
| Pixelmator Pro | **4.0** | 2.5 | 3.0 | W2–W6 (no library), W13 (no batch) | Editor |
| Darkroom | **4.0** | 1.5 | **4.0** | W2 (no stars), W4 (no stacks), O1 (no ICC or 16-bit), D11 (no dust), W10 (Photos-only) | Editor companion |
| Lightroom (cloud) | 3.5 | 2.0 | 3.0 | W4 (no stacks), O1 (8-bit mobile TIFF), W10 (cloud-only), D11 (desktop dust) | Editor companion |
| Photomator | 3.5 | 2.5 | 3.0 | W3 and W4 (no library or stacks), O1 (no ICC), D11 (no dust); maintenance mode | Editor companion |
| Nitro Photo | 3.0 | 2.5 | 3.0 | W4 (no stacks), W3 and W5 (albums and smart albums only in Photos) | Library and editor |
| Capture One | 2.0 | 2.0 | 3.0 | W4 (no stacks), W2 (no flags), W5 (no smart albums), P1 (no keyboard), W10 (no iCloud or NAS) | Pro editor |
| Mylio Photos | 2.0 | 2.0 | 3.0 | W4 (no stacks), editing depth, W10 (iCloud not a source on iPad) | Library hub |
| RAW Power | 2.0 | 1.5 | 3.0 | L1 and L4 (no masks), W4 (no stacks), L7 (no retouch) | Culling companion |

### Key findings

1. No app passes every hard gate. The stack requirement (W4) is unmet by every
   candidate. Mylio was the only possible exception, but its manual has no stack
   feature, only Photo DeClutter, which is delete-oriented. Stacks were
   unachievable on iPad in December 2026.
2. The market splits cleanly. Polished editors without libraries (Pixelmator
   4.0, Darkroom 4.0, Photomator 3.5); a file-based library and editor with mid
   polish (Nitro 3.0); pro catalogs with dense interfaces (Capture One 2.0,
   Lightroom 3.5); a library hub with weak editing (Mylio 2.0).
3. The best interfaces belong to apps that fail the library gate. Pixelmator
   and Darkroom are the only 4/5 interfaces, and neither can hold a 5,000–20,000
   image archive.
4. No app scores above 2.5/5 on workflow fit. Even the winners are compromises.
5. Nitro is the only app that combines a file-based iCloud workflow, XMP
   sidecars, AI masks, dust and retouch, batch presets, and 16-bit ProPhoto
   export. Its albums and smart albums exist only inside Apple Photos, and it
   has no stacks.
6. Pixelmator Pro is the most Apple-native editor, with 16-bit Adobe RGB
   export, a B&W channel mixer, repair and clone, and strong keyboard and Pencil
   depth. It has no library or batch.
7. Capture One has the best pro engine (16-bit Adobe RGB, AI masks, heal and
   clone, sessions and catalogs) but a 2/5 interface, no flags, no keyboard map,
   and no iCloud or NAS library.
8. Lightroom has the best AI and retouch but a cloud-only library, a 1 TB
   ceiling that cannot hold 2–4 TB of scans, no stacks, and 8-bit mobile TIFF
   export.
9. Mylio is the only real library with albums, ratings, smart albums, and NAS,
   but a 2/5 interface, no stacks, weak editing, and 2026 pricing and
   reliability risk.
10. Darkroom is the most pleasant photo app on the platform and still cannot be
    the workflow: Photos-only import, no star ratings, no stacks, no ICC export,
    and no dust removal.

### Recommendation

These recommendations were the input to building C-41. C-41 now implements the
requirements instead of combining two apps.

#### Choice 1: Nitro Photo and Pixelmator Pro (recommended)

The best balance of native feel and a workable iPad-only, iCloud-based
workflow.

- Nitro is the library and workhorse. It opens the iCloud Drive folder in place
  and supports XMP sidecars, ratings and flags, 4-up compare, AI subject and
  background masks, brush, gradient, and luminance masks, heal, clone, and spot
  removal, batch presets and paste-most-recent-edit, 16-bit TIFF export with
  ProPhoto or Adobe RGB, and a B&W channel mixer.
- Pixelmator Pro is the feel and finishing layer. It is the most Apple-native
  editor on iPad (4/5), with 16-bit Adobe RGB export, repair and clone, a B&W
  channel mixer, deep Pencil and keyboard support, and compositing for the 5% of
  frames that need more than Nitro.
- Cost: Nitro $99.99 one-time for Mac, iPad, and iPhone. Pixelmator Pro via
  Apple Creator Studio at $12.99 a month or $129 a year. First year about $229;
  thereafter $129 a year if Creator Studio is kept.
- What it does not solve: stacks, albums in Files mode, saved smart albums, and
  ICC soft proof. Workarounds: a folder per roll or project as albums; filename
  suffixes (`_v1`, `_v2`) for versions; keep near-duplicates flagged rather than
  stacked; export a lab TIFF and proof on the lab's own system.
- Why it wins: it is the only pair that keeps the existing iCloud Drive folder
  as the source of truth, exports 16-bit ProPhoto, covers AI masks, dust, and
  batch, and puts a delightful interface (Pixelmator) at the centre of
  the editing experience.

#### Choice 2: Mylio Photos and Nitro Photo (library-first)

Choose this only if albums, ratings, smart albums, and NAS search outrank
interface feel.

- Mylio supplies the library the other apps lack: albums, nested albums, stars,
  flags, colour labels, QuickCollections (saved smart filters), Dynamic Search,
  XMP, and NAS or Vault backup.
- Nitro supplies the editing Mylio lacks: AI masks, dust and retouch, batch, and
  16-bit ProPhoto export.
- Cost: Mylio about $240–$480 a year depending on tier, and pricing is in flux.
  Nitro $99.99 one-time.
- What it costs: Mylio's 2/5 interface, no stacks, a storage migration away from
  iCloud Drive (Mylio cannot use iCloud Drive as a linked source on iPad),
  round-trip files returning as siblings, and Mylio's 2026 price and reliability
  record.
- Why it is second: it covers more of the written requirements, but it fails the
  brief's headline criterion, a pleasing, Apple-native daily experience.

#### Runner-up: Capture One All-in-One

If one pro app and 16-bit colour matter more than interface, Capture One is the
strongest single-app engine. It has sessions and catalogs on SSD, 16-bit Adobe
RGB TIFF, AI subject and background masks, heal and clone, and 550+ cameras. It
fails on interface (2/5), flags, stacks, keyboard shortcuts, and iCloud or NAS.
About $295 a year.

#### The uncomfortable conclusion

The requirements as written could not all be met on an iPad in December 2026.
The stack feature did not exist in any candidate. The most polished apps had no
library. The apps with libraries had compromised interfaces. The realistic
choice was which compromise to accept, not which app does everything. If stacks
are non-negotiable, the iPad-only constraint is the thing that must bend.
C-41 removes that compromise by owning the catalog and the editor.

#### Next step in the brief

Trial Nitro for 7 days and Pixelmator through Creator Studio on one real
36-frame roll. Test a 30 MP 16-bit TIFF from iCloud Drive, a batch base grade, an
AI mask with dust removal, a 16-bit ProPhoto export, and the folder-as-album
workaround. If the library feels too thin, trial Mylio and Nitro on the same
roll and compare the daily experience.

## Not planned

Book, Map, Slideshow, Web, and video. Telemetry. A local simulator. WHPX and
Intel Macs. Desktop-only apps, tethered capture, and in-house printing. GPL,
AGPL, and non-commercial dependencies in the app.

## Next step

Build the Develop stage: open a scan, invert it, and match the CLI reference.

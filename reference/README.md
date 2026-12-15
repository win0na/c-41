# Reference store

This directory holds the tracked templates for the PV6 reference process. It
does not hold Adobe binaries, extracted profiles, model weights, restricted
renders, or private reference stores.

## Roles

The reference role runs licensed ACR 15.4 and current 19.x builds under the
written Adobe permission and counsel-approved rules. It may inspect binaries or
metadata only where those rules allow. It produces written specifications,
numeric tolerances, and approved fixture manifests.

The implementation role reads only written specifications, public standards,
public papers, own captures, and approved fixtures. It never opens Adobe
binaries, installations, extracted profiles, model weights, or restricted
reference stores.

Both roles run through REA 7.1.0 under the anix setup. Run
`anix rea status --json` before a session and store the report hash in the
session manifest.

## Gate records

Before the Phase 0 gate closes, the private permission record must state:

- the written permission scope and its reference identifier;
- the counsel rules and their version or date;
- the approved operators and role assignments;
- the restricted store location and access controls;
- the approved probe and export purposes.

The permission record, counsel rules, and restricted store stay outside the
public repository. A candidate record is not enough to close the gate.

## Manifest

Every probe run, chart capture, reference export, specification, and
implementation handoff uses [manifest.schema.json](manifest.schema.json). Each
manifest records the REA version, tool versions, REA status report hash,
operator, permission reference, app build, environment, input and settings
hashes, outputs, and restricted-store path. Vary one matrix row per export and
record the row in the manifest.

## Probes and captures

Reference probes cover:

- synthetic 16-bit TIFF and matching DNG pairs with known sample values;
- ramps, gradients, and strong selective color edits for banding;
- highlight, shadow, noise, edge, and fine-detail probes;
- resolved geometry, crop, and perspective targets;
- ColorChecker and other chart captures under controlled, recorded lighting;
- owned film-scan samples with recorded stock, scanner profile, and capture
  metadata.

Record the chart type, illumination, camera or scanner settings, white balance,
and capture software for every capture. Store restricted reference renders in
the approved store and keep only hashes or approved fixtures in the repository.

## Export matrix

Start from the formats, color spaces, bit depths, embedded-profile choices,
sample layouts, resize rules, sharpening choices, noise reduction choices, auto
tone choices, lens correction choices, and process versions exposed by each
pinned ACR build. Record every row in the manifest and record any matrix cell a
build does not expose. Do not assume a cell exists before the pinned build
reports it.

## Templates

- [manifest.schema.json](manifest.schema.json): export, capture, specification,
  and handoff manifest schema.
- [specification-template.md](specification-template.md): written behavioral
  specification handed across the clean-room wall.
- [handoff-checklist.md](handoff-checklist.md): implementation handoff gate.
- [export-matrix.md](export-matrix.md): export-matrix row procedure.

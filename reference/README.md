# Reference store

This directory holds the tracked templates, schemas, and public harness for the
PV6 reference process. It does not hold Adobe binaries, extracted profiles,
model weights, restricted renders, or private reference stores.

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

The gate record uses [gate-record.schema.json](gate-record.schema.json) with a
`candidate`, `approved`, or `waived` status. Approval requires signed permission
and counsel records whose file hashes match, pinned build manifests that
validate, and a non-empty approved reference set. A candidate record never
closes the gate.

A `waived` record carries an explicit `user_directed_waiver` with the user's
direction, timestamp, and `ignored-by-user-direction` status. It requires valid
build pins and keeps the role wall and restricted-store handling. Use it only
when the user explicitly directs reference work without the permission record.

The permission record, counsel rules, signed records, and restricted store stay
outside the public repository. The default store path is
`~/.local/share/c41-reference-store`; `C41_REFERENCE_STORE` overrides it for
explicit operator use. The store uses owner-only directories and files.

## Harness

`reference/harness/` is a Python 3 standard-library harness. It validates strict
JSON, manifests, gate records, build pins, and matrix coverage; protects the
restricted store; captures REA status snapshots; generates deterministic
synthetic probes; and runs export-matrix rows under an approved or waived gate.
Run its unit tests without touching a real store:

```sh
python3 -m unittest discover -s reference/harness/tests -t reference/harness -v
```

Create the private store and capture the current REA session:

```sh
python3 reference/harness/c41ref.py init-store
python3 reference/harness/c41ref.py capture-rea
```

Write or inspect a candidate gate record:

```sh
python3 reference/harness/c41ref.py init-gate-candidate --snapshot REA_SNAPSHOT_PATH
python3 reference/harness/c41ref.py validate-gate GATE_RECORD_PATH
```

Generate synthetic probes and write their catalog under the output directory:

```sh
python3 reference/harness/c41ref.py generate-probes --output PROBE_DIRECTORY
```

Validate a build pin or manifest:

```sh
python3 reference/harness/c41ref.py validate-build-pin BUILD_PIN_PATH
python3 reference/harness/c41ref.py validate-manifest MANIFEST_PATH
```

The manifest writer refuses reference manifests and restricted outputs unless
the gate record validates as approved or waived and matches the target store.

`lightroom_driver.py` and `lightroom_plugin/` run a managed Lightroom Classic
import, develop, and export job for one matrix row. `pv6_matrix.py` builds the
PV6 reference matrix from the probe catalog and records unavailable cells with
evidence hashes. `reference_metrics.py` summarizes stored outputs into probe,
tone, patch, and banding metrics without copying restricted renders out of the
store.

## Manifest

Every probe run, chart capture, reference export, specification, and
implementation handoff uses [manifest.schema.json](manifest.schema.json). Each
manifest records the REA version, tool versions, REA status report hash,
operator, permission reference, app build, environment including the license
environment, input and settings hashes, outputs, and restricted-store path. Vary
one matrix row per export and record the row in the manifest.

## Probes and captures

Reference probes cover:

- synthetic 16-bit TIFF and matching linear DNG pairs with known sample values;
- ramps, gradients, and strong selective color edits for banding;
- highlight, shadow, noise, edge, and fine-detail probes;
- resolved geometry, crop, and perspective targets;
- ColorChecker and other chart captures under controlled, recorded lighting;
- owned film-scan samples with recorded stock, scanner profile, and capture
  metadata.

The synthetic generator creates matching 16-bit TIFF and linear DNG files with
fixed metadata and hashes. The linear DNG IFD sets `NewSubFileType=0`, which
Camera Raw requires for the raw IFD. Lightroom Classic 15.5.1 accepted the
generated probes in the private reference store. Follow
[chart-capture.md](chart-capture.md) for physical captures. Record the chart
type, illumination, camera or scanner settings, white balance, and capture
software for every capture. Store restricted reference renders in the approved
store and keep only hashes or approved fixtures in the repository.

## Build pins

Pin each licensed ACR build with [build-pin.schema.json](build-pin.schema.json).
A pin records the exact app name, version, and build; process versions;
operating system, GPU, color settings, and license environment; verification;
and exposed controls. Enumerate controls before running exports.

## Export matrix

Start from the formats, color spaces, bit depths, embedded-profile choices,
sample layouts, resize rules, sharpening choices, noise reduction choices, auto
tone choices, lens correction choices, and process versions exposed by each
pinned ACR build. Record every row in the manifest and record any missing matrix
cell in [matrix-coverage.schema.json](matrix-coverage.schema.json). Follow
[export-matrix.md](export-matrix.md).

## Templates and schemas

- [manifest.schema.json](manifest.schema.json): export, capture, specification,
  and handoff manifest schema.
- [gate-record.schema.json](gate-record.schema.json): candidate, approved, and
  waived Phase 0 gate records.
- [build-pin.schema.json](build-pin.schema.json): pinned ACR build and platform
  records.
- [matrix-coverage.schema.json](matrix-coverage.schema.json): exported and
  unavailable matrix rows.
- [specification-template.md](specification-template.md): written behavioral
  specification handed across the clean-room wall.
- [handoff-checklist.md](handoff-checklist.md): implementation handoff gate.
- [pv6-reference.md](pv6-reference.md): PV6 rendering specification observed
  from Lightroom Classic 15.5.1.
- [chart-capture.md](chart-capture.md): controlled chart and scan capture
  procedure.
- [export-matrix.md](export-matrix.md): export-matrix row procedure.

# Specification: `[stage or behavior]`

- Spec ID:
- Permission reference:
- Counsel rule version:
- REA version and status report hash:
- Reference build and OS:
- Approved fixture hashes:

## Scope

Describe the behavior this specification defines and what it excludes.

## Inputs and domains

State the input color space, range, precision, encoding, and geometry for each
probe and fixture. Record the process version `crs:ProcessVersion="15.4"` for
every PV6 render.

## Observed behavior

State the behavior per stage in the plan order: input profile, film inversion,
white balance, base tone, curves, color operations, mixers, detail, noise,
effects, optics, local adjustments, geometry, proof, and output. For each stage,
state its input domain, range behavior, rounding rule, and dependency order.

## Numeric contract

List the tolerances and metric limits:

- CIEDE2000 patch error;
- tone error in stops by zone;
- ramp smoothness and banding step limits;
- gamut and hue shift;
- aligned luminance and chroma differences.

## Invariants and failure cases

List process-version blocking, unsupported-field preservation, clipping rules,
cancellation, corrupt inputs, and deterministic rounding.

## Approved fixtures

List the fixture manifest IDs and hashes. State which files are public or
restricted.

## Implementation tests

Name the tests and gates that prove the behavior. Note any probe that cannot
run yet and why.

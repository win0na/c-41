# Chart capture procedure

Capture own chart and film-scan inputs for PV6 reference work. Run the capture
under the approved permission, counsel rules, and restricted store. Do not use
Adobe sample files or downloaded chart images.

## Before capture

1. Confirm the target is owned or licensed for reference use.
2. Confirm the private gate record is approved or waived and names the
   restricted store.
3. Record the chart type, illumination, device, and capture software.
4. Select camera or scanner settings that avoid clipped patches and visible
   sharpening.

## Capture

1. Place the target on a flat, matte surface and exclude reflections.
2. Light the target evenly and record the light source and color temperature.
3. Set white balance from the intended illuminant and record the setting.
4. Capture full-resolution frames with the lens corrections, noise reduction,
   and sharpening settings recorded as used.
5. For film scans, record the stock, scanner profile, scan resolution, bit
   depth, and whether an infrared channel is present.
6. Inspect the capture for clipping, glare, motion blur, and color cast.

## Record

1. Write the original capture to the restricted store with private permissions.
2. Hash the capture and keep only the hash in tracked records unless counsel
   approves the fixture for release.
3. Create a manifest with kind `capture` from
   [manifest.schema.json](manifest.schema.json).
4. Fill `input.capture` with the chart, illumination, device, settings, and
   capture notes recorded before and during capture.
5. Record white balance and capture software in `input.capture.notes`.
6. Record the restricted store path, operator, permission reference, counsel
   rule version, and REA status report hash.

Stop when the gate record is neither approved nor waived, the store is not
private, or the manifest cannot name every capture setting and hash.

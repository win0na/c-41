# Export matrix procedure

Enumerate the controls exposed by each pinned ACR build before running exports.
Pin Camera Raw 15.4 and the shipping 19.x build with
[build-pin.schema.json](build-pin.schema.json) using exact build numbers,
operating system, GPU, color settings, and license environment.

For every reference export, record a matrix row with:

- build ID, input probe or capture hash, and manifest ID;
- process version, normally `crs:ProcessVersion="15.4"` for PV6;
- output format, color space, bit depth, embedded-profile choice, and sample
  layout;
- resize and output-sharpening settings;
- noise reduction, auto tone, lens correction, and geometry settings;
- the exact driver command and REA session evidence;
- output file hash, byte length, and restricted-store path.

Vary one row per export. Keep the canonical settings hash with the row so a
reviewer can replay the row without opening the restricted output.

## Driver

Run matrix rows through `reference/harness/c41ref.py matrix-run` under an
approved or waived gate record. The command accepts a JSON matrix with one build
ID and a list of rows. Each available row supplies an input file, a settings
object, an output format, and a unique safe row ID. Each unavailable row
supplies the cell, reason, check, and evidence hash or evidence path.

Pass `--command` as the final option. Its value is an argv template with the
placeholders below. On WSL with Lightroom Classic running on Windows, use
`reference/harness/lightroom_driver.py` inside the template. The driver copies
the input to the Windows work tree, writes a Lua job for the plugin in
`reference/harness/lightroom_plugin/`, waits for the export, and copies the
rendered file back to `<output>`. The plugin watches `C:/c41ref` by default.
`C41_LIGHTROOM_WINDOWS_ROOT` and `C41_LIGHTROOM_WSL_ROOT` override the driver
paths only when the installed plugin copy uses the same `WORK_ROOT`.

The `--command` argv template uses these placeholders: `<input>`, `<settings>`,
`<output>`, `<row>`, `<row_id>`, `<build_id>`, `<cell>`, and `<output_dir>`.
The driver substitutes each argv element without a shell, requires a successful
exit and one output file, stores the output exclusively in the restricted
store, and writes one manifest per available row. A candidate gate fails before
any store write.

## Missing cells

If a pinned build does not expose a row, record the missing cell and the check
used to establish that in the matrix coverage record. Validate every record
against [matrix-coverage.schema.json](matrix-coverage.schema.json). Exported
rows reference their manifest ID and output hash; unavailable rows carry the
reason, check, and evidence hash.

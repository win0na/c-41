# Export matrix procedure

Enumerate the controls exposed by each pinned ACR build before running exports.
Pin Camera Raw 15.4 and the shipping 19.x build with exact build numbers,
operating system, GPU, color settings, and license environment.

For every reference export, record a matrix row with:

- input probe or capture hash and manifest ID;
- process version, normally `crs:ProcessVersion="15.4"` for PV6;
- output format, color space, bit depth, embedded-profile choice, and sample
  layout;
- resize and output-sharpening settings;
- noise reduction, auto tone, lens correction, and geometry settings;
- the exact driver command and REA session evidence;
- output file hash, byte length, and restricted-store path.

Vary one row per export. Keep the settings hash with the row so a reviewer can
replay the row without opening the restricted output. If a pinned build does not
expose a row, record the missing cell and the check used to establish that.

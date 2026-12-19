# Acquire: Screenshot & Clipboard (v1.58)

## Screenshot

**File → Acquire → Screenshot…**

Uses the first available tool:

1. `spectacle -b -n -o <tmp.png>`
2. `gnome-screenshot -f <tmp.png>`
3. `grim <tmp.png>`
4. `scrot <tmp.png>`

- Arguments separated, no shell
- Temporary PNG in the temp directory
- Then `load_image` and a **new tab**
- If a tool is missing or returns no image: status/error message with an
  installation hint, no panic
- Temp PNG is cleaned up

## From Clipboard

**File → Acquire → From Clipboard**

- arboard image → straight RGBA
- Build surface/document → new tab
- Without an image or clipboard access, a clean error status

## Tests

- Command resolver/priority/separate arguments (no injection)
- RGBA→surface including alpha/size/bounds validation
- Temp path, error paths, clipboard errors headless

## SANE Scanner (v1.75)

**File → Acquire → Scanner…**

- DPI: 75 / 150 / 300 / 600 (default 300)
- Runs `scanimage`:
  `scanimage --format=png --output-file <tmp.png> --resolution <dpi>`
  - Separate arguments, no shell
- Checks exit code and PNG signature
- Temp PNG is removed in every case
- Success → `load_image` + **new tab**, name "Scan"
- Missing `scanimage`: hint about **sane-utils**/scanner setup
- Errors without panic

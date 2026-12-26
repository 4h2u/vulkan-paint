<p align="center">
  <img src="assets/vpaint.png" width="132" alt="Vulkan Paint logo">
</p>

<h1 align="center">Vulkan Paint</h1>

<p align="center">
  <strong>A native, GPU-accelerated image editor for Linux — built in Rust with Vulkan.</strong>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-2.0-or-later" src="https://img.shields.io/badge/license-GPL--2.0--or--later-2f7d6d"></a>
  <img alt="Rust" src="https://img.shields.io/badge/rust-1.98.1-orange">
  <img alt="Backend" src="https://img.shields.io/badge/backend-wgpu%20%2F%20Vulkan-6d4aff">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Linux-2b3440">
  <img alt="Status" src="https://img.shields.io/badge/status-v0.1%20MVP-4b5563">
</p>

Vulkan Paint (`vpaint`) is a Paint.NET-inspired raster editor with a native egui/eframe interface and a wgpu/Vulkan compositor. It is a from-scratch Rust project: no Paint.NET code is linked or redistributed. Paint.NET served as a behavioral and architectural reference only.

---

## Why Vulkan Paint?

- **GPU-first compositing** — layers, groups, 21 blend modes and adjustment layers are composited on Vulkan through WGSL compute shaders.
- **A complete little workshop** — painting, retouching, selections, text, paths, masks, effects and Line Art in one editor.
- **Paint.NET-style workflow** — multi-document tabs, clipboard semantics, undo history, effects with live previews and keyboard shortcuts.
- **Designed for Linux desktops** — X11/Wayland, local install script, desktop integration, AppImage/Flatpak/Arch packaging scripts.
- **Extensible by design** — a native effect-plugin ABI, a bundled **ASCII Wake** top-level preview menu, portable mode, and optional external tools such as `img2webp` and G'MIC.

![Vulkan Paint editor showing a painted portrait, layer controls, color palette and selection settings](assets/vpaint-screenshot.jpg)

## Highlights

### Paint and retouch

- **33 tools**, including Brush, Eraser, Pencil, Fill, Gradient, Clone Stamp, Recolor, **Healing**, **Liquify**, Smudge, Blur/Sharpen, Dodge/Burn, Eyedropper, text, shapes, Crop, Zoom/Pan and Move.
- Brush presets with radius, hardness, opacity, spacing, flow, airbrush and velocity-based dynamics.
- Selection tools: rectangle, ellipse, lasso, Magic Wand, transform, feather, combine modes and selection masks.
- Path tool and **Text on Path**, rasterized with stroke and text controls.
- Guides and a measurement tool with snapping, angle snap and pixel/centimetre units.

### Layers, masks and compositing

- Layer groups, visibility, opacity and **21 blend modes** with CPU/GPU parity tests.
- **Layer masks**: mask from selection, enable/invert/delete, density, feather and brush/eraser mask editing.
- **Non-destructive adjustment layers**: Brightness/Contrast, Levels, Threshold, Hue/Saturation, Exposure and Curves.
- Free transform with move/scale/rotate handles, shear, perspective, interpolation and pixel snapping.
- Image operations: crop, rotate/flip, resize, canvas size, layer transforms and flatten/merge.

### Effects and Line Art

- **99 effects** across Color, Tone, Blur, Photo, Stylize, Glitch, **Dither**, **Line Art**, Distort and Render; 15 are currently CPU-only.
- Dedicated **Line Art** category: XDoG Ink, Sobel Lines, Hatching, Contour, Pencil Sketch and Ink Sketch.
- Effect dialogs with parameters, presets, live preview, selection masking and Undo.
- Effects include curves, levels, color balance, highlights/shadows, Gaussian/motion/radial/zoom blur, median, surface blur, sharpen, vignette, drop shadow, glow, oil paint, noise, clouds, fractals and more.

### Workflow

- Multi-document tabs, separate histories, dirty prompts and **Save under new name** (`name(1).png`).
- Undo/Redo with labels, jump-to-state history and memory limits.
- Paint.NET-style clipboard: Cut/Copy/Paste, Paste into new layer/image, Copy Merged and selection clipboard.
- **Batch processing** for folders, **animation timeline** frames with GIF export (animated WebP via optional `img2webp`).
- **Color management**: ICC/display profile settings, softproof target, rendering intents and PNG ICC embedding.
- **ORA/PSD import**: ORA layers (read-only), PSD basic composite (Raw/PackBits).
- **Image formats**: PNG/JPEG/WebP/AVIF/JXL/DDS/TIFF/TGA/QOI/PDN3, PDF print/export and `.vpaint` project files.
- Print, screenshot/clipboard acquisition, SANE scanner acquisition and a desktop thumbnailer.
- Optional external **G'MIC** command integration; never linked or bundled.
- Portable mode, single-instance socket, crash logs and local installation.

### Interface

- Sakura, Dark and Light themes with a configurable accent color, UI font selector and custom TTF/OTF fonts.
- **Vector zoom** in the Settings sidebar/dialog: optional **Smooth** bicubic image magnification or **Vectorize** edge-directed display reconstruction. It never changes UI scale, document pixels, tools, or canvas zoom/pointer mapping.
- **Docked**, **Floating** and **Radial (experimental)** window designs.
- Radial tool, history, colors, layers and settings menus with curved labels, hotkeys and drag-to-move/resize panels.
- Configurable toolbars, panels and settings; keyboard shortcuts documented in-app.

## Screenshots

The project icon is included at [`assets/vpaint.png`](assets/vpaint.png). More screenshots and the complete feature matrix are maintained in [`docs/`](docs/).

## Install

### Requirements

- Linux x86_64
- Rust **1.98.1** (pinned in `rust-toolchain.toml`; `./install.sh` fetches it user-local if missing)
- C linker (`cc`/`gcc`/`clang`, e.g. `build-essential`)
- Vulkan loader and a working Vulkan ICD (tested with AMD RADV; wgpu backend is Vulkan; system package)
- X11 or Wayland session
- Optional: `libjxl` CLI (`cjxl`/`djxl`), `avifenc`, `img2webp`, G'MIC, CUPS (`lp`), `scanimage`, screenshot tools

### Build and run

```bash
cargo build --release -p vpaint-app
./target/release/vpaint
./target/release/vpaint image.png
./target/release/vpaint --version
./target/release/vpaint --no-detach   # keep the terminal attached for debugging
```

When started from a terminal, vpaint detaches itself into a new session so the
shell prompt returns and closing the terminal does not stop the editor. Desktop
launchers (no TTY) are unaffected. Use `--no-detach` or `VPAINT_NO_DETACH=1` to
keep stdout/stderr attached.

The editor uses the Vulkan backend explicitly. If no Vulkan adapter is available it reports the problem instead of silently switching to a different display backend.

### Install for the current user

One command builds the current source and installs it locally — no root access or `/usr` changes are required:

```bash
./install.sh
```

The installer fetches missing Cargo crates with `--locked`; if Rust/Cargo is missing, it installs the pinned toolchain user-local through a version-pinned `rustup-init` whose SHA-256 is stored in the repository. System packages (C compiler, Vulkan loader) are checked and reported, never installed with `sudo`; the Vulkan check covers the loader, while a usable ICD/GPU driver is verified when the app starts. Useful variants:

```bash
./install.sh --run                 # install, then start vpaint
./install.sh --no-build            # install an already-built release binary
PREFIX=/path/to/prefix ./install.sh
./install.sh --uninstall           # remove installed files again
```

`scripts/install-local.sh` remains available for direct/local-prefix installs. By default the installer places:

| Item | Location |
|---|---|
| Binary | `~/.local/lib/vpaint/vpaint` + symlink `~/.local/bin/vpaint` |
| Icon | `~/.local/share/icons/hicolor/scalable/apps/vpaint.svg` |
| Desktop entry | `~/.local/share/applications/vpaint.desktop` |
| MIME type | `~/.local/share/mime/packages/vpaint.xml` |

Use a custom prefix with `PREFIX=/path ./install.sh`; uninstall with `./install.sh --uninstall`.

### Update a git checkout

Prebuilt release tarballs are published on GitHub Releases; the git-checkout updater still builds from this checkout rather than downloading release assets. From a clean checkout:

```bash
./update.sh                        # fetch origin, fast-forward, rebuild, install
./update.sh --check                # compare installed commit with source/upstream; no build
./update.sh --no-pull              # install the current checkout without fetching
./update.sh --force                # rebuild even if the install marker matches
./update.sh --rollback             # restore the previous regular-file binary
./update.sh --run                  # start vpaint after a successful update
PREFIX=/path/to/prefix ./update.sh
```

`./update.sh` refuses to run as root, refuses a dirty work tree, and will not reset, stash, or force-pull. It calls `./install.sh` (locked Cargo fetch/build, no sudo). Settings in `~/.config/vpaint/settings.json` are left untouched. The previous binary is kept at `$PREFIX/lib/vpaint/vpaint.prev`, and `$PREFIX/lib/vpaint/installed.marker` records the installed commit. This only works in a git checkout; a copied binary, tarball, AppImage, or Flatpak install is not updated by downloading a release. Quit any running `vpaint` before updating; a running process keeps the old binary inode until it exits. If the install was made from a git checkout, the installer records that checkout and installs an updater helper beside the binary. vpaint runs that helper with `--check` in the background at startup and shows a dismissible “Update available” banner when the check reports `update-available` (for example, the recorded checkout has a newer commit than the installed binary, or upstream has advanced). The banner’s **Update** button runs the installed updater in the background; save your work and restart vpaint after it reports success. It never installs automatically; dirty, detached, or diverged checkouts may report a state that the updater will refuse to install. Exit status: `0` means success, already up to date, or a completed check (read the `status:` line; an available update is not an error); `1` is an operational failure; `2` is a usage error. `scripts/test-update.sh` checks the updater without building or installing into the real prefix.

## Linux-Installation

`./install.sh` builds the release binary and installs into `$PREFIX` (default `~/.local`): binary `lib/vpaint/vpaint` with symlink `$PREFIX/bin/vpaint`, desktop file `share/applications/vpaint.desktop` (`Exec=vpaint %F`), and MIME package `share/mime/packages/vpaint.xml` (`application/x-vpaint`). Remove it with `./install.sh --uninstall`. To update that install from a git checkout, use `./update.sh` (see above). It does not download release assets.

The audio visualizer is documented in [`docs/AUDIO-VISUALIZER.md`](docs/AUDIO-VISUALIZER.md).

Packaging helpers live in [`scripts/`](scripts/): AppImage, Flatpak, Arch package and release tarball. See [`docs/PACKAGING.md`](docs/PACKAGING.md).

## Quick controls

| Input | Action |
|---|---|
| **B** / **E** / **M** / **F** / **I** | Brush / Eraser / Move / Fill / Eyedropper |
| **S** | Clone Stamp (or shortcut group) |
| **T** | Text |
| **G** | Gradient |
| **W** | Magic Wand |
| **U** / **O** / **L** | Shape tools |
| **Ctrl+Z** / **Ctrl+Shift+Z** / **Ctrl+Y** | Undo / Redo |
| **Ctrl+S**, **Ctrl+Shift+S**, **Ctrl+O**, **Ctrl+N** | Save / Save As / Open / New |
| **Ctrl+C**, **Ctrl+X**, **Ctrl+V** | Copy, Cut, Paste |
| **Ctrl+Shift+V**, **Ctrl+Alt+V**, **Ctrl+Shift+C** | Paste into new layer, new image, Copy Merged |
| **Ctrl+Tab**, **Ctrl+1…9** | Switch tabs / tab by number |
| **F5–F9** | Toggle Tools, History, Layers, Colors, Settings |
| **Ctrl+Mouse wheel** | Zoom at cursor |
| **Middle drag** / wheel | Pan |
| **Esc** | Cancel in-progress paths, selections, measurement, dialogs and strokes |

The full shortcut reference is in [`docs/HOTKEYS.md`](docs/HOTKEYS.md).

## Architecture

```
Image file ──vpaint-io──▶ Document (vpaint-core, CPU source of truth)
                              │  layers, masks, groups, adjustments
                              ▼
                    GpuEngine::composite(doc)
                              │  WGSL compute, Vulkan
                              ▼
                    Rgba8UnormSrgb display texture
                              │  egui_wgpu native texture
                              ▼
                         egui canvas
```

| Crate | Responsibility |
|---|---|
| `vpaint-core` | Document, layers, masks, selections, history, brushes, blend modes, tools, effects, Line Art algorithms |
| `vpaint-gpu` | wgpu/Vulkan compositor, uploads, ping-pong buffers, WGSL shaders |
| `vpaint-io` | Image/project I/O, ORA/PSD import, animation frames, color data, limits and atomic writes |
| `vpaint-color` | ICC/color conversion |
| `vpaint-plugin` | Native effect plugin ABI |
| `vpaint-app` | eframe/egui editor, canvas, panels, dialogs, actions and radial menus |
| `plugins/vpaint-plugin-sepia` | Example ABI v1 effect plugin |
| `plugins/vpaint-plugin-v2-preview` | Example ABI v2 plugin with typed controls and live preview |

More details: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Testing

```bash
cargo test -p vpaint-app
cargo test --workspace
cargo test --manifest-path tests/qa/Cargo.toml
```

Current verification includes **335 passing app tests**, green workspace tests, QA tests, and release/install checks. Headless GPU checks are available through `scripts/headless-gpu-check.sh` and `scripts/test-all.sh`.

## Known limitations (v0.1 MVP)

These are deliberate, documented MVP boundaries — not hidden behavior:

- Batch processing is synchronous with one effect per run; there is no mid-run cancel or chain editor yet.
- Animation frames are session-only and not stored in `.vpaint`; animated WebP export requires external `img2webp`.
- PSD import is a basic composite reader, not an editable PSD layer importer. ORA import is read-only.
- Free-transform perspective uses parameter controls rather than four independently draggable corner handles.
- Healing and content-aware fill are deterministic pixel algorithms, not generative AI.
- Adjustment layers use GPU pointwise/scratch/blend passes with CPU parity tests. ICC softproof remains a CPU color-conversion overlay.
- PDN export bakes masks, adjustments and the new blend modes to a Normal composite.
- G'MIC is an optional external GPL program; it is not linked or bundled.
- The `.cube` 3D LUT effect runs on the GPU effect path with trilinear lookup, preserves alpha and falls back to the CPU reference if the device is unavailable. Sizes stay 2–4; larger files are rejected.
- Vector zoom's **Vectorize** mode is a Scale2x/AdvMAME2x-style raster approximation, not SVG/contour tracing. It reconstructs hard diagonal edges from exact colour neighbours; photographic gradients do not gain new detail. The 2x/4x/8x cache is capped at 64 MiB of RGBA pixels and falls back to ordinary filtering above that limit. Smooth uses cached Catmull-Rom bicubic upscaling; the ordinary GPU display path already uses linear filtering.

## Documentation

- [Formats](docs/FORMATS.md) · [Effects](docs/EFFECTS.md) · [Blend modes](docs/BLEND-MODES.md) · [Hotkeys](docs/HOTKEYS.md)
- [Selection tools](docs/SELECTION-TOOLS.md) · [Shapes and text](docs/SHAPES-TEXT.md) · [Layer groups](docs/LAYER-GROUPS.md) · [Layer properties](docs/LAYER-PROPERTIES.md)
- [Color management](docs/COLOR-MANAGEMENT.md) · [Packaging](docs/PACKAGING.md) · [Plugins](docs/PLUGINS.md)

## License

Vulkan Paint is free software licensed under the **GNU General Public License v2.0 or later (GPL-2.0-or-later)**. See [`LICENSE`](LICENSE) for the full license text.

The Sakura Editorial illustration assets in [`assets/`](assets/) originate from the author's ASCII Wake project and are covered by the same GPL-2.0-or-later terms; see [`assets/LICENSES.txt`](assets/LICENSES.txt). Third-party dependencies and font assets are listed in [`THIRD-PARTY.md`](THIRD-PARTY.md).

## Credits

- Built with [Rust](https://www.rust-lang.org/), [egui/eframe](https://github.com/emilk/egui) and [wgpu](https://wgpu.rs/).
- Paint.NET 5.x serves as a behavioral and architectural reference; no Paint.NET code is included.
- **my lord and saviour ai** — for making this project possible.
- Bundled fonts: Lato, DejaVu Sans and Shippori Mincho; see their license files under [`assets/`](assets/).
- Effects, ORA/PSD readers, color management and optional external tools follow their respective open-source ecosystems; G'MIC remains a separate external program.

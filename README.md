<p align="center">
  <img src="assets/vpaint.png" width="120" alt="Vulkan Paint logo">
</p>

<h1 align="center">Vulkan Paint</h1>

<p align="center">
  <strong>Native, GPU-accelerated image editor for Linux — Rust + Vulkan.</strong>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-2.0-or-later" src="https://img.shields.io/badge/license-GPL--2.0--or--later-2f7d6d"></a>
  <img alt="Rust" src="https://img.shields.io/badge/rust-1.98.1-orange">
  <img alt="Backend" src="https://img.shields.io/badge/backend-wgpu%20%2F%20Vulkan-6d4aff">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Linux-2b3440">
</p>

Vulkan Paint (`vpaint`) is a Paint.NET-inspired raster editor with an egui interface and a wgpu/Vulkan compositor. It is written from scratch in Rust; no Paint.NET code is included. Paint.NET is a behavioral/architectural reference only.

![Vulkan Paint editor](assets/vpaint-screenshot.jpg)

## Install & run

**Prebuilt release (Linux x86_64):** download the latest tarball from [GitHub Releases](https://github.com/4h2u/vulkan-paint/releases), extract it, and run `bin/vpaint`:

```bash
tar -xzf vpaint-<version>-x86_64-linux.tar.gz
./vpaint-<version>-x86_64-linux/bin/vpaint image.png
```

**From source (user-local install, no root):**

```bash
git clone https://github.com/4h2u/vulkan-paint.git
cd vulkan-paint
./install.sh          # builds release and installs to ~/.local
./install.sh --run    # install, then start
vpaint
```

`./install.sh` keeps everything under `~/.local` (binary in `~/.local/lib/vpaint`, launcher in `~/.local/bin`, icon/desktop/MIME files under `~/.local/share`). It checks system prerequisites and reports missing packages; it never uses `sudo`. Useful variants:

```bash
./install.sh --no-build          # install an already-built release binary
PREFIX=/path/to/prefix ./install.sh
./install.sh --uninstall
```

For a direct build without installing:

```bash
cargo build --release -p vpaint-app
./target/release/vpaint
```

## Linux-Installation

`./install.sh` (or the lower-level `scripts/install-local.sh`) installs into `$PREFIX` (default `~/.local`):

- Binary: `$PREFIX/lib/vpaint/vpaint`, symlink `$PREFIX/bin/vpaint`
- Desktop entry: `$PREFIX/share/applications/vpaint.desktop` (`Exec=vpaint %F`)
- MIME package: `$PREFIX/share/mime/packages/vpaint.xml` (`application/x-vpaint`)
- Icon and updater helper under `$PREFIX/share` and `$PREFIX/lib/vpaint`

Remove the installation with `./install.sh --uninstall`.

### Requirements

- Linux x86_64, X11 or Wayland
- Working **Vulkan** loader + ICD/driver (the app explicitly uses Vulkan; no silent fallback)
- To build: Rust **1.98.1** (pinned in `rust-toolchain.toml`; `./install.sh` fetches it user-local if needed), C linker, `pkg-config`, Fontconfig, libdav1d and Vulkan development/runtime packages
- Optional: `img2webp`, `avifenc`, `cjxl`/`djxl`, G'MIC, CUPS/`lp`, `scanimage`, screenshot tools

On Debian/Ubuntu-like systems the build dependencies are typically:

```bash
sudo apt install build-essential pkg-config libfontconfig1-dev libdav1d-dev libvulkan1 mesa-vulkan-drivers
```

Started from a terminal, `vpaint` detaches so the shell returns and closing the terminal does not stop the editor. Use `--no-detach` or `VPAINT_NO_DETACH=1` to keep logs attached.

## Update

**Git checkout:** prebuilt release tarballs are published on GitHub Releases, but the updater builds from the checkout instead of downloading assets:

```bash
./update.sh                # fetch, fast-forward, rebuild, reinstall
./update.sh --check        # compare installed/source/upstream; no build
./update.sh --no-pull      # reinstall the current checkout
./update.sh --rollback     # restore the previous binary
./update.sh --run          # start after a successful update
```

The updater refuses dirty trees and root, never resets/stashes/force-pulls, and leaves `~/.config/vpaint/settings.json` alone. A startup banner may offer **Update**; it runs the installed updater in the background, then asks you to restart after success. It never installs automatically. A copied tarball/AppImage/Flatpak is not updated by `./update.sh`.

## Quick controls

| Input | Action |
|---|---|
| **B/E/M/F/I** | Brush / Eraser / Move / Fill / Eyedropper |
| **S/T/G/W** | Clone Stamp / Text / Gradient / Magic Wand |
| **U/O/L** | Shape tools |
| **Ctrl+Z / Ctrl+Shift+Z** | Undo / Redo |
| **Ctrl+S / Ctrl+Shift+S / Ctrl+O / Ctrl+N** | Save / Save As / Open / New |
| **Ctrl+C / Ctrl+X / Ctrl+V** | Copy / Cut / Paste |
| **Ctrl+Shift+V / Ctrl+Alt+V** | Paste into new layer / new image |
| **Ctrl+Tab / Ctrl+1…9** | Next tab / select tab |
| **F5–F9** | Toggle Tools / History / Layers / Colors / Settings |
| **Ctrl+wheel**, middle-drag | Zoom at cursor, pan |
| **Esc** | Cancel paths, selections, measurements, dialogs or strokes |

Full reference: [`docs/HOTKEYS.md`](docs/HOTKEYS.md).

## Features

- **Paint/retouch:** 33 tools including Brush, Eraser, Pencil, Fill, Gradient, Clone Stamp, Recolor, Healing, Liquify, Smudge, Blur/Sharpen, Dodge/Burn, Eyedropper, shapes, Crop, Zoom/Pan, Move, Text and Paths.
- **Selections/masks:** rectangle, ellipse, lasso, Magic Wand, transform, feather, combine modes, selection masks, layer masks and mask editing.
- **Layers/compositing:** groups, visibility/opacity, 21 blend modes, adjustment layers, free transform, resize/rotate/flip/crop/canvas operations.
- **Effects:** Color, Tone, Blur, Photo, Stylize, Glitch, Dither, Line Art, Distort and Render categories, with live previews, parameters, presets and selection masking.
- **AI Effects (Effects → AI Effects):** GPU shader **AI Upscale**, **AI Denoise** and **AI Sharpen**; **External AI Colorize** (user-configured command); **Object Eraser** and **Remove Background** (user-supplied local sidecar program + model file). Neural weights are never bundled or downloaded; no model/sidecar means a clear error, not a fake result.
- **Workflow:** multi-document tabs with separate histories, labels/undo history, clipboard semantics, batch folder processing, animation timeline/GIF export, ORA/PSD import, PNG/JPEG/WebP/AVIF/JXL/DDS/TIFF/TGA/QOI/PDN3 images, PDF print/export, `.vpaint` projects, color management and print/scan/thumbnailer integration.
- **Interface:** Sakura/Dark/Light themes, custom UI/font settings, optional vector zoom for images, docked/floating/radial window designs, plugin ABI, portable mode and single-instance support.

## Build, test and docs

```bash
cargo test -p vpaint-app
cargo test --workspace
cargo test --manifest-path tests/qa/Cargo.toml
scripts/headless-gpu-check.sh   # optional, needs a Vulkan driver
```

Project layout: `vpaint-core` (document/tools/effects), `vpaint-gpu` (wgpu/Vulkan compositor and shaders), `vpaint-io` (formats/projects), `vpaint-color` (ICC/color), `vpaint-plugin` (plugin ABI), `vpaint-app` (egui editor). See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

Docs: [Formats](docs/FORMATS.md) · [Effects](docs/EFFECTS.md) · [Blend modes](docs/BLEND-MODES.md) · [Hotkeys](docs/HOTKEYS.md) · [Packaging](docs/PACKAGING.md) · [Plugins](docs/PLUGINS.md) · [Color management](docs/COLOR-MANAGEMENT.md) · [Audio visualizer](docs/AUDIO-VISUALIZER.md). Packaging helpers: AppImage, Flatpak, Arch and release tarball in [`scripts/`](scripts/).

## Notes and limitations

- **Vulkan is required**; without a usable adapter vpaint reports the problem instead of switching display backends.
- **AI neural tools are sidecar-based:** Object Eraser/Remove Background require a user-provided local program and weights; External AI Colorize is an external command. AI Upscale/Denoise/Sharpen are local shader tools. No automatic weight downloads and no `ort`/Burn runtime are linked into the editor.
- ORA import is read-only; PSD import is a basic composite reader; PDN export bakes masks/adjustments/blend modes to a Normal composite.
- Batch processing is synchronous with one effect per run; animation frames are session-only (animated WebP needs external `img2webp`).
- Vector zoom is a display approximation (cached bicubic or edge-directed upscale); it never changes document pixels or UI scale.
- G'MIC is an optional external program, not linked or bundled.

## License

Vulkan Paint is free software under the **GNU General Public License v2.0 or later**; see [`LICENSE`](LICENSE). Sakura illustration assets originate from the author's ASCII Wake project under the same terms; see [`assets/LICENSES.txt`](assets/LICENSES.txt). Third-party dependencies and fonts are listed in [`THIRD-PARTY.md`](THIRD-PARTY.md).

Built with [Rust](https://www.rust-lang.org/), [egui/eframe](https://github.com/emilk/egui) and [wgpu](https://wgpu.rs/). Bundled fonts: Lato, DejaVu Sans and Shippori Mincho.

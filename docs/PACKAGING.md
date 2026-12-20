# Linux Packaging (v1.22)

## Files

| File | Purpose |
|---|---|
| `packaging/vpaint.desktop` | Desktop entry, `Exec=vpaint %F`, icon, MIME |
| `packaging/vpaint-mime.xml` | `application/x-vpaint`, glob `*.vpaint` |
| `assets/vpaint.svg` | SVG icon (palette + brush) |
| `install.sh` | Automatic release build + user install (`--run`, `--no-build`, `PREFIX`, `--uninstall`) |
| `scripts/install-local.sh` | User install under `$PREFIX` (default `$HOME/.local`) |
| `scripts/uninstall-local.sh` | Removes only its own files |

## Installation

```bash
scripts/install-local.sh
# optional: PREFIX=/opt/vpaint scripts/install-local.sh
~/.local/bin/vpaint
scripts/install-local.sh --uninstall
```

- Binary: `$PREFIX/lib/vpaint/vpaint`, symlink `$PREFIX/bin/vpaint`
- Icon/desktop/MIME under `$PREFIX/share/...`
- `update-desktop-database`, `update-mime-database`, `gtk-update-icon-cache`,
  `xdg-mime` best effort
- No root needed; uninstall leaves foreign files untouched
- Desktop file validated with `desktop-file-validate`; XML/SVG with `xmllint`

## Verification

- QA `tests/packaging_linux.rs` 7 tests: desktop keys, MIME/SVG, `bash -n`,
  exit codes, install/uninstall in a temp prefix, foreign-file preservation, README
- Total: 590 workspace + 532 QA, 45 headless Vulkan tests

## AppImage (v1.65)

- `scripts/build-appimage.sh [--help]`
- Checks `cargo`, `linuxdeploy`, `appimagetool`
  - PATH or `LINUXDEPLOY`/`APPIMAGETOOL`
  - **No downloads**
- Builds release binary, AppDir:
  - `usr/bin/vpaint`
  - Icon, desktop, thumbnailer, `AppRun`
- Bundles libraries via linuxdeploy
- Result: `dist/VulkanPaint-x86_64.AppImage`

## MIME/Desktop

- `.vpaint` → `application/x-vpaint`
- `.pdn` → `image/x-paintdotnet`
- Additionally TGA/QOI/DDS/AVIF/JXL globs
- Desktop MimeType and thumbnailer cover the same formats

## Flatpak + AppStream (v1.67)

- `packaging/flatpak/org.vpaint.VulkanPaint.json`
  - App ID `org.vpaint.VulkanPaint`
  - Runtime/SDK `24.08`, Rust SDK extension
  - finish-args: ipc, x11/wayland, dri, home, `/run/media`,
    portal talk, `WGPU_BACKEND=vulkan`
  - Installs binary/desktop/icon/MIME/thumbnailer/metainfo
- `org.vpaint.VulkanPaint.metainfo.xml`:
  - AppStream ID, launchable, mediatypes, categories, release 0.1.0
  - Known warning: no homepage URL
- `scripts/build-flatpak.sh --help`
  - Checks `flatpak-builder`/`flatpak`/runtime/SDK/Rust extension
  - **No downloads**
  - Builds `dist/flatpak/repo`
- Installation:
  `flatpak install --user dist/flatpak/repo org.vpaint.VulkanPaint`

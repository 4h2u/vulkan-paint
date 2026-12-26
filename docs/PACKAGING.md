# Linux Packaging (v1.22)

## Files

| File | Purpose |
|---|---|
| `packaging/vpaint.desktop` | Desktop entry, `Exec=vpaint %F`, icon, MIME |
| `packaging/vpaint-mime.xml` | `application/x-vpaint`, glob `*.vpaint` |
| `assets/vpaint.svg` | SVG icon (palette + brush) |
| `install.sh` | Automatic release build + user install (`--run`, `--no-build`, `PREFIX`, `--uninstall`) |
| `update.sh` | Git-checkout updater: fetch, fast-forward only, then `install.sh` (`--check`, `--no-pull`, `--force`, `--rollback`, `--run`) |
| `scripts/install-local.sh` | User install under `$PREFIX` (default `$HOME/.local`) |
| `scripts/uninstall-local.sh` | Removes only its own files, including updater backup/marker |

## Installation

```bash
scripts/install-local.sh
# optional: PREFIX=/opt/vpaint scripts/install-local.sh
~/.local/bin/vpaint
scripts/install-local.sh --uninstall
```

- Binary: `$PREFIX/lib/vpaint/vpaint`, symlink `$PREFIX/bin/vpaint`
- Icon/desktop/MIME under `$PREFIX/share/...`
- ASCII Wake ABI v2 plugin under `$PREFIX/share/vpaint/plugins` (normal install builds and installs it)
- `update-desktop-database`, `update-mime-database`, `gtk-update-icon-cache`,
  `xdg-mime` best effort
- No root needed; uninstall leaves foreign files untouched
- Desktop file validated with `desktop-file-validate`; XML/SVG with `xmllint`

## Update (git checkout only)

`./update.sh` updates a user-local install from this git checkout. It is not a
release downloader: GitHub Releases publish the current prebuilt tarball, but
the updater builds from the checkout instead of downloading it. It fetches
`origin`, fast-forwards the current branch (master without
an upstream falls back to `origin/master`), and refuses a dirty tree. It does
not reset, stash, rebase, or force-pull, and it does not run as root.

The build goes through `./install.sh` (locked Cargo, no sudo). User settings
(`~/.config/vpaint/settings.json`) are not read or written. The previous
regular-file binary is kept at `$PREFIX/lib/vpaint/vpaint.prev`.
`$PREFIX/lib/vpaint/installed.marker` stores the version, commit, and binary
sha256. Quit a running `vpaint` before updating; it keeps the old binary inode
until the process exits. A git-checkout install also records its checkout path and installs the updater
helper beside the binary; vpaint runs that helper with `--check` in the
background at startup and shows a dismissible “Update available” banner when it
reports `update-available` (for example, the checkout is newer than the
installed binary or upstream has advanced). The banner has an **Update**
button that runs the installed updater in the background; save and restart
vpaint afterwards. It never installs automatically; dirty, detached, or diverged checkouts may report a state the
updater refuses to install.

`--check` fetches and prints a `status:` line (`up-to-date`,
`update-available`, `not-installed`, `diverged`, `ahead`) without building.
Exit `0` means the check completed, not necessarily that nothing is pending.
Exit `1` is an operational failure; exit `2` is a usage error.
`scripts/test-update.sh` covers help, a dirty tree, check/up-to-date, backup,
and rollback in a temporary git repo and prefix.

## Verification

- QA `tests/packaging_linux.rs` 9 tests: desktop keys, MIME/SVG, `bash -n`,
  exit codes, install/uninstall in a temp prefix, foreign-file preservation, README
- Workspace and QA suites plus headless Vulkan tests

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

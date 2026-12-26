# Releasing Vulkan Paint

This document describes the release process for Vulkan Paint. No files are
downloaded automatically; all tools must be available locally.

## 1. Set the Version Number

The version is defined once centrally in the workspace file:

```toml
# Cargo.toml
[workspace.package]
version = "0.1.0"
```

For a release, raise the version there (e.g. `0.1.1`), then run
`cargo build -p vpaint-app` so that `Cargo.lock` is updated.
The version number is read automatically from `Cargo.toml` by
`scripts/package-release.sh`.

## 2. Quality Assurance

Run the complete QA suite before every release:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace --no-fail-fast
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p vpaint-plugin-sepia
cargo test --manifest-path tests/qa/Cargo.toml --no-fail-fast
```

Optional (requires a Vulkan driver, runs headless):

```bash
scripts/headless-gpu-check.sh
```

In CI (GitHub Actions, `.github/workflows/ci.yml`) the same steps run
on `ubuntu-latest` with stable Rust; the headless GPU job is marked optional
(`continue-on-error`).

## 3. Build the Release Tarball

```bash
scripts/package-release.sh
```

The script builds `target/release/vpaint` (unless `SKIP_BUILD=1` is set) and
produces:

```
dist/vpaint-<version>-x86_64-linux/
├── bin/vpaint
├── README.md
├── LICENSE
├── LICENSES-thirdparty.txt
├── VERSION
└── share/
    ├── applications/vpaint.desktop
    ├── icons/hicolor/scalable/apps/vpaint.svg
    ├── mime/packages/vpaint.xml
    ├── metainfo/org.vpaint.VulkanPaint.metainfo.xml
    ├── thumbnailers/vpaint.thumbnailer
    └── doc/vpaint/{HOTKEYS,PACKAGING,PORTABLE,PLUGINS,THUMBNAILER,TABS,EFFECTS}.md
```

Additionally produced:

- `dist/vpaint-<version>-x86_64-linux.tar.gz`
- `dist/vpaint-<version>-x86_64-linux.tar.gz.sha256`

Options: `--help`, plus `DIST=…`, `VERSION=…`, `CARGO=…`, `SKIP_BUILD=1`.
The version must consist of letters, digits and `. + _ -` (no
shell injection).

## 4. Verify Checksum and Contents

```bash
cd dist
sha256sum -c vpaint-<version>-x86_64-linux.tar.gz.sha256
tar -tzf vpaint-<version>-x86_64-linux.tar.gz | head
```

The tarball contains the layout shown above under a single
directory `vpaint-<version>-x86_64-linux/`.

## 5. GitHub Releases (automated)

Pushing a version tag such as `v0.1.0` triggers `.github/workflows/release.yml`.
The workflow verifies that the tag matches the Cargo version, builds the locked
release binary, runs `scripts/package-release.sh`, verifies the tarball checksum,
and uploads the `.tar.gz` and `.sha256` as assets of that GitHub Release.
Generate release notes automatically from the commits since the previous tag.

Manual fallback: build with `scripts/package-release.sh`, verify the checksum,
then create a GitHub Release for the same tag and upload both files from `dist/`.
The tag must match the version in `Cargo.toml` (`v<version>`).

## 6. Additional Package Formats

- **AppImage**: `scripts/build-appimage.sh` → `dist/VulkanPaint-x86_64.AppImage`
  (requires `linuxdeploy` and `appimagetool` locally).
- **Flatpak**: `scripts/build-flatpak.sh` → `dist/flatpak/repo`
  (requires `flatpak-builder` and the Freedesktop runtimes 24.08).
- **Local installation**: `./install.sh` (builds release + installs to `~/.local`); `scripts/install-local.sh` remains the low-level installer.
- **Update a git checkout**: `./update.sh` fast-forwards `origin` and reinstalls through `./install.sh`. GitHub Releases publish the prebuilt release tarball, but the updater builds from the checkout rather than downloading it. See `docs/PACKAGING.md`.

## 7. License

The source tree contains the full GPL-2.0-or-later license in `LICENSE`.
The release script includes `LICENSE` and `THIRD-PARTY.md` in the tarball
and adds the third-party licenses (`assets/LICENSES.txt`, including DejaVu fonts)
as `LICENSES-thirdparty.txt`. The project is GPL-2.0-or-later; the
Sakura assets are under the same terms.

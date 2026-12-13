# Linux-Packaging (v1.22)

## Dateien

| Datei | Zweck |
|---|---|
| `packaging/vpaint.desktop` | Desktop-Eintrag, `Exec=vpaint %F`, Icon, MIME |
| `packaging/vpaint-mime.xml` | `application/x-vpaint`, Glob `*.vpaint` |
| `assets/vpaint.svg` | SVG-Icon (Palette + Pinsel) |
| `scripts/install-local.sh` | User-Install unter `$PREFIX` (Default `$HOME/.local`) |
| `scripts/uninstall-local.sh` | Entfernt nur eigene Dateien |

## Installation

```bash
scripts/install-local.sh
# optional: PREFIX=/opt/vpaint scripts/install-local.sh
~/.local/bin/vpaint
scripts/install-local.sh --uninstall
```

- Binary: `$PREFIX/lib/vpaint/vpaint`, Symlink `$PREFIX/bin/vpaint`
- Icon/Desktop/MIME unter `$PREFIX/share/...`
- `update-desktop-database`, `update-mime-database`, `gtk-update-icon-cache`,
  `xdg-mime` best effort
- kein Root nötig; Uninstall lässt fremde Dateien unangetastet
- Desktop-Datei validiert mit `desktop-file-validate`; XML/SVG mit `xmllint`

## Verifikation

- QA `tests/packaging_linux.rs` 7 Tests: Desktop-Schlüssel, MIME/SVG, `bash -n`,
  Exit-Codes, Install/Uninstall im Temp-Prefix, Fremddatei-Erhalt, README
- Gesamt: 590 Workspace + 532 QA, 45 Headless-Vulkan-Tests

## AppImage (v1.65)

- `scripts/build-appimage.sh [--help]`
- prüft `cargo`, `linuxdeploy`, `appimagetool`
  - PATH oder `LINUXDEPLOY`/`APPIMAGETOOL`
  - **keine Downloads**
- baut Release-Binary, AppDir:
  - `usr/bin/vpaint`
  - Icon, Desktop, Thumbnailer, `AppRun`
- bundelt Bibliotheken via linuxdeploy
- Ergebnis: `dist/VulkanPaint-x86_64.AppImage`

## MIME/Desktop

- `.vpaint` → `application/x-vpaint`
- `.pdn` → `image/x-paintdotnet`
- zusätzlich TGA/QOI/DDS/AVIF/JXL-Globs
- Desktop-MimeType und Thumbnailer decken dieselben Formate ab

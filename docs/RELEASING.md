# Releasing Vulkan Paint

Dieses Dokument beschreibt den Release-Ablauf für Vulkan Paint. Es werden
keine Dateien automatisch heruntergeladen; alle Werkzeuge müssen lokal
vorhanden sein.

## 1. Versionsnummer setzen

Die Version steht einmal zentral in der Workspace-Datei:

```toml
# Cargo.toml
[workspace.package]
version = "0.1.0"
```

Für ein Release die Version dort erhöhen (z. B. `0.1.1`), danach
`cargo build -p vpaint-app` ausführen, damit `Cargo.lock` aktualisiert wird.
Die Versionsnummer wird von `scripts/package-release.sh` automatisch aus
`Cargo.toml` gelesen.

## 2. Qualitätssicherung

Vor jedem Release die komplette QA-Suite ausführen:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace --no-fail-fast
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p vpaint-plugin-sepia
cargo test --manifest-path tests/qa/Cargo.toml --no-fail-fast
```

Optional (benötigt Vulkan-Treiber, läuft headless):

```bash
scripts/headless-gpu-check.sh
```

Bei CI (GitHub Actions, `.github/workflows/ci.yml`) laufen dieselben Schritte
auf `ubuntu-latest` mit stable Rust; der Headless-GPU-Job ist als optional
(`continue-on-error`) markiert.

## 3. Release-Tarball bauen

```bash
scripts/package-release.sh
```

Das Skript baut `target/release/vpaint` (außer `SKIP_BUILD=1` ist gesetzt) und
erzeugt:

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
    └── doc/vpaint/{HOTKEYS,PACKAGING,PORTABLE,PLUGINS,THUMBNAILER,TABS,EFFECTS,API-CONTRACT}.md
```

Zusätzlich entstehen:

- `dist/vpaint-<version>-x86_64-linux.tar.gz`
- `dist/vpaint-<version>-x86_64-linux.tar.gz.sha256`

Optionen: `--help`, sowie `DIST=…`, `VERSION=…`, `CARGO=…`, `SKIP_BUILD=1`.
Die Version muss aus Buchstaben, Ziffern und `. + _ -` bestehen (keine
Shell-Injection).

## 4. Checksumme und Inhalt prüfen

```bash
cd dist
sha256sum -c vpaint-<version>-x86_64-linux.tar.gz.sha256
tar -tzf vpaint-<version>-x86_64-linux.tar.gz | head
```

Der Tarball enthält das oben gezeigte Layout unter einem einzigen
Verzeichnis `vpaint-<version>-x86_64-linux/`.

## 5. Weitere Paketformate

- **AppImage**: `scripts/build-appimage.sh` → `dist/VulkanPaint-x86_64.AppImage`
  (benötigt `linuxdeploy` und `appimagetool` lokal).
- **Flatpak**: `scripts/build-flatpak.sh` → `dist/flatpak/repo`
  (benötigt `flatpak-builder` und die Freedesktop-Runtimes 24.08).
- **Lokale Installation**: `scripts/install-local.sh` (Default `~/.local`).

## 6. Lizenz

Der Quellbaum enthält derzeit keine vollständigen Lizenztexte. Das Release-
Skript übernimmt eine vorhandene `LICENSE`/`LICENSE-MIT`/`LICENSE-APACHE`
Datei; fehlt sie, wird eine kurze Dual-Lizenz-Notiz (`MIT OR Apache-2.0`)
erzeugt und die Drittanbieter-Lizenzen (`assets/LICENSES.txt`, u. a.
DejaVu-Schriften) als `LICENSES-thirdparty.txt` beigelegt. Vor einem
öffentlichen Release sollten vollständige `LICENSE`-Dateien im Repository
ergänzt werden.

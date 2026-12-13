# Thumbnailer (v1.62)

## CLI

```bash
vpaint --thumbnail <input> <output.png> <size>
```

- lädt Bild oder `.vpaint`/`.pdn`
- komponiert sichtbare Layer
- skaliert bilinear auf maximal `size` px (16…1024, Seitenverhältnis)
- schreibt PNG atomar
- Exit 0/1, keine GUI, kein Single-Instance-Socket
- `--help` listet den Modus

## Desktop-Integration

`packaging/vpaint.thumbnailer` (GNOME/KDE Tumbler):

```ini
[Thumbnailer Entry]
TryExec=vpaint
Exec=vpaint --thumbnail %i %o %s
MimeType=image/png;...;application/x-vpaint;image/x-paintdotnet;
```

`scripts/install-local.sh` installiert nach
`$PREFIX/share/thumbnailers/vpaint.thumbnailer` (0644);
`scripts/uninstall-local.sh` entfernt die Datei wieder.
MimeTypes: PNG/JPEG/WebP/BMP/GIF/TIFF/TGA/QOI/DDS/AVIF/JXL,
`.vpaint`, Paint.NET `.pdn`.

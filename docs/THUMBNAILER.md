# Thumbnailer (v1.62)

## CLI

```bash
vpaint --thumbnail <input> <output.png> <size>
```

- Loads image or `.vpaint`/`.pdn`
- Composites visible layers
- Scales bilinear to max `size` px (16…1024, aspect ratio)
- Writes PNG atomically
- Exit 0/1, no GUI, no single-instance socket
- `--help` lists the mode

## Desktop Integration

`packaging/vpaint.thumbnailer` (GNOME/KDE Tumbler):

```ini
[Thumbnailer Entry]
TryExec=vpaint
Exec=vpaint --thumbnail %i %o %s
MimeType=image/png;...;application/x-vpaint;image/x-paintdotnet;
```

`scripts/install-local.sh` installs to
`$PREFIX/share/thumbnailers/vpaint.thumbnailer` (0644);
`scripts/uninstall-local.sh` removes the file again.
MimeTypes: PNG/JPEG/WebP/BMP/GIF/TIFF/TGA/QOI/DDS/AVIF/JXL,
`.vpaint`, Paint.NET `.pdn`.

# GPU-Performance: Layer-Textur-Cache (v1.19)

`GpuEngine::composite` cached Layer-Texturen pro `LayerId` + Inhalts-Signatur
(FNV-1a über `Surface::as_bytes()`):

- unveränderte Layer → **0 Uploads**
- ein geänderter Layer → genau **1 Upload**
- entfernte IDs werden gepruned, hidden Layer bleiben gecacht
- Canvas-Größenwechsel leert den Cache
- Gruppen werden über ihre synthetische `render_layers()`-Textur gecacht
- Rendering bleibt **bit-identisch** zur CPU-Referenz

Metriken: `last_layer_uploads()`, `cached_layer_count()`.

## Messung (gpu-dev, Debug-Build)

| Szenario | unverändert | 1 Layer geändert |
|---|---|---|
| 128×128, 4 Layer, 30 Frames | 1955 µs/frame, **0 Uploads** | 1944 µs/frame, 1 Upload |
| 512×512, 3 Layer, 10 Frames | 13675 µs/frame, **0 Uploads** | 14158 µs/frame, 1 Upload |
| 256×256, 16 Layer, 15 Frames | 20294 µs/frame, **0 Uploads** | 22128 µs/frame, 16 Uploads (4096 KiB/frame) |

Bei 16 Layern à 256×256 entspricht das ~240 MiB/s vermiedener Upload-Bandbreite
bei 60 fps.

## Verifikation

- GPU 40 Tests (5 Cache-Tests + Perf-Tests)
- QA 8 Vulkan-Cache-Tests (`tests/qa/tests/gpu_layer_cache.rs`)
- Gesamt: 581 Workspace + 506 QA, 40 Headless-Vulkan-Tests

## Dirty-Rect-Uploads (v1.20)

`GpuEngine::composite_with_partial(doc, Option<PartialUpload>)`:

- `PartialUpload { layer_id, rect }` aktualisiert nur das geclippte Rect der
  bestehenden Layer-Textur; Cache-Signatur wird auf den aktuellen Stand gesetzt.
- Pinsel/Radierer/Kopierstempel sammeln die Dirty Rects (Union) auf der aktiven
  Top-Level-Bitmap; alle anderen Mutationen nutzen Full-Upload.
- Fallbacks: unbekannte/group ID, fehlender Cache, Größenwechsel, leer/OOB.
- `last_upload_bytes()` für Metriken; Rendering bit-identisch.

**Byte-Ersparnis:** 512×512, 3 Layer, 8×8-Dirty-Rect → **256 B/Frame** statt
**1.048.576 B/Frame** Full-Layer = 4096× weniger Upload-Bytes.

Verifikation: GPU 45 Tests (5 Dirty-Rect), QA 12 Tests Vulkan + UI-Contract,
Gesamt 588 Workspace + 518 QA, 45 Headless-Vulkan-Tests.

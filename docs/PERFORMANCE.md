# GPU Performance: Layer Texture Cache (v1.19)

`GpuEngine::composite` caches layer textures per `LayerId` + content signature
(FNV-1a over `Surface::as_bytes()`):

- Unchanged layers → **0 uploads**
- One changed layer → exactly **1 upload**
- Removed IDs are pruned, hidden layers stay cached
- Canvas size change clears the cache
- Groups are cached via their synthetic `render_layers()` texture
- Rendering remains **bit-identical** to the CPU reference

Metrics: `last_layer_uploads()`, `cached_layer_count()`.

## Measurement (gpu-dev, debug build)

| Scenario | Unchanged | 1 layer changed |
|---|---|---|
| 128×128, 4 layers, 30 frames | 1955 µs/frame, **0 uploads** | 1944 µs/frame, 1 upload |
| 512×512, 3 layers, 10 frames | 13675 µs/frame, **0 uploads** | 14158 µs/frame, 1 upload |
| 256×256, 16 layers, 15 frames | 20294 µs/frame, **0 uploads** | 22128 µs/frame, 16 uploads (4096 KiB/frame) |

At 16 layers of 256×256 this corresponds to ~240 MiB/s of avoided upload bandwidth
at 60 fps.

## Verification

- GPU 40 tests (5 cache tests + perf tests)
- QA 8 Vulkan cache tests (`tests/qa/tests/gpu_layer_cache.rs`)
- Total: 581 workspace + 506 QA, 40 headless Vulkan tests

## Dirty-Rect Uploads (v1.20)

`GpuEngine::composite_with_partial(doc, Option<PartialUpload>)`:

- `PartialUpload { layer_id, rect }` updates only the clipped rect of the
  existing layer texture; the cache signature is set to the current state.
- Brush/eraser/clone stamp collect the dirty rects (union) on the active
  top-level bitmap; all other mutations use full upload.
- Fallbacks: unknown/group ID, missing cache, size change, empty/OOB.
- `last_upload_bytes()` for metrics; rendering bit-identical.

**Byte savings:** 512×512, 3 layers, 8×8 dirty rect → **256 B/frame** instead of
**1,048,576 B/frame** full layer = 4096× fewer upload bytes.

Verification: GPU 45 tests (5 dirty-rect), QA 12 tests Vulkan + UI contract,
total 588 workspace + 518 QA, 45 headless Vulkan tests.

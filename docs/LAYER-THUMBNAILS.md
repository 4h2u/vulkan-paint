# Layer Thumbnails (v1.14)

- Each row in the layers panel shows a preview image (40 px box)
- Source: `Document::render_layers()` – groups show the composite of their children
- Scaling: bilinear, longer edge ≤ 48 px, aspect preserved, min. 1 px
- Cache per `LayerId` (`egui::TextureHandle`), in-place update
- Refresh only on `gpu_dirty` (document change, load, new document)
- Stale IDs are removed; missing textures → gray placeholder
- Group children are also cached when the group is collapsed

## Verification

- App 114 tests (5 thumbnail/row tests)
- QA `tests/layer_thumbnails_contract.rs` 9 tests (dimensions, cache, tree)
- Total: 550 workspace + 473 QA, 33 headless Vulkan tests

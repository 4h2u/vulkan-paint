# Vulkan Paint — Architecture

## Goal

Linux-native Paint.NET alternative in Rust. GPU via **wgpu with the Vulkan backend**
(AMD RADV tested). No Windows/WPF dependency. UI with egui/eframe on
wgpu; image data and effects run through Vulkan compute/texture pipelines.

## Crates

| Crate | Responsibility | May write |
|---|---|---|
| `vpaint-core` | Document, layers, surface, selection, history, brush, blend, tools | `core-dev` |
| `vpaint-gpu` | wgpu engine, Vulkan compositor, layer textures, shaders, GPU effects | `gpu-dev` |
| `vpaint-io` | Image import/export, `.vpaint` project format | `io-dev` |
| `vpaint-app` | eframe/egui UI, tools, canvas, layer panel, undo integration | `ui-dev` |
| `tests/`, `scripts/` | Integration tests, headless GPU, benchmarks | `qa-dev` |

The lead writes only integration files outside worker scope
(`Cargo.toml` workspace, `docs/ARCHITECTURE.md`, root README).

## Data flow

```
Image file ──vpaint-io──▶ Document (vpaint-core)
                              │
                    Layer surfaces (RGBA8, sRGB)
                              │
                    GpuEngine::composite(doc)
                              │ Vulkan compute (blend.wgsl)
                              ▼
                    Display texture (Rgba8UnormSrgb)
                              │ egui_wgpu native texture
                              ▼
                           egui canvas
```

The CPU remains the source of truth for the document (undo/redo, saving).
The GPU is the fast path for compositing, brush stamping and effects. Later,
a GPU-side tile history can be added; until then, layer surfaces are
re-uploaded when changed.

## Threading

- UI/input on the main thread.
- The wgpu device/queue is provided by eframe; `GpuEngine` holds an `Arc`.
- No separate render thread in v0.1; `composite()` is submitted
  synchronously per dirty frame. Later: dedicated compositor thread + fences.

## Security/Scope

- No network, no plugin loading, no execution of foreign code in v0.1.
- Image files are loaded with bounds/size checks; no unbounded
  allocations (max dimension/byte budget in `vpaint-io`).

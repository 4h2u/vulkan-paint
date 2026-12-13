# Vulkan Paint — Architektur

## Ziel

Linux-native Paint.NET-Alternative in Rust. GPU über **wgpu mit Vulkan-Backend**
(AMD RADV getestet). Keine Windows-/WPF-Abhängigkeit. UI mit egui/eframe auf
wgpu; Bilddaten und Effekte laufen über Vulkan-Compute/Texture-Pipelines.

## Crates

| Crate | Verantwortung | Darf schreiben |
|---|---|---|
| `vpaint-core` | Document, Layer, Surface, Selection, History, Brush, Blend, Tools | `core-dev` |
| `vpaint-gpu` | wgpu-Engine, Vulkan-Compositor, Layer-Texturen, Shader, GPU-Effekte | `gpu-dev` |
| `vpaint-io` | Bildimport/-export, `.vpaint`-Projektformat | `io-dev` |
| `vpaint-app` | eframe/egui-UI, Tools, Canvas, Layer-Panel, Undo-Integration | `ui-dev` |
| `tests/`, `scripts/` | Integrationstests, Headless-GPU, Benchmarks | `qa-dev` |
| `docs/FEATURE-MATRIX.md` | Paint.NET-Feature-Abgleich aus den RE-Reports | `grok` |

Der Lead schreibt nur Integrationsdateien, die nicht im Worker-Scope liegen
(`Cargo.toml`-Workspace, `docs/ARCHITECTURE.md`, `docs/API-CONTRACT.md`, Root-README).

## Datenfluss

```
Bilddatei ──vpaint-io──▶ Document (vpaint-core)
                              │
                    Layer-Surfaces (RGBA8, sRGB)
                              │
                    GpuEngine::composite(doc)
                              │ Vulkan compute (blend.wgsl)
                              ▼
                    Display-Textur (Rgba8UnormSrgb)
                              │ egui_wgpu native texture
                              ▼
                           egui-Canvas
```

Die CPU bleibt Source of Truth für das Dokument (Undo/Redo, Speichern).
GPU ist der schnelle Pfad für Komposition, Brush-Stempel und Effekte. Später
kann eine GPU-seitige Tile-Historie dazukommen; bis dahin werden Layer-Surfaces
bei Änderung neu hochgeladen.

## Threading

- UI/Input auf dem Main-Thread.
- wgpu-Gerät/Queue werden von eframe bereitgestellt; `GpuEngine` hält `Arc`.
- Kein eigener Render-Thread in v0.1; `composite()` wird pro Dirty-Frame
  synchron submitted. Später: dedizierter Compositor-Thread + Fences.

## Sicherheit/Scope

- Kein Netzwerk, kein Plugin-Loading, keine Fremdcode-Ausführung in v0.1.
- Bilddateien werden mit Bounds-/Größenprüfungen geladen; keine unbegrenzten
  Allokationen (max. Dimension/Byte-Budget in `vpaint-io`).

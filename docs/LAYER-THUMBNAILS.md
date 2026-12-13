# Ebenen-Thumbnails (v1.14)

- Jede Zeile im Ebenen-Panel zeigt ein Vorschaubild (40-px-Box)
- Quelle: `Document::render_layers()` – Gruppen zeigen das Composite ihrer Kinder
- Skalierung: bilinear, längere Kante ≤ 48 px, Aspect erhalten, min. 1 px
- Cache pro `LayerId` (`egui::TextureHandle`), In-Place-Update
- Refresh nur bei `gpu_dirty` (Dokumentänderung, Laden, Neues Dokument)
- veraltete IDs werden entfernt; fehlende Texturen → grauer Platzhalter
- Gruppen-Kinder werden auch bei eingeklappter Gruppe gecacht

## Verifikation

- App 114 Tests (5 Thumbnail-/Row-Tests)
- QA `tests/layer_thumbnails_contract.rs` 9 Tests (Dimensionen, Cache, Tree)
- Gesamt: 550 Workspace + 473 QA, 33 Headless-Vulkan-Tests

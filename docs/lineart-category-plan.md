# Line Art — umgesetzt auf Branch `lineart`

Nur dieser Worktree. Kein Install, kein Push.

## Effekte

Menü **Effects → Line Art**, zwischen Stylize und Distort.

| Effekt | Neu? | Regler | Default | Presets |
|---|---|---|---|---|
| Pencil Sketch | bestehend, nur umgehängt | Strength 0…4 | 1 | bestehender Dialog |
| Ink Sketch | bestehend, nur umgehängt | Strength 0…4, 0 = Identität | 1 | bestehender Dialog |
| XDoG Ink | mode 73 | Radius 0.4…6, Sharpness 0.8…1, Threshold −0.05…0.1, Contrast 0.5…20, Papier weiß oder Quellfarbe | 1.2 / 0.98 / 0 / 8 / weiß | Comic, Soft |
| Sobel Lines | mode 74 | Strength 0…4, Threshold 0…1, Papier | 1.2 / 0.12 / weiß | — |
| Hatching | mode 75 | Angle −180…180, Spacing 2…16, Thickness 1…3, Density 0…1, Cross-hatch | 45 / 5 / 1.2 / 0.85 / aus | 45°, Cross |
| Contour | mode 76 | Levels 2…12, Thickness 1…3 | 5 / 1 | — |

`as_str` von Pencil/Ink bleibt `pencil_sketch` / `ink_sketch`. Neue IDs: `xdog_ink`, `sobel_lines`, `hatching`, `contour`.

## Rechnung

Eigene Rust-Formeln in `crates/vpaint-core/src/lineart.rs`. Kein GEGL, kein skimage, kein Paper-Code.

- XDoG: zwei separable Gauß-Unschärfen, `dog = fine - tau * coarse`, Tinte = `tanh(|dog| - epsilon) * phi`.
- Sobel: Betrag auf Rec.601-Luma, Schwelle, weißes Papier oder abgedunkelte Quelle.
- Hatching: parallele Striche, Dichte folgt der Dunkelheit, optional +90°.
- Contour: Linie, wo Nachbarpixel in einem anderen Luminanzband liegen.

Alpha wird byte-identisch kopiert. Auswahl maskiert wie bei den anderen Effekten. Ein History-Schritt.

## GPU

Die Punkt-Shader behandeln unbekannte `mode_id` als Identität. Deshalb setzt `EffectSpec::runs_on_cpu_only` die neuen vier Modi, und die App nimmt dafür den CPU-Pfad (Vorschau und Anwenden). Der GPU-Paritätstest überspringt diese Modi, bis ein Shader nachzieht.

Nächste freie Shader-ID nach diesem Stand: 77.

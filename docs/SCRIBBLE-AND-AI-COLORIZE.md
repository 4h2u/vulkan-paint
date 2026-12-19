# Scribble colorization and external AI colorize

Both features are optional and offline by default. Neither downloads a model.

## Scribble colorization

Effects → Scribble Colorize. Paint colored strokes on the dialog preview with the primary color. The document does not change until Apply. Cancel and Clear strokes discard the overlay.

| Control | Range | Default | Meaning |
|---|---|---|---|
| Iterations | 1–48 | 12 | Jacobi passes of the chrominance diffusion |
| Chroma blend | 0–1 | 1 | 0 leaves the layer unchanged |
| Edge strength | 0.01–0.5 | 0.08 | Lower values stop color at luminance edges |
| Neutral guard | 0–1 | 0.15 | Pixels the strokes never reach keep their chroma |

The solver keeps OkLab luminance and the source alpha. A selection masks the written pixels. One undo step on Apply. Large images are solved on the CPU; there is no live canvas tool, only the dialog preview.

## External AI colorize

Effects → External AI Colorize. Presets fill a command template for DDColor, DeOldify, Zhang 2016 and ColTran. They are not installed or invoked until Run.

The template must contain `{input}` and `{output}`. `{model}` is replaced with the local weights path and is required by the named presets. vkpaint writes a temporary PNG of the active layer, runs the program, and imports the output. Alpha is copied back from the source when the size matches. A selection blends the result. Timeout and Cancel stop the process. Failure does not write a history step.

Weights and upstream licenses stay with the user. No model code is linked into the binary.

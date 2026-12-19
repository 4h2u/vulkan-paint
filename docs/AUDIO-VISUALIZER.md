# Audio visualizer

A CAVA-inspired strip sits directly above the status bar. It is off until you
enable it. The microphone is never opened.

## Open it

- View → Audio Visualizer…
- Settings sidebar or Alt+X Settings → Audio Visualizer…
- When the strip is visible, the Visualizer button on its right edge

## Controls

| Control | Range | Default | Effect |
|---|---|---|---|
| Enable / Start / Stop | on/off | off | Shows the strip and starts or stops `parec` |
| Bars | 24–48 | 32 | Log-spaced spectrum bands |
| Height | 28–120 px | 52 | Strip height, above the status text |
| Sensitivity | 0.2–4 | 1 | Gain applied when painting |
| Smoothing | 0–0.95 | 0.72 | Fast attack, slow decay |
| Style | Bars / Wave / Filled / Filled | Bars | |
| Color | Theme accent / Custom / Gradient | Theme accent | Uses the theme accent unless overridden |
| Mirror | on/off | off | Bars grow from the centre |
| Background | 0–1 | 0.55 | 0 is transparent |
| Reset | | | Defaults and stop |

Settings are stored in `settings.json` as `visualizer`. Missing keys keep the
old file valid and start disabled.

## Audio

The app asks `pactl` for the default sink and accepts only a source whose name
ends in `.monitor`. `parec` then reads that monitor as 44.1 kHz mono s16le.
If `pactl` or `parec` is missing, the dialog shows the error and the editor
keeps running. A failed start is retried after two seconds, or immediately
from Start.

The capture thread is stopped when you disable the strip, close the app, or
reset the settings.

## Limits

- Output monitor only. No microphone, no file input, no network stream.
- The strip does not change the document, history, or canvas pixels.
- Band math is an original windowed magnitude average, not CAVA source.
- PulseAudio or PipeWire user tools must be installed for live audio.

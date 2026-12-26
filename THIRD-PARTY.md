# Third-Party Components

Vulkan Paint is licensed under **GPL-2.0-or-later** (see `LICENSE`).

Direct dependencies and their licenses:

| Component | License |
|---|---|
| eframe / egui | MIT OR Apache-2.0 |
| wgpu | MIT OR Apache-2.0 |
| image | MIT OR Apache-2.0 |
| jflib-img-pdn / jflib-gfx / jflib-img-core | MIT OR Apache-2.0 |
| fontdue | MIT |
| fontdb / fontconfig-parser | MIT |
| arboard | MIT OR Apache-2.0 |
| flate2 | MIT OR Apache-2.0 |
| quick-xml | MIT |
| libloading | ISC |
| serde / serde_json | MIT OR Apache-2.0 |
| anyhow / thiserror | MIT OR Apache-2.0 |
| env_logger / log | MIT OR Apache-2.0 |
| bytemuck | Zlib OR Apache-2.0 OR MIT |
| base64 | MIT OR Apache-2.0 |

Native/system components used when available:

- Little CMS 2 (`liblcms2`): MIT; dynamically loaded for ICC color management.
- dav1d: BSD-2-Clause; AVIF decoding through `dav1d`/`image` when enabled.

Adapted shader kernels:

- Anime4K CNN-S restore/upscale kernels (`crates/vpaint-core/src/ai_upscale/weights.rs`,
  WGSL runners in `crates/vpaint-gpu/shaders/anime4k_conv.wgsl` and
  `anime4k_dts.wgsl`): MIT License, Copyright (c) 2019-2021 bloc97.
  Adapted from `glsl/Restore/Anime4K_Restore_CNN_S.glsl` and
  `glsl/Upscale/Anime4K_Upscale_CNN_x2_S.glsl` in
  <https://github.com/bloc97/Anime4K>. The convolution weights are compiled
  into the binary; they are not downloaded. Stored alpha is bilinear-resampled
  rather than residual-adjusted. The MIT notice is reproduced below.

```
MIT License

Copyright (c) 2019-2021 bloc97

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Bundled assets:

- DejaVu Sans and DejaVu Sans Mono (ASCII Wake plugin): Bitstream Vera + Arev
  license (see `assets/LICENSES.txt` and the plugin's `assets/FONT-LICENSE.txt`)
- Zen Kaku Gothic New (ASCII Wake CJK glyphs): SIL Open Font License 1.1;
  see the plugin's `assets/ZenKakuGothicNew-Regular.ttf.OFL.txt`.
- Sakura Editorial illustration assets (including `assets/vpaint.png` and
  `assets/vpaint.svg`): from the author's ASCII Wake project
  (https://github.com/4h2u/kwin-asciiwake), licensed GPL-2.0-or-later; see
  `assets/LICENSES.txt` and the root `LICENSE`.
- Lato (Thin/Light/Regular): SIL Open Font License 1.1 (`assets/Lato-OFL.txt`).
- Shippori Mincho: SIL Open Font License 1.1
  (`assets/ShipporiMincho-Regular.ttf.OFL.txt`).

The authoritative license metadata for Rust dependencies is in `Cargo.lock`
and each crate's `license` field. This file is an overview, not legal advice.

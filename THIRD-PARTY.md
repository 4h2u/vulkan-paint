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

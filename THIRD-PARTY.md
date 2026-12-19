# Third-Party Components

Vulkan Paint is licensed under **MIT OR Apache-2.0** (see `LICENSE-MIT` and
`LICENSE-APACHE`).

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
| libloading | ISC |
| serde / serde_json | MIT OR Apache-2.0 |
| anyhow / thiserror | MIT OR Apache-2.0 |
| env_logger / log | MIT OR Apache-2.0 |
| bytemuck | Zlib OR Apache-2.0 OR MIT |
| base64 | MIT OR Apache-2.0 |

Bundled assets:

- DejaVu Sans (Regular/Bold/Oblique/BoldOblique): Bitstream Vera + Arev
  license (see `assets/LICENSES.txt`)
- Sakura Editorial illustration assets (including `assets/vpaint.png` and
  `assets/vpaint.svg`): from the author's ASCII Wake project
  (https://github.com/4h2u/kwin-asciiwake), licensed GPL-2.0-or-later; see
  `assets/LICENSES.txt` and `assets/Sakura-Editorial-GPL-2.0.txt`.
- Lato (Thin/Light/Regular): SIL Open Font License 1.1 (`assets/Lato-OFL.txt`).
- Shippori Mincho: SIL Open Font License 1.1
  (`assets/ShipporiMincho-Regular.ttf.OFL.txt`).

The authoritative license metadata for Rust dependencies is in `Cargo.lock`
and each crate's `license` field. This file is an overview, not legal advice.

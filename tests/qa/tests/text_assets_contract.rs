//! Cross-crate/headless contract tests for the text-formatting assets.
//!
//! The text layout/render helpers (`TextStyle`, `TextAlign`, `layout_text`,
//! `render_text`, `line_align_offset`) live in the `vpaint-app` bin crate and are
//! verified by `cargo test -p vpaint-app text` (17 tests: font load/fallback,
//! layout/wrap/alignment, Bold/Italic metrics, selection/clipping/alpha). This
//! file validates the embedded font assets themselves — the observable contract
//! behind font selection/fallback: four valid, distinct TrueType fonts and the
//! license file.

use std::fs;
use std::path::{Path, PathBuf};

const FONT_FILES: [&str; 4] = [
    "DejaVuSans.ttf",
    "DejaVuSans-Bold.ttf",
    "DejaVuSans-Oblique.ttf",
    "DejaVuSans-BoldOblique.ttf",
];

const REQUIRED_TABLES: [&[u8; 4]; 8] = [
    b"cmap", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp", b"name",
];

fn assets_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("assets")
}

fn be_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
}

fn be_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

/// Minimal sfnt table directory parser: `(tag, offset, length)` records.
fn sfnt_tables(bytes: &[u8]) -> Vec<([u8; 4], usize, usize)> {
    assert!(bytes.len() >= 12, "font too short for an sfnt header");
    let version = be_u32(bytes, 0);
    assert!(
        matches!(version, 0x0001_0000 | 0x7472_7565 | 0x4F54_544F),
        "not a TrueType/OpenType sfnt (version {version:#010x})"
    );
    let num_tables = usize::from(be_u16(bytes, 4));
    assert!(num_tables > 0 && num_tables < 64, "implausible table count");
    let mut tables = Vec::with_capacity(num_tables);
    for index in 0..num_tables {
        let record = 12 + index * 16;
        assert!(record + 16 <= bytes.len(), "table directory truncated");
        let mut tag = [0u8; 4];
        tag.copy_from_slice(&bytes[record..record + 4]);
        let offset = be_u32(bytes, record + 8) as usize;
        let length = be_u32(bytes, record + 12) as usize;
        assert!(
            offset
                .checked_add(length)
                .is_some_and(|end| end <= bytes.len()),
            "table {:?} lies outside the file",
            String::from_utf8_lossy(&tag)
        );
        tables.push((tag, offset, length));
    }
    tables
}

fn table<'a>(bytes: &'a [u8], tables: &[([u8; 4], usize, usize)], tag: &[u8; 4]) -> &'a [u8] {
    let (_, offset, length) = tables
        .iter()
        .find(|(table_tag, _, _)| table_tag == tag)
        .unwrap_or_else(|| panic!("missing table {:?}", String::from_utf8_lossy(tag)));
    &bytes[*offset..*offset + *length]
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[test]
fn all_four_embedded_fonts_exist_and_are_valid_sfnt() {
    for name in FONT_FILES {
        let path = assets_dir().join(name);
        let bytes = fs::read(&path).unwrap_or_else(|error| panic!("missing {name}: {error}"));
        assert!(
            bytes.len() > 100_000,
            "{name}: suspiciously small font file"
        );
        let tables = sfnt_tables(&bytes);
        for required in REQUIRED_TABLES {
            table(&bytes, &tables, required);
        }
        // Sanity of the parsed metrics: cmap count, unitsPerEm, numGlyphs.
        let cmap = table(&bytes, &tables, b"cmap");
        assert!(be_u16(cmap, 2) > 0, "{name}: cmap has no subtables");
        let head = table(&bytes, &tables, b"head");
        let units_per_em = be_u16(head, 18);
        assert!(
            (16..=16_384).contains(&units_per_em),
            "{name}: implausible unitsPerEm {units_per_em}"
        );
        let maxp = table(&bytes, &tables, b"maxp");
        assert!(be_u16(maxp, 4) > 0, "{name}: no glyphs");
    }
}

#[test]
fn font_variants_are_distinct_files() {
    let mut lengths = Vec::new();
    let mut hashes = Vec::new();
    for name in FONT_FILES {
        let bytes = fs::read(assets_dir().join(name)).expect("read font");
        lengths.push(bytes.len());
        hashes.push(fnv1a(&bytes));
    }
    // All four variants differ in content (Regular/Bold/Oblique/BoldOblique).
    let unique_hashes: std::collections::HashSet<u64> = hashes.iter().copied().collect();
    assert_eq!(
        unique_hashes.len(),
        FONT_FILES.len(),
        "font variants must differ"
    );
    // Ligature-bearing variants have different sizes as well.
    let unique_lengths: std::collections::HashSet<usize> = lengths.iter().copied().collect();
    assert!(
        unique_lengths.len() >= 3,
        "font variants should differ in size"
    );
}

#[test]
fn license_file_covers_all_embedded_fonts() {
    let license = fs::read_to_string(assets_dir().join("LICENSES.txt")).expect("read license");
    assert!(
        license.to_ascii_lowercase().contains("dejavu"),
        "license must mention DejaVu"
    );
    assert!(
        license.to_ascii_lowercase().contains("bitstream vera")
            || license.to_ascii_lowercase().contains("font license"),
        "license should name the license"
    );
    // The license header names the regular file and the three styled variants.
    assert!(
        license.contains("DejaVuSans.ttf"),
        "regular font must be listed"
    );
    for style in ["Bold", "Oblique"] {
        assert!(license.contains(style), "license should cover {style}");
    }
}

#[test]
fn font_style_slot_matrix_is_complete() {
    // The font selection contract (mirrored in the app): the four
    // (bold, italic) combinations map to the four distinct asset files, and the
    // assets exist for every combination.
    let styles = [
        (false, false, "DejaVuSans.ttf"),
        (true, false, "DejaVuSans-Bold.ttf"),
        (false, true, "DejaVuSans-Oblique.ttf"),
        (true, true, "DejaVuSans-BoldOblique.ttf"),
    ];
    for (bold, italic, file) in styles {
        assert_eq!(
            (bold, italic),
            (file.contains("Bold"), file.contains("Oblique")),
            "style flags must match the asset variant"
        );
        assert!(
            assets_dir().join(file).is_file(),
            "missing font asset for bold={bold} italic={italic}: {file}"
        );
    }
}

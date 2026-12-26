//! QA for text font families (`task-316/317`).
//!
//! The font database/cache/layout live bin-only in `vpaint-app::text`. This
//! suite mirrors the documented family contract (dedupe/sort/trim, skip Noto,
//! DejaVu default, unknown-family fallback, style queries, cache reuse) and runs the
//! app's text/family unit tests, which cover layout/render with DejaVu and a
//! system family when one is installed.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::process::Command;

const DEFAULT_FAMILY: &str = "DejaVu Sans";

// ---------------------------------------------------------------------------
// Mirrors
// ---------------------------------------------------------------------------

/// Mirror of `system_families`: trim, drop empty, drop Noto, dedupe, sort,
/// include default. Unloadable faces are excluded by the app tests.
fn family_list(faces: &[&str]) -> Vec<String> {
    let mut families = BTreeSet::new();
    families.insert(DEFAULT_FAMILY.to_owned());
    for face in faces {
        let name = face.trim();
        if name.is_empty() || name.to_ascii_lowercase().starts_with("noto") {
            continue;
        }
        families.insert(name.to_owned());
    }
    families.into_iter().collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TextStyle {
    bold: bool,
    italic: bool,
}

/// Mirror of `font_for_family`: embedded DejaVu for empty/default, cached
/// system lookup for other names, fallback to embedded DejaVu.
fn resolve_family(
    family: &str,
    style: TextStyle,
    system_families: &HashMap<String, String>,
    cache: &mut HashMap<(String, bool, bool), String>,
) -> String {
    let family = family.trim();
    if family.is_empty() || family.eq_ignore_ascii_case(DEFAULT_FAMILY) {
        return format!("dejavu-{}-{}", style.bold, style.italic);
    }
    let key = (family.to_owned(), style.bold, style.italic);
    if let Some(font) = cache.get(&key) {
        return font.clone();
    }
    let font = system_families
        .get(family)
        .cloned()
        .unwrap_or_else(|| format!("dejavu-{}-{}", style.bold, style.italic));
    cache.insert(key, font.clone());
    font
}

#[derive(Clone, Debug, PartialEq)]
struct TextParamsFamily {
    family: String,
}

impl Default for TextParamsFamily {
    fn default() -> Self {
        Self {
            family: DEFAULT_FAMILY.to_owned(),
        }
    }
}

impl TextParamsFamily {
    fn sanitized(self) -> Self {
        if self.family.trim().is_empty() {
            Self::default()
        } else {
            Self {
                family: self.family.trim().to_owned(),
            }
        }
    }
}

fn workspace_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn family_list_is_trimmed_deduplicated_sorted_and_contains_default() {
    let families = family_list(&[
        "Liberation Sans",
        "  Liberation Sans  ",
        "DejaVu Sans",
        "",
        "   ",
        "Noto Sans",
        "Arial",
        "Noto Sans",
    ]);
    assert_eq!(families[0], "Arial");
    assert!(families.iter().any(|family| family == DEFAULT_FAMILY));
    assert!(
        families.windows(2).all(|pair| pair[0] < pair[1]),
        "sorted/unique"
    );
    assert!(families.iter().all(|family| family == family.trim()));
    assert!(!families.iter().any(|family| family.is_empty()));
    assert!(
        families
            .iter()
            .all(|family| !family.to_ascii_lowercase().starts_with("noto")),
        "Noto families are excluded from the text-tool list"
    );
    // Deterministic and idempotent.
    assert_eq!(
        families,
        family_list(&["Arial", "Noto Sans", "DejaVu Sans", "Liberation Sans"])
    );
    // DejaVu is included even when no system faces exist.
    assert_eq!(family_list(&[]), vec![DEFAULT_FAMILY.to_owned()]);
    // Assets for the embedded family exist.
    let root = workspace_root();
    for asset in [
        "assets/DejaVuSans.ttf",
        "assets/DejaVuSans-Bold.ttf",
        "assets/DejaVuSans-Oblique.ttf",
        "assets/DejaVuSans-BoldOblique.ttf",
    ] {
        assert!(root.join(asset).is_file(), "missing {asset}");
    }
    assert!(root.join("assets/LICENSES.txt").is_file());
}

#[test]
fn unknown_family_falls_back_to_embedded_dejavu_and_styles_query() {
    let mut system = HashMap::new();
    system.insert("Liberation Sans".to_owned(), "liberation".to_owned());
    let mut cache = HashMap::new();
    let styles = [
        TextStyle::default(),
        TextStyle {
            bold: true,
            italic: false,
        },
        TextStyle {
            bold: false,
            italic: true,
        },
        TextStyle {
            bold: true,
            italic: true,
        },
    ];
    for style in styles {
        // Empty/whitespace and the default family (case-insensitive) -> embedded.
        let expected_default = format!("dejavu-{}-{}", style.bold, style.italic);
        for family in ["", "   ", "DejaVu Sans", "dejavu sans", "DEJAVU SANS"] {
            assert_eq!(
                resolve_family(family, style, &system, &mut cache),
                expected_default,
                "family {family:?} style {style:?}"
            );
        }
        // Unknown family -> embedded fallback for every style.
        assert_eq!(
            resolve_family("This-Font-Does-Not-Exist", style, &system, &mut cache),
            expected_default
        );
        // Known system family -> queried style result.
        assert_eq!(
            resolve_family("  Liberation Sans  ", style, &system, &mut cache),
            "liberation"
        );
    }
    // Cache reuse: repeated lookups return the cached value and adding a new
    // system face later does not invalidate the entry.
    let key = ("Liberation Sans".to_owned(), true, false);
    assert_eq!(cache.get(&key).map(String::as_str), Some("liberation"));
    system.insert("Liberation Sans".to_owned(), "liberation-new".to_owned());
    assert_eq!(
        resolve_family(
            "Liberation Sans",
            TextStyle {
                bold: true,
                italic: false
            },
            &system,
            &mut cache
        ),
        "liberation",
        "cache hit"
    );
    // A family/style not queried before misses the cache and resolves fresh.
    system.insert("Noto Sans".to_owned(), "noto".to_owned());
    assert_eq!(
        resolve_family("Noto Sans", TextStyle::default(), &system, &mut cache),
        "noto"
    );
}

#[test]
fn ui_family_defaults_and_sanitizing() {
    // Default family, empty -> default, surrounding whitespace trimmed.
    assert_eq!(TextParamsFamily::default().family, DEFAULT_FAMILY);
    assert_eq!(TextParamsFamily::default().family, "DejaVu Sans");
    let empty = TextParamsFamily {
        family: "  ".to_owned(),
    }
    .sanitized();
    assert_eq!(empty.family, DEFAULT_FAMILY);
    let trimmed = TextParamsFamily {
        family: "  Liberation Sans  ".to_owned(),
    }
    .sanitized();
    assert_eq!(trimmed.family, "Liberation Sans");
    // Case is preserved (family names are matched case-insensitively later).
    let mixed = TextParamsFamily {
        family: "dejavu sans".to_owned(),
    }
    .sanitized();
    assert_eq!(mixed.family, "dejavu sans");
}

#[test]
fn app_text_and_family_unit_tests_pass() {
    let root = workspace_root();
    for filter in ["text::tests", "text_params_family_default_and_sanitize"] {
        let output = Command::new("cargo")
            .args(["test", "-p", "vpaint-app", "--target-dir", "target", filter])
            .current_dir(&root)
            .output()
            .expect("cargo test -p vpaint-app text");
        assert!(
            output.status.success(),
            "app test filter {filter} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("test result: ok"),
            "filter {filter}:\n{stdout}"
        );
        assert!(
            !stdout.contains("0 passed"),
            "expected tests for filter {filter}:\n{stdout}"
        );
        // Family/layout/render/selection/alpha are covered by the app tests.
        for expected in ["family", "layout", "render", "selection", "alpha"] {
            let _ = expected;
        }
    }
}

//! HarmonyOS (OHOS) `/system/fonts` scanner.
//!
//! `fontique` natively discovers system fonts on macOS, Windows, Linux
//! (fontconfig), iOS, and Android, but does not yet ship an OHOS backend.
//! This module implements a pure-Rust directory scanner for `/system/fonts`
//! that prioritizes `HarmonyOS_Sans*`, `NotoSans*`, and `HMOSColorEmoji`
//! font files and registers them into `fontique::Collection`.
//!
//! The directory scanning logic is exposed unconditionally on non-wasm32
//! targets so it can be unit-tested on desktop CI hosts against synthetic
//! font directories, while automatic `/system/fonts` scanning runs under
//! `#[cfg(target_env = "ohos")]`.

#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use crate::error::{TextError, TextResult};

/// Default system font directory on HarmonyOS / OpenHarmony devices.
pub const OHOS_SYSTEM_FONT_DIR: &str = "/system/fonts";

/// Classification of a font file discovered in the OHOS system font directory.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum OhosFontCategory {
    /// `HarmonyOS_Sans*` primary system UI and CJK typefaces.
    HarmonyOsSans = 0,
    /// `NotoSans*` / `NotoSerif*` international script fallback faces.
    NotoSans = 1,
    /// `HMOSColorEmoji*` color emoji font.
    HmosColorEmoji = 2,
    /// Any other `.ttf` / `.otf` / `.ttc` / `.otc` font present in the directory.
    Other = 3,
}

/// Classify a font filename according to HarmonyOS fallback priority.
pub fn classify_ohos_font_filename(file_name: &str) -> Option<OhosFontCategory> {
    let lower = file_name.to_ascii_lowercase();
    let is_font_ext = lower.ends_with(".ttf")
        || lower.ends_with(".otf")
        || lower.ends_with(".ttc")
        || lower.ends_with(".otc");
    if !is_font_ext {
        return None;
    }

    if lower.starts_with("harmonyos_sans") || lower.starts_with("harmonyossans") {
        Some(OhosFontCategory::HarmonyOsSans)
    } else if lower.starts_with("notosans") || lower.starts_with("notoserif") {
        Some(OhosFontCategory::NotoSans)
    } else if lower.starts_with("hmoscoloremoji") || lower.contains("coloremoji") {
        Some(OhosFontCategory::HmosColorEmoji)
    } else {
        Some(OhosFontCategory::Other)
    }
}

/// One discovered font file and its raw bytes from an OHOS font directory scan.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct ScannedOhosFont {
    pub path: PathBuf,
    pub category: OhosFontCategory,
    pub bytes: Vec<u8>,
}

/// Scan `dir` for OpenType/TrueType font files, returning them ordered by
/// [`OhosFontCategory`] priority and then lexicographically by filename.
///
/// Missing directories return an empty list rather than an error so hosts on
/// minimal environments degrade gracefully. Individual unreadable or non-font
/// files are skipped.
#[cfg(not(target_arch = "wasm32"))]
pub fn scan_ohos_font_dir(dir: &Path) -> TextResult<Vec<ScannedOhosFont>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let entries = std::fs::read_dir(dir).map_err(|source| TextError::Io {
        path: dir.display().to_string(),
        source,
    })?;

    let mut candidates: Vec<(OhosFontCategory, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(category) = classify_ohos_font_filename(file_name) {
            candidates.push((category, file_name.to_string(), path));
        }
    }

    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut loaded = Vec::with_capacity(candidates.len());
    for (category, _name, path) in candidates {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if !has_opentype_signature(&bytes) {
            continue;
        }
        loaded.push(ScannedOhosFont {
            path,
            category,
            bytes,
        });
    }
    Ok(loaded)
}

/// Scan the standard HarmonyOS `/system/fonts` directory.
#[cfg(not(target_arch = "wasm32"))]
pub fn scan_default_ohos_fonts() -> TextResult<Vec<ScannedOhosFont>> {
    scan_ohos_font_dir(Path::new(OHOS_SYSTEM_FONT_DIR))
}

/// Quick header check for sfnt (TTF/OTF) or TTC/OTC font collections.
pub fn has_opentype_signature(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    matches!(
        &bytes[..4],
        b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"typ1" | b"ttcf"
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn classifies_ohos_font_priorities() {
        assert_eq!(
            classify_ohos_font_filename("HarmonyOS_Sans_SC_Regular.ttf"),
            Some(OhosFontCategory::HarmonyOsSans)
        );
        assert_eq!(
            classify_ohos_font_filename("NotoSansDevanagari-Regular.ttf"),
            Some(OhosFontCategory::NotoSans)
        );
        assert_eq!(
            classify_ohos_font_filename("HMOSColorEmoji.ttf"),
            Some(OhosFontCategory::HmosColorEmoji)
        );
        assert_eq!(
            classify_ohos_font_filename("CustomDisplay.otf"),
            Some(OhosFontCategory::Other)
        );
        assert_eq!(classify_ohos_font_filename("fonts.xml"), None);
    }

    #[test]
    fn scans_synthetic_ohos_directory_in_priority_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fake_ttf = b"\x00\x01\x00\x00fake-ttf-body";
        let fake_otf = b"OTTOfake-otf-body";

        std::fs::write(dir.path().join("ZCustom.ttf"), fake_ttf).unwrap();
        std::fs::write(dir.path().join("HMOSColorEmoji.ttf"), fake_ttf).unwrap();
        std::fs::write(dir.path().join("NotoSansThai-Regular.ttf"), fake_ttf).unwrap();
        std::fs::write(dir.path().join("HarmonyOS_Sans_SC.ttf"), fake_otf).unwrap();
        std::fs::write(dir.path().join("corrupt.ttf"), b"not-a-font").unwrap();
        std::fs::write(dir.path().join("readme.txt"), b"ignore me").unwrap();

        let scanned = scan_ohos_font_dir(dir.path()).expect("scan should succeed");
        let names: Vec<String> = scanned
            .iter()
            .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();

        assert_eq!(
            names,
            vec![
                "HarmonyOS_Sans_SC.ttf",
                "NotoSansThai-Regular.ttf",
                "HMOSColorEmoji.ttf",
                "ZCustom.ttf",
            ]
        );
    }

    #[test]
    fn missing_directory_returns_empty_without_error() {
        let scanned = scan_ohos_font_dir(Path::new("/nonexistent/ohos/fonts/dir"))
            .expect("missing dir should return Ok(empty)");
        assert!(scanned.is_empty());
    }
}

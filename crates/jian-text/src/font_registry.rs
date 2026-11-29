//! Process-global registry for bundled and runtime-imported font blobs.
//!
//! Pure-Rust replacement for `jian-skia/src/bundled_fonts.rs`. Uses `skrifa`
//! (already shared with `parley`) to validate and inspect font metadata with
//! zero duplicate OpenType parsers and zero C/Skia dependencies.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use jian_core::layout::measure::FontStyleKind;
use skrifa::attribute::Style as SkrifaStyle;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{MetadataProvider, Tag};

use crate::error::{TextError, TextResult};

/// Provenance of a font blob registered in the process-global registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontSource {
    /// Application-shipped fallback fonts registered once at startup.
    Bundled,
    /// User-imported fonts registered at runtime (override system/bundled faces).
    Imported,
}

/// One registered font face and its parsed metadata.
#[derive(Clone, Debug)]
pub struct FontBlob {
    pub family: String,
    pub style: FontStyleKind,
    pub weight: u16,
    pub hash: u64,
    pub source: FontSource,
    pub bytes: Arc<Vec<u8>>,
}

/// Metadata extracted from raw font bytes without mutating the global registry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportedFontMeta {
    pub family: String,
    pub style: FontStyleKind,
    pub weight: u16,
    pub hash: u64,
    /// Minimum, default, and maximum values of the `wght` variation axis if variable.
    pub weight_axis: Option<(u16, u16, u16)>,
}

/// Summary of one imported font family (grouped across weights/styles).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FamilyMeta {
    pub family: String,
    pub face_count: usize,
}

#[derive(Default)]
struct Registry {
    fonts: Vec<FontBlob>,
}

static REGISTRY: OnceLock<RwLock<Registry>> = OnceLock::new();
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn registry() -> &'static RwLock<Registry> {
    REGISTRY.get_or_init(|| RwLock::new(Registry::default()))
}

/// Monotonic counter incremented on every global font registry mutation.
pub fn font_generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

fn bump_generation() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// Parse font metadata from raw `.ttf` / `.otf` / `.ttc` bytes using `skrifa`.
pub fn parse_font_meta(bytes: &[u8]) -> TextResult<ImportedFontMeta> {
    let skrifa_font = skrifa::FontRef::from_index(bytes, 0)
        .map_err(|err| TextError::InvalidFontData(err.to_string()))?;

    let family = extract_family_name(&skrifa_font).ok_or(TextError::MissingFontFamily)?;
    let attrs = skrifa_font.attributes();

    let style = match attrs.style {
        SkrifaStyle::Normal => FontStyleKind::Normal,
        SkrifaStyle::Italic | SkrifaStyle::Oblique(_) => FontStyleKind::Italic,
    };

    let weight_axis = skrifa_font
        .axes()
        .get_by_tag(Tag::new(b"wght"))
        .map(|axis| {
            (
                axis.min_value().round().clamp(1.0, 1000.0) as u16,
                axis.default_value().round().clamp(1.0, 1000.0) as u16,
                axis.max_value().round().clamp(1.0, 1000.0) as u16,
            )
        });

    // Prefer OS/2 usWeightClass when valid; normalize variable fonts whose
    // default master sits below 400 when 400 is inside their wght axis range.
    let raw_weight = skrifa_font
        .os2()
        .ok()
        .map(|os2| os2.us_weight_class())
        .filter(|&w| (1..=1000).contains(&w))
        .unwrap_or_else(|| attrs.weight.value().round().clamp(1.0, 1000.0) as u16);

    let weight = match weight_axis {
        Some((min, _def, max)) if (min..=max).contains(&400) && raw_weight < 400 => 400,
        _ => raw_weight.clamp(1, 1000),
    };

    Ok(ImportedFontMeta {
        family,
        style,
        weight,
        hash: content_hash(bytes),
        weight_axis,
    })
}

fn extract_family_name(skrifa_font: &skrifa::FontRef<'_>) -> Option<String> {
    // Prefer Typographic Family (ID 16) then Legacy Family (ID 1); skrifa's
    // localized string decoder handles both UTF-16BE and Macintosh Roman
    // entries (common in macOS system `.ttc` files such as Helvetica.ttc).
    for string_id in [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME] {
        let mut fallback = None;
        for localized in skrifa_font.localized_strings(string_id) {
            let value = localized.to_string();
            let trimmed = value.trim();
            if trimmed.is_empty() {
                continue;
            }
            if localized
                .language()
                .is_some_and(|lang| lang.starts_with("en"))
            {
                return Some(trimmed.to_string());
            }
            if fallback.is_none() {
                fallback = Some(trimmed.to_string());
            }
        }
        if fallback.is_some() {
            return fallback;
        }
    }
    None
}

/// Register application-shipped bundled fonts. First non-empty call wins.
pub fn register_bundled_fonts(blobs: Vec<Vec<u8>>) -> TextResult<()> {
    if blobs.is_empty() {
        return Ok(());
    }
    let reg = registry();
    {
        let guard = reg
            .read()
            .map_err(|_| TextError::LockPoisoned("font registry read"))?;
        if guard.fonts.iter().any(|f| f.source == FontSource::Bundled) {
            return Ok(());
        }
    }

    let mut parsed = Vec::with_capacity(blobs.len());
    for bytes in blobs {
        let meta = parse_font_meta(&bytes).ok();
        let (family, style, weight, hash) = match meta {
            Some(m) => (m.family, m.style, m.weight, m.hash),
            None => (
                String::new(),
                FontStyleKind::Normal,
                400,
                content_hash(&bytes),
            ),
        };
        parsed.push(FontBlob {
            family,
            style,
            weight,
            hash,
            source: FontSource::Bundled,
            bytes: Arc::new(bytes),
        });
    }

    let mut guard = reg
        .write()
        .map_err(|_| TextError::LockPoisoned("font registry write"))?;
    if guard.fonts.iter().any(|f| f.source == FontSource::Bundled) {
        return Ok(());
    }
    guard.fonts.extend(parsed);
    drop(guard);
    bump_generation();
    Ok(())
}

/// Register a user-imported font face at runtime.
///
/// Deduplicates on `(family, style, weight)` with last-import-wins semantics.
/// Re-importing byte-identical data is a no-op and does not bump generation.
pub fn register_imported_font(bytes: Vec<u8>) -> TextResult<FontBlob> {
    let meta = parse_font_meta(&bytes)?;
    let mut guard = registry()
        .write()
        .map_err(|_| TextError::LockPoisoned("font registry write"))?;

    if let Some(existing) = guard.fonts.iter().find(|f| {
        f.source == FontSource::Imported
            && f.family == meta.family
            && f.style == meta.style
            && f.weight == meta.weight
    }) {
        if existing.hash == meta.hash && existing.bytes.as_slice() == bytes.as_slice() {
            return Ok(existing.clone());
        }
    }

    let blob = FontBlob {
        family: meta.family.clone(),
        style: meta.style,
        weight: meta.weight,
        hash: meta.hash,
        source: FontSource::Imported,
        bytes: Arc::new(bytes),
    };

    guard.fonts.retain(|f| {
        !(f.source == FontSource::Imported
            && f.family == meta.family
            && f.style == meta.style
            && f.weight == meta.weight)
    });
    guard.fonts.push(blob.clone());
    drop(guard);
    bump_generation();
    Ok(blob)
}

/// Remove all imported faces belonging to `family`. Bundled fonts are untouched.
pub fn remove_imported_font(family: &str) -> TextResult<bool> {
    let mut guard = registry()
        .write()
        .map_err(|_| TextError::LockPoisoned("font registry write"))?;
    let before = guard.fonts.len();
    guard
        .fonts
        .retain(|f| !(f.source == FontSource::Imported && f.family == family));
    let removed = guard.fonts.len() != before;
    drop(guard);
    if removed {
        bump_generation();
    }
    Ok(removed)
}

/// List imported families grouped by family name, sorted alphabetically.
pub fn list_imported_families() -> TextResult<Vec<FamilyMeta>> {
    let guard = registry()
        .read()
        .map_err(|_| TextError::LockPoisoned("font registry read"))?;
    let mut metas: Vec<FamilyMeta> = Vec::new();
    for blob in guard
        .fonts
        .iter()
        .filter(|f| f.source == FontSource::Imported)
    {
        if let Some(meta) = metas.iter_mut().find(|m| m.family == blob.family) {
            meta.face_count += 1;
        } else {
            metas.push(FamilyMeta {
                family: blob.family.clone(),
                face_count: 1,
            });
        }
    }
    metas.sort_by(|a, b| a.family.cmp(&b.family));
    Ok(metas)
}

/// List unique bundled family names sorted case-insensitively.
pub fn list_bundled_families() -> TextResult<Vec<String>> {
    let guard = registry()
        .read()
        .map_err(|_| TextError::LockPoisoned("font registry read"))?;
    let mut families = guard
        .fonts
        .iter()
        .filter(|f| f.source == FontSource::Bundled)
        .map(|f| f.family.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    families.sort_by_key(|f| f.to_ascii_lowercase());
    families.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    Ok(families)
}

/// Snapshot all registered blobs ordered imported-first, then bundled, along
/// with the registry generation observed at snapshot time.
pub(crate) fn snapshot_registered_blobs() -> (u64, Vec<FontBlob>) {
    let gen = font_generation();
    let Ok(guard) = registry().read() else {
        return (gen, Vec::new());
    };
    let ordered = guard
        .fonts
        .iter()
        .filter(|f| f.source == FontSource::Imported)
        .chain(
            guard
                .fonts
                .iter()
                .filter(|f| f.source == FontSource::Bundled),
        )
        .cloned()
        .collect();
    (gen, ordered)
}

pub(crate) fn content_hash(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

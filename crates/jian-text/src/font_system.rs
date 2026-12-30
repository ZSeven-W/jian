//! Cross-platform pure-Rust font discovery and management (`FontSystem`).
//!
//! Wraps `fontique::Collection` + `fontique::SourceCache` behind an
//! anti-corruption layer so no `fontique` or `parley` types leak into the
//! public API of `jian-text`.
//!
//! Platform coverage:
//! - macOS / iOS / Windows / Linux / Android: native `fontique` system discovery
//! - HarmonyOS (`target_env = "ohos"`): pure-Rust `/system/fonts` scanner
//!   prioritizing `HarmonyOS_Sans*`, `NotoSans*`, and `HMOSColorEmoji`
//! - Web (`wasm32`): zero system fonts; relies on runtime/bundled font bytes

use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::sync::Arc;

use fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, GenericFamily, SourceCache};
use jian_core::layout::measure::FontStyleKind;
use parley::FontContext;

use crate::error::{TextError, TextResult};
use crate::font_coverage::{blob_maps_char, is_layout_neutral};
use crate::font_registry::{
    content_hash, font_generation, parse_font_meta, snapshot_registered_blobs,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::ohos_fonts::{scan_ohos_font_dir, OhosFontCategory};

/// Opaque handle to a resolved font face's backing bytes and collection index.
///
/// Passed from [`crate::ShapedGlyphRun`] to [`crate::GlyphRasterizer`] without
/// exposing any third-party font crate types in `jian-text`'s public API.
#[derive(Clone)]
pub struct FontFaceRef {
    pub(crate) inner: parley::FontData,
}

impl FontFaceRef {
    pub(crate) fn from_parley(font: parley::FontData) -> Self {
        Self { inner: font }
    }

    /// Stable process-local identifier for the backing font blob.
    pub fn blob_id(&self) -> u64 {
        self.inner.data.id()
    }

    /// Face index inside a font collection (0 for standalone TTF/OTF files).
    pub fn face_index(&self) -> u32 {
        self.inner.index
    }

    /// Raw sfnt/collection bytes for this font face.
    pub fn bytes(&self) -> &[u8] {
        self.inner.data.as_ref()
    }
}

impl std::fmt::Debug for FontFaceRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontFaceRef")
            .field("blob_id", &self.blob_id())
            .field("face_index", &self.face_index())
            .field("byte_len", &self.bytes().len())
            .finish()
    }
}

/// Summary of one font face registered into a [`FontSystem`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FontFaceInfo {
    pub family: String,
    pub weight: u16,
    pub style: FontStyleKind,
    pub is_variable: bool,
}

/// Pure-Rust font database and fallback resolver.
///
/// Clones reuse the discovered platform catalog and copy the local registration
/// state. Registering a face on a clone does not affect the original.
#[derive(Clone)]
pub struct FontSystem {
    context: FontContext,
    system_fonts_enabled: bool,
    synced_generation: u64,
    local_generation: u64,
    registered_hashes: HashSet<u64>,
    instance_blobs: Vec<(Arc<Vec<u8>>, Option<String>)>,
    /// Bytes of every face registered into `context`, for `cmap` coverage
    /// queries (fontique exposes no per-codepoint lookup of its own).
    coverage_blobs: Vec<Arc<Vec<u8>>>,
    coverage_cache: HashMap<char, bool>,
    /// Make every registered family a generic fallback (see
    /// [`Self::bundled_with_registered_fallback`]).
    registered_as_generic: bool,
}

impl FontSystem {
    /// Create a new `FontSystem` with platform system fonts enabled and all
    /// currently registered bundled/imported fonts loaded.
    ///
    /// wasm32 has no platform font manager to discover, so there this is a
    /// [`Self::bundled_with_registered_fallback`] system: the registered
    /// faces are the only fallback, and [`Self::covers_text`] reports them
    /// honestly instead of assuming a system font will cover the gap.
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::with_options(false, true)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::with_options(true, false)
        }
    }

    /// Create a deterministic `FontSystem` without system font discovery.
    ///
    /// Suitable for WebAssembly hosts and golden layout tests where only
    /// explicitly registered bundled/imported fonts may participate.
    pub fn bundled_only() -> Self {
        Self::with_options(false, false)
    }

    /// A [`Self::bundled_only`] system whose registered families also back the
    /// `sans-serif` / `system-ui` / `ui-sans-serif` (and, for colour emoji
    /// faces, `emoji`) generics, in registration order.
    ///
    /// Every shaped run ends its family stack with a generic tail, so with
    /// this a missing authored family (or a script the authored face lacks)
    /// falls back to whichever registered face covers it — matching what
    /// [`Self::covers_text`] reports. Without system fonts those generics are
    /// otherwise empty and such runs shape to `.notdef`. Intended for hosts
    /// with no platform fallback (the web build); golden layout tests keep
    /// [`Self::bundled_only`] so their fallback behaviour stays frozen.
    pub fn bundled_with_registered_fallback() -> Self {
        Self::with_options(false, true)
    }

    /// Create a `FontSystem` initialized from an HarmonyOS-style font directory
    /// instead of the host OS font manager.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_ohos_font_dir(dir: &Path) -> TextResult<Self> {
        let mut system = Self::bundled_only();
        system.load_ohos_font_dir(dir)?;
        Ok(system)
    }

    fn with_options(system_fonts: bool, registered_as_generic: bool) -> Self {
        let mut system = Self {
            context: build_font_context(system_fonts),
            system_fonts_enabled: system_fonts,
            synced_generation: 0,
            local_generation: 0,
            registered_hashes: HashSet::new(),
            instance_blobs: Vec::new(),
            coverage_blobs: Vec::new(),
            coverage_cache: HashMap::new(),
            registered_as_generic,
        };

        #[cfg(target_env = "ohos")]
        if system_fonts {
            let _ = system.load_ohos_font_dir(Path::new(crate::ohos_fonts::OHOS_SYSTEM_FONT_DIR));
        }

        system.sync_global_registry();
        system
    }

    /// Scan an OHOS-style font directory (`HarmonyOS_Sans*`, `NotoSans*`,
    /// `HMOSColorEmoji`, and remaining OpenType fonts) and register them into
    /// this `FontSystem`, configuring OHOS generic family fallbacks.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_ohos_font_dir(&mut self, dir: &Path) -> TextResult<usize> {
        let scanned = scan_ohos_font_dir(dir)?;
        let mut count = 0usize;
        let mut sans_families = Vec::new();
        let mut emoji_families = Vec::new();

        for font in scanned {
            let hash = content_hash(&font.bytes);
            if !self.registered_hashes.insert(hash) {
                continue;
            }
            let bytes = Arc::new(font.bytes);
            self.note_coverage_blob(Arc::clone(&bytes));
            let blob = Blob::new(bytes);
            let registered = self.context.collection.register_fonts(blob, None);
            for (family_id, faces) in registered {
                count += faces.len();
                match font.category {
                    OhosFontCategory::HarmonyOsSans | OhosFontCategory::NotoSans => {
                        if !sans_families.contains(&family_id) {
                            sans_families.push(family_id);
                        }
                    }
                    OhosFontCategory::HmosColorEmoji => {
                        if !emoji_families.contains(&family_id) {
                            emoji_families.push(family_id);
                        }
                    }
                    OhosFontCategory::Other => {}
                }
            }
        }

        if !sans_families.is_empty() {
            self.context
                .collection
                .append_generic_families(GenericFamily::SansSerif, sans_families.iter().copied());
            self.context
                .collection
                .append_generic_families(GenericFamily::SystemUi, sans_families.iter().copied());
            self.context
                .collection
                .append_generic_families(GenericFamily::UiSansSerif, sans_families.iter().copied());
        }
        if !emoji_families.is_empty() {
            self.context
                .collection
                .append_generic_families(GenericFamily::Emoji, emoji_families.iter().copied());
        }

        if count > 0 {
            self.local_generation = self.local_generation.saturating_add(1);
        }
        Ok(count)
    }

    /// Register raw `.ttf` / `.otf` / `.ttc` font bytes into this `FontSystem`.
    pub fn register_font_bytes(&mut self, bytes: Vec<u8>) -> TextResult<Vec<FontFaceInfo>> {
        self.register_font_bytes_with_family(bytes, None)
    }

    /// Register raw font bytes with an optional family-name override.
    pub fn register_font_bytes_with_family(
        &mut self,
        bytes: Vec<u8>,
        family_override: Option<&str>,
    ) -> TextResult<Vec<FontFaceInfo>> {
        self.register_shared_font(Arc::new(bytes), family_override)
    }

    /// Share the same owned font bytes between shaping, measurement and registry rebuilds.
    pub fn register_shared_font(
        &mut self,
        bytes: Arc<Vec<u8>>,
        family_override: Option<&str>,
    ) -> TextResult<Vec<FontFaceInfo>> {
        let meta = parse_font_meta(&bytes)?;
        let hash = meta.hash;

        self.instance_blobs
            .push((bytes.clone(), family_override.map(str::to_string)));
        let faces = self.register_blob_inner(bytes, hash, family_override);
        if faces.is_empty() {
            return Err(TextError::InvalidFontData(
                "fontique registered zero faces from font bytes".into(),
            ));
        }
        self.local_generation = self.local_generation.saturating_add(1);
        Ok(faces)
    }

    /// Synchronize any newly imported or bundled fonts from the process-global
    /// registry into this `FontSystem`.
    pub fn sync_global_registry(&mut self) {
        let current = font_generation();
        if current == self.synced_generation && self.synced_generation != 0 {
            return;
        }
        let (gen, blobs) = snapshot_registered_blobs();
        if gen == self.synced_generation && blobs.is_empty() {
            return;
        }

        // If an imported font was removed or replaced, rebuild the collection
        // cleanly so stale overrides do not linger.
        if self.synced_generation != 0 {
            self.context = build_font_context(self.system_fonts_enabled);
            self.registered_hashes.clear();
            self.coverage_blobs.clear();
            self.coverage_cache.clear();
            #[cfg(target_env = "ohos")]
            if self.system_fonts_enabled {
                let _ = self.load_ohos_font_dir(Path::new(crate::ohos_fonts::OHOS_SYSTEM_FONT_DIR));
            }
            let local_blobs = self.instance_blobs.clone();
            for (bytes, family_override) in local_blobs {
                let hash = content_hash(&bytes);
                let _ = self.register_blob_inner(bytes, hash, family_override.as_deref());
            }
        }

        for blob in blobs {
            let _ = self.register_blob_inner(blob.bytes, blob.hash, None);
        }
        self.synced_generation = gen;
    }

    fn register_blob_inner(
        &mut self,
        bytes: Arc<Vec<u8>>,
        hash: u64,
        family_override: Option<&str>,
    ) -> Vec<FontFaceInfo> {
        let _ = self.registered_hashes.insert(hash);
        self.note_coverage_blob(Arc::clone(&bytes));
        let blob = Blob::new(bytes);
        let info_override = family_override.map(|family_name| FontInfoOverride {
            family_name: Some(family_name),
            ..Default::default()
        });
        let registered = self.context.collection.register_fonts(blob, info_override);

        let mut infos = Vec::new();
        for (family_id, faces) in registered {
            let family = self
                .context
                .collection
                .family_name(family_id)
                .unwrap_or_default()
                .to_string();
            if self.registered_as_generic {
                self.add_generic_fallback(family_id, &family);
            }
            for face in faces {
                let style = match face.style() {
                    fontique::FontStyle::Normal => FontStyleKind::Normal,
                    _ => FontStyleKind::Italic,
                };
                infos.push(FontFaceInfo {
                    family: family.clone(),
                    weight: face.weight().value().round().clamp(1.0, 1000.0) as u16,
                    style,
                    is_variable: !face.axes().is_empty(),
                });
            }
        }
        infos
    }

    /// Effective generation combining process-global and instance-local font
    /// mutations.
    pub fn font_generation(&self) -> u64 {
        font_generation().saturating_add(self.local_generation)
    }

    /// List all font family names currently known to this `FontSystem`.
    pub fn family_names(&mut self) -> Vec<String> {
        self.sync_global_registry();
        self.context
            .collection
            .family_names()
            .map(str::to_string)
            .collect()
    }

    /// Return `true` if `family` is available in this `FontSystem`.
    pub fn has_family(&mut self, family: &str) -> bool {
        self.sync_global_registry();
        self.context.collection.family_id(family).is_some()
    }

    /// Bytes and collection index of `family`'s regular (normal style,
    /// weight 400) face, or the closest face it has. `None` when no
    /// registered, imported, or installed face carries that family name.
    pub fn regular_face_data(
        &mut self,
        family: &str,
    ) -> Option<(crate::icon_glyph::SharedFontData, u32)> {
        self.sync_global_registry();
        let context = &mut self.context;
        let id = context.collection.family_id(family)?;
        let info = context.collection.family(id)?;
        let font = info
            .match_font(
                fontique::FontWidth::NORMAL,
                fontique::FontStyle::Normal,
                fontique::FontWeight::NORMAL,
                false,
            )
            .or_else(|| info.default_font())?;
        let blob = font.load(Some(&mut context.source_cache))?;
        let (data, _id) = blob.into_raw_parts();
        Some((data, font.index()))
    }

    /// Whether system font discovery is enabled for this instance.
    pub fn system_fonts_enabled(&self) -> bool {
        self.system_fonts_enabled
    }

    /// Whether every visible character of `text` maps to a glyph in at least
    /// one registered face, so shaping it cannot fall through to `.notdef`.
    ///
    /// Always `true` when system font discovery is enabled: the platform
    /// font manager is the fallback of last resort there, and enumerating
    /// its full coverage up front would cost far more than it saves.
    pub fn covers_text(&mut self, text: &str) -> bool {
        if self.system_fonts_enabled {
            return true;
        }
        self.sync_global_registry();
        text.chars()
            .filter(|ch| !is_layout_neutral(*ch))
            .all(|ch| self.covers_char(ch))
    }

    fn covers_char(&mut self, ch: char) -> bool {
        if let Some(&hit) = self.coverage_cache.get(&ch) {
            return hit;
        }
        let hit = self
            .coverage_blobs
            .iter()
            .any(|bytes| blob_maps_char(bytes, ch));
        self.coverage_cache.insert(ch, hit);
        hit
    }

    fn add_generic_fallback(&mut self, family_id: fontique::FamilyId, family: &str) {
        let generics: &[GenericFamily] = if family.to_ascii_lowercase().contains("emoji") {
            &[GenericFamily::Emoji]
        } else {
            &[
                GenericFamily::SansSerif,
                GenericFamily::SystemUi,
                GenericFamily::UiSansSerif,
            ]
        };
        for generic in generics {
            let already = self
                .context
                .collection
                .generic_families(*generic)
                .any(|id| id == family_id);
            if !already {
                self.context
                    .collection
                    .append_generic_families(*generic, std::iter::once(family_id));
            }
        }
    }

    fn note_coverage_blob(&mut self, bytes: Arc<Vec<u8>>) {
        self.coverage_blobs.push(bytes);
        // A new face can only add coverage, but cached misses must be retried.
        self.coverage_cache.retain(|_, hit| *hit);
    }

    pub(crate) fn context_mut(&mut self) -> &mut FontContext {
        self.sync_global_registry();
        &mut self.context
    }
}

impl Default for FontSystem {
    fn default() -> Self {
        Self::new()
    }
}

fn build_font_context(system_fonts: bool) -> FontContext {
    let collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts,
    });
    FontContext {
        collection,
        source_cache: SourceCache::default(),
    }
}

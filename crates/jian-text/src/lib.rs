//! `jian-text` — pure-Rust typography, shaping, measurement, editable text
//! geometry, and subpixel glyph rasterization for Jian.
//!
//! Built on `parley` + `fontique` + `skrifa` + `zeno` with zero C/Skia
//! dependencies, zero duplicate OpenType parsers, and full
//! `wasm32-unknown-unknown` compatibility. All third-party typography types
//! remain private behind this crate's public API (anti-corruption layer per
//! Program I §1.4 / §7 risk #4).

mod emoji;
pub mod error;
mod font_coverage;
pub mod font_registry;
pub mod font_stack;
pub mod font_system;
pub mod geometry;
pub mod icon_glyph;
pub mod intl_segmenter;
pub mod layout;
pub mod layout_freeze;
pub mod measure;
pub mod ohos_fonts;
#[cfg(feature = "rasterizer")]
pub mod rasterizer;
#[cfg(feature = "rasterizer")]
mod rasterizer_color;
pub mod web_fonts;

pub use error::{TextError, TextResult};
pub use font_registry::{
    font_generation, list_bundled_families, list_imported_families, parse_font_meta,
    register_bundled_fonts, register_imported_font, remove_imported_font, FamilyMeta, FontBlob,
    FontSource, ImportedFontMeta,
};
pub use font_stack::{
    concrete_family_candidates, parse_font_family_stack, split_font_family_stack, FontFamilyItem,
    GenericFontFamily,
};
pub use font_system::{FontFaceInfo, FontFaceRef, FontSystem};
pub use geometry::{JianTextField, JianTextGeometry};
pub use icon_glyph::{
    icon_square, parse_icon_code_point, resolve_icon_glyph, IconFontFace, IconGlyph,
    IconGlyphLookup, IconGlyphResolver, SharedFontData, MISSING_ICON_ALPHA, MISSING_ICON_PATH,
    MISSING_ICON_VIEWBOX,
};
pub use intl_segmenter::{
    is_browser_intl_segmenter_available, requires_dictionary_segmenter, IntlSegmenterBridge,
    LineBreakOpportunity, SegmentGranularity, SegmentResult, SegmenterSource, TextSegment,
};
pub use layout::{
    ParagraphSpec, PositionedGlyph, ShapedGlyphRun, ShapedLayout, ShapedLine, ShapedLineMetrics,
    TextAlign, TextShaper,
};
pub use layout_freeze::{FrozenLineRange, FrozenNodeLayout, LayoutFreezeSnapshot};
pub use measure::JianMeasure;
pub use ohos_fonts::{classify_ohos_font_filename, OhosFontCategory, OHOS_SYSTEM_FONT_DIR};
#[cfg(not(target_arch = "wasm32"))]
pub use ohos_fonts::{scan_default_ohos_fonts, scan_ohos_font_dir, ScannedOhosFont};
#[cfg(feature = "rasterizer")]
pub use rasterizer::{
    GlyphBitmapFormat, GlyphRasterizer, RasterKey, RasterRequest, RasterizedGlyph, SubpixelBin,
};
pub use web_fonts::{
    FontChunkStatus, LazyFontReflowResult, UnicodeRange, Utf16SelectionState, WebFontChunk,
    WebFontDelivery, INITIAL_LATIN_BUDGET_BYTES,
};

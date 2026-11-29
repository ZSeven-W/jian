//! Web font delivery, unicode-range chunking, and selection-preserving
//! lazy-font reflow helpers (spec §4.5.3).
//!
//! Because `wasm32` hosts cannot enumerate OS system fonts directly, fonts are
//! delivered in two tiers:
//! 1. An initial Latin UI subset (`<= 150 KiB`, [`INITIAL_LATIN_BUDGET_BYTES`]).
//! 2. On-demand document font subsets / CJK unicode-range chunks (Google Fonts
//!    style `U+XXXX-YYYY` descriptors) loaded lazily when characters in their
//!    range appear in a document.
//!
//! While a chunk is pending, layout renders with fallback metrics; once the
//! chunk's bytes arrive via [`WebFontDelivery::commit_loaded_chunk`],
//! [`WebFontDelivery::reflow_preserving_selection`] re-shapes the paragraph and
//! preserves UTF-16 selection/composing offsets across valid codepoint
//! boundaries.

use jian_core::geometry::Rect;
use jian_core::render::{normalize_utf16_offset, FieldKey, TextGeometry};

use crate::error::{TextError, TextResult};
use crate::font_registry::{font_generation, register_imported_font, FontBlob};
use crate::font_system::FontSystem;
use crate::geometry::{JianTextField, JianTextGeometry};
use crate::layout::{ParagraphSpec, ShapedLayout, TextShaper};

/// Spec §4.5.3 budget for the initial UI Latin font subset (`150 KiB`).
pub const INITIAL_LATIN_BUDGET_BYTES: usize = 150 * 1024;

/// Inclusive Unicode scalar codepoint range (`start..=end`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnicodeRange {
    pub start: u32,
    pub end: u32,
}

impl UnicodeRange {
    /// Construct a validated inclusive Unicode range (`start <= end <= 0x10FFFF`).
    pub fn new(start: u32, end: u32) -> TextResult<Self> {
        if start > end || end > 0x0010_FFFF {
            return Err(TextError::InvalidParameter(format!(
                "invalid unicode range U+{start:04X}-U+{end:04X}"
            )));
        }
        Ok(Self { start, end })
    }

    /// Returns `true` if `ch` lies inside `[start, end]`.
    pub const fn contains(self, ch: char) -> bool {
        let cp = ch as u32;
        cp >= self.start && cp <= self.end
    }

    /// Parse a CSS `unicode-range` list such as `"U+0000-00FF, U+4E00-9FFF, U+30??"`.
    pub fn parse_css_list(spec: &str) -> TextResult<Vec<Self>> {
        let mut ranges = Vec::new();
        for raw_token in spec.split(',') {
            let token = raw_token.trim();
            if token.is_empty() {
                continue;
            }
            let body = token
                .strip_prefix("U+")
                .or_else(|| token.strip_prefix("u+"))
                .ok_or_else(|| {
                    TextError::InvalidParameter(format!(
                        "unicode-range token missing U+ prefix: '{token}'"
                    ))
                })?;

            if let Some((lo_str, hi_str)) = body.split_once('-') {
                let lo = parse_hex_u32(lo_str)?;
                let hi = parse_hex_u32(hi_str)?;
                ranges.push(Self::new(lo, hi)?);
            } else if body.contains('?') {
                let lo_str = body.replace('?', "0");
                let hi_str = body.replace('?', "F");
                let lo = parse_hex_u32(&lo_str)?;
                let hi = parse_hex_u32(&hi_str)?;
                ranges.push(Self::new(lo, hi)?);
            } else {
                let cp = parse_hex_u32(body)?;
                ranges.push(Self::new(cp, cp)?);
            }
        }
        if ranges.is_empty() {
            return Err(TextError::InvalidParameter(
                "unicode-range list is empty".to_owned(),
            ));
        }
        Ok(ranges)
    }
}

fn parse_hex_u32(hex: &str) -> TextResult<u32> {
    if hex.is_empty() || hex.len() > 6 {
        return Err(TextError::InvalidParameter(format!(
            "invalid hex codepoint '{hex}'"
        )));
    }
    u32::from_str_radix(hex, 16)
        .map_err(|_| TextError::InvalidParameter(format!("invalid hex codepoint '{hex}'")))
}

/// Download/registration lifecycle state of one web font chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontChunkStatus {
    Pending,
    Loading,
    Loaded,
    Failed,
}

/// Descriptor for one subset/unicode-range web font chunk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WebFontChunk {
    pub id: String,
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    pub url: String,
    pub unicode_ranges: Vec<UnicodeRange>,
    pub estimated_bytes: usize,
    pub is_initial_ui_subset: bool,
    pub status: FontChunkStatus,
}

impl WebFontChunk {
    /// Returns `true` if `ch` is covered by any of this chunk's unicode ranges.
    pub fn covers_char(&self, ch: char) -> bool {
        self.unicode_ranges.iter().any(|range| range.contains(ch))
    }

    /// Returns `true` if any character in `text` falls within this chunk's ranges.
    pub fn covers_text(&self, text: &str) -> bool {
        text.chars().any(|ch| self.covers_char(ch))
    }
}

/// UTF-16 selection and optional IME composing range preserved across lazy font
/// reflows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Utf16SelectionState {
    pub anchor_utf16: u32,
    pub focus_utf16: u32,
    pub composing_utf16: Option<(u32, u32)>,
}

impl Utf16SelectionState {
    /// Create a collapsed caret selection at `offset_utf16`.
    pub const fn caret(offset_utf16: u32) -> Self {
        Self {
            anchor_utf16: offset_utf16,
            focus_utf16: offset_utf16,
            composing_utf16: None,
        }
    }

    /// Clamp and snap every UTF-16 offset onto valid UTF-16 codepoint
    /// boundaries for `text` (never splitting a surrogate pair).
    pub fn clamp_for_text(self, text: &str) -> Self {
        let anchor_utf16 = normalize_utf16_offset(text, self.anchor_utf16);
        let focus_utf16 = normalize_utf16_offset(text, self.focus_utf16);
        let composing_utf16 = self.composing_utf16.map(|(start, end)| {
            let s = normalize_utf16_offset(text, start);
            let e = normalize_utf16_offset(text, end);
            if s <= e {
                (s, e)
            } else {
                (e, s)
            }
        });
        Self {
            anchor_utf16,
            focus_utf16,
            composing_utf16,
        }
    }
}

/// Output of [`WebFontDelivery::reflow_preserving_selection`].
#[derive(Clone)]
pub struct LazyFontReflowResult {
    /// Current global font registry generation after reflow.
    pub font_generation: u64,
    /// Newly shaped paragraph layout.
    pub layout: ShapedLayout,
    /// Preserved UTF-16 selection/composing offsets snapped to valid boundaries.
    pub selection: Utf16SelectionState,
    /// Updated caret rectangle when a [`JianTextGeometry`] field was refreshed.
    pub caret_rect: Option<Rect>,
    /// `true` when `font_generation` had advanced since `previous_generation`.
    pub reflowed: bool,
}

/// Web font delivery manifest and lazy-load coordinator (spec §4.5.3).
#[derive(Clone, Debug, Default)]
pub struct WebFontDelivery {
    chunks: Vec<WebFontChunk>,
}

impl WebFontDelivery {
    /// Create an empty web font delivery coordinator.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a font chunk descriptor (replaces an existing chunk with the
    /// same `id`).
    pub fn register_chunk(&mut self, chunk: WebFontChunk) {
        if let Some(existing) = self.chunks.iter_mut().find(|c| c.id == chunk.id) {
            *existing = chunk;
        } else {
            self.chunks.push(chunk);
        }
    }

    /// All registered chunk descriptors.
    pub fn chunks(&self) -> &[WebFontChunk] {
        &self.chunks
    }

    /// Total estimated byte size of chunks marked `is_initial_ui_subset`.
    pub fn initial_latin_bytes(&self) -> usize {
        self.chunks
            .iter()
            .filter(|c| c.is_initial_ui_subset)
            .map(|c| c.estimated_bytes)
            .sum()
    }

    /// Returns `true` when initial UI font subset bytes stay within the spec
    /// §4.5.3 `<= 150 KiB` budget.
    pub fn within_initial_latin_budget(&self) -> bool {
        self.initial_latin_bytes() <= INITIAL_LATIN_BUDGET_BYTES
    }

    /// Find all `Pending` chunks matching `(family, weight, italic)` whose
    /// `unicode_ranges` cover at least one character in `text`.
    pub fn required_chunks_for_text(
        &self,
        family: &str,
        weight: u16,
        italic: bool,
        text: &str,
    ) -> Vec<&WebFontChunk> {
        let needle = family.trim();
        self.chunks
            .iter()
            .filter(|chunk| {
                chunk.status == FontChunkStatus::Pending
                    && chunk.family.eq_ignore_ascii_case(needle)
                    && chunk.weight == weight
                    && chunk.italic == italic
                    && chunk.covers_text(text)
            })
            .collect()
    }

    /// Transition a chunk to [`FontChunkStatus::Loading`].
    pub fn mark_loading(&mut self, chunk_id: &str) -> TextResult<()> {
        let chunk = self.chunk_mut(chunk_id)?;
        chunk.status = FontChunkStatus::Loading;
        Ok(())
    }

    /// Transition a chunk to [`FontChunkStatus::Failed`].
    pub fn mark_failed(&mut self, chunk_id: &str) -> TextResult<()> {
        let chunk = self.chunk_mut(chunk_id)?;
        chunk.status = FontChunkStatus::Failed;
        Ok(())
    }

    /// Register fetched TTF/OTF/TTC bytes into `jian-text`'s process font
    /// registry and mark `chunk_id` as [`FontChunkStatus::Loaded`].
    pub fn commit_loaded_chunk(
        &mut self,
        chunk_id: &str,
        font_bytes: Vec<u8>,
    ) -> TextResult<FontBlob> {
        // Verify chunk exists before registering bytes globally.
        let _ = self.chunk_mut(chunk_id)?;
        let blob = register_imported_font(font_bytes)?;
        let chunk = self.chunk_mut(chunk_id)?;
        chunk.status = FontChunkStatus::Loaded;
        Ok(blob)
    }

    /// Re-shape a paragraph after lazy font delivery while preserving UTF-16
    /// selection & composing offsets and optionally refreshing a
    /// [`JianTextGeometry`] editable field for the updated caret rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn reflow_preserving_selection(
        &self,
        shaper: &mut TextShaper,
        font_system: &mut FontSystem,
        spec: &ParagraphSpec<'_>,
        selection: Utf16SelectionState,
        previous_generation: u64,
        geometry_update: Option<(&JianTextGeometry, FieldKey, JianTextField)>,
    ) -> LazyFontReflowResult {
        let current_gen = font_generation();
        let reflowed = current_gen != previous_generation;
        let layout = shaper.shape(font_system, spec);
        let clamped_selection = selection.clamp_for_text(layout.text());
        let caret_rect = geometry_update.and_then(|(geometry, key, field)| {
            geometry.set_field(key.clone(), field);
            geometry.caret_rect(&key, clamped_selection.focus_utf16)
        });
        LazyFontReflowResult {
            font_generation: current_gen,
            layout,
            selection: clamped_selection,
            caret_rect,
            reflowed,
        }
    }

    fn chunk_mut(&mut self, chunk_id: &str) -> TextResult<&mut WebFontChunk> {
        self.chunks
            .iter_mut()
            .find(|c| c.id == chunk_id)
            .ok_or_else(|| TextError::FontNotFound {
                family: chunk_id.to_owned(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::TextAlign;
    use jian_core::geometry::rect;
    use jian_core::layout::measure::{FontStyleKind, StyledRun};

    #[test]
    fn parses_css_unicode_ranges_and_selects_required_cjk_chunks() {
        let latin = UnicodeRange::parse_css_list("U+0000-00FF, U+20??").expect("parse latin");
        assert_eq!(latin.len(), 2);
        assert!(latin[0].contains('A'));
        assert!(latin[1].contains('\u{2014}'));

        let cjk = UnicodeRange::parse_css_list("U+4E00-9FFF, U+3000-303F").expect("parse cjk");
        assert!(cjk[0].contains('设'));
        assert!(cjk[1].contains('。'));
        assert!(UnicodeRange::parse_css_list("0000-00FF").is_err());

        let mut delivery = WebFontDelivery::new();
        delivery.register_chunk(WebFontChunk {
            id: "inter-latin".into(),
            family: "Inter".into(),
            weight: 400,
            italic: false,
            url: "/fonts/inter-latin.woff2".into(),
            unicode_ranges: latin,
            estimated_bytes: 48 * 1024,
            is_initial_ui_subset: true,
            status: FontChunkStatus::Loaded,
        });
        delivery.register_chunk(WebFontChunk {
            id: "noto-sc-01".into(),
            family: "Noto Sans SC".into(),
            weight: 400,
            italic: false,
            url: "/fonts/noto-sc-01.woff2".into(),
            unicode_ranges: cjk,
            estimated_bytes: 95 * 1024,
            is_initial_ui_subset: false,
            status: FontChunkStatus::Pending,
        });

        assert!(delivery.within_initial_latin_budget());
        assert_eq!(delivery.initial_latin_bytes(), 48 * 1024);

        let needed_latin_only =
            delivery.required_chunks_for_text("Noto Sans SC", 400, false, "Hello");
        assert!(needed_latin_only.is_empty());

        let needed_cjk =
            delivery.required_chunks_for_text("Noto Sans SC", 400, false, "Hello 设计");
        assert_eq!(needed_cjk.len(), 1);
        assert_eq!(needed_cjk[0].id, "noto-sc-01");

        delivery.mark_loading("noto-sc-01").expect("mark loading");
        assert!(delivery
            .required_chunks_for_text("Noto Sans SC", 400, false, "设计")
            .is_empty());
    }

    #[test]
    fn lazy_font_reflow_preserves_utf16_selection_and_updates_caret() {
        let mut delivery = WebFontDelivery::new();
        delivery.register_chunk(WebFontChunk {
            id: "roboto-latin".into(),
            family: "Roboto".into(),
            weight: 400,
            italic: false,
            url: "/fonts/roboto-latin.ttf".into(),
            unicode_ranges: UnicodeRange::parse_css_list("U+0000-00FF").unwrap(),
            estimated_bytes: 60 * 1024,
            is_initial_ui_subset: true,
            status: FontChunkStatus::Pending,
        });

        let text = "Hi 😀 world";
        // "Hi " = 3 UTF-16 units; "😀" = 2 UTF-16 units (3..5); offset 4 splits surrogate!
        let raw_selection = Utf16SelectionState {
            anchor_utf16: 3,
            focus_utf16: 4, // interior of surrogate pair -> must snap safely
            composing_utf16: Some((6, 11)),
        };

        let before_gen = font_generation();
        let roboto_bytes = include_bytes!("../../jian-host-web/assets/fonts/Roboto-Regular.ttf");
        let meta = delivery
            .commit_loaded_chunk("roboto-latin", roboto_bytes.to_vec())
            .expect("commit roboto chunk");
        assert!(!meta.family.is_empty());

        let runs = [StyledRun {
            text,
            font_family: Some("Roboto"),
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyleKind::Normal,
            letter_spacing: 0.0,
        }];
        let spec = ParagraphSpec {
            runs: &runs,
            line_height: 1.2,
            max_width: Some(240.0),
            align: TextAlign::Start,
            quantize: false,
        };
        let geometry = JianTextGeometry::new();
        let key = FieldKey::new("input-1");
        let mut field = JianTextField::new(text, rect(0.0, 0.0, 240.0, 40.0));
        field.font_family = "Roboto".to_owned();
        field.font_size = 16.0;

        let mut fs = FontSystem::new();
        let mut shaper = TextShaper::new();
        let result = delivery.reflow_preserving_selection(
            &mut shaper,
            &mut fs,
            &spec,
            raw_selection,
            before_gen,
            Some((&geometry, key, field)),
        );

        assert!(result.reflowed);
        assert!(result.font_generation > before_gen);
        assert_eq!(result.selection.anchor_utf16, 3);
        assert!(
            result.selection.focus_utf16 == 3 || result.selection.focus_utf16 == 5,
            "focus must snap to surrogate boundary, got {}",
            result.selection.focus_utf16
        );
        assert_eq!(result.selection.composing_utf16, Some((6, 11)));
        let caret = result.caret_rect.expect("caret rect computed");
        assert!(caret.size.height > 10.0);
    }
}

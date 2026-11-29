//! Browser `Intl.Segmenter` bridge on `wasm32` with deterministic pure-Rust
//! fallback on native/OHOS hosts (spec §4.5.3 & §6.3).
//!
//! WebAssembly builds omit `parley/complex-scripts` ICU break dictionaries to
//! stay inside the `<= 6.50 MiB` brotli budget. When the opt-in
//! `wasm-intl-segmenter` feature is enabled on `wasm32-unknown-unknown`, this
//! module invokes the browser's built-in `Intl.Segmenter` via
//! `js_sys::Reflect` for Thai, Lao, Khmer, Myanmar, and CJK word/line-break
//! and grapheme segmentation. When unavailable (or on non-wasm targets), it
//! falls back cleanly to `unicode-segmentation` + script-aware break heuristics.

use unicode_segmentation::UnicodeSegmentation;

/// Segmentation granularity mirroring `Intl.Segmenter`'s `granularity` option.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SegmentGranularity {
    Grapheme,
    Word,
    Sentence,
}

impl SegmentGranularity {
    /// Canonical JavaScript option value for `new Intl.Segmenter(locale, { granularity })`.
    pub const fn as_js_str(self) -> &'static str {
        match self {
            Self::Grapheme => "grapheme",
            Self::Word => "word",
            Self::Sentence => "sentence",
        }
    }
}

/// Provenance of a [`SegmentResult`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SegmenterSource {
    /// Produced by the browser's `globalThis.Intl.Segmenter` on `wasm32`.
    BrowserIntlSegmenter,
    /// Produced by the pure-Rust `unicode-segmentation` fallback.
    UnicodeFallback,
}

/// One text segment with both UTF-8 byte offsets and UTF-16 code-unit offsets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TextSegment {
    pub byte_start: usize,
    pub byte_end: usize,
    pub utf16_start: usize,
    pub utf16_end: usize,
    pub text: String,
    pub is_word_like: bool,
}

/// A valid line-break opportunity in a string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineBreakOpportunity {
    pub byte_offset: usize,
    pub utf16_offset: usize,
    /// `true` for hard line breaks (`\n`, `\r\n`, `\u{2028}`, `\u{2029}`).
    pub mandatory: bool,
}

/// Output of [`IntlSegmenterBridge::segment`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SegmentResult {
    pub source: SegmenterSource,
    pub locale: String,
    pub granularity: SegmentGranularity,
    pub segments: Vec<TextSegment>,
}

/// Returns `true` if `text` contains any script that benefits from browser
/// `Intl.Segmenter` dictionary-based segmentation on `wasm32` (Thai, Lao,
/// Khmer, Myanmar, or CJK ideographs/kana).
pub fn requires_dictionary_segmenter(text: &str) -> bool {
    text.chars().any(is_dictionary_or_cjk_char)
}

/// Returns `true` when running on `wasm32` with `feature = "wasm-intl-segmenter"`
/// AND `globalThis.Intl.Segmenter` is a constructible function.
pub fn is_browser_intl_segmenter_available() -> bool {
    #[cfg(all(target_arch = "wasm32", feature = "wasm-intl-segmenter"))]
    {
        wasm_impl::resolve_intl_segmenter_ctor().is_some()
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "wasm-intl-segmenter")))]
    {
        false
    }
}

/// Cross-platform bridge to `Intl.Segmenter` (on `wasm32` with
/// `wasm-intl-segmenter`) with deterministic pure-Rust fallback.
#[derive(Clone, Debug)]
pub struct IntlSegmenterBridge {
    locale: String,
}

impl Default for IntlSegmenterBridge {
    fn default() -> Self {
        Self::new("en")
    }
}

impl IntlSegmenterBridge {
    /// Construct a segmenter bridge for a BCP-47 locale tag (e.g. `"th"`,
    /// `"zh-CN"`, `"ja"`, `"km"`, `"lo"`, `"my"`, `"en"`).
    pub fn new(locale: impl Into<String>) -> Self {
        let raw = locale.into();
        let locale = if raw.trim().is_empty() {
            "en".to_owned()
        } else {
            raw
        };
        Self { locale }
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Segment `text` at the requested [`SegmentGranularity`].
    ///
    /// Uses browser `Intl.Segmenter` on `wasm32` when enabled and available,
    /// falling back transparently to pure-Rust Unicode segmentation otherwise.
    pub fn segment(&self, text: &str, granularity: SegmentGranularity) -> SegmentResult {
        #[cfg(all(target_arch = "wasm32", feature = "wasm-intl-segmenter"))]
        if let Some(result) = wasm_impl::segment_via_browser(&self.locale, text, granularity) {
            return result;
        }
        segment_fallback(&self.locale, text, granularity)
    }

    /// Compute candidate line-break opportunities for `text`.
    ///
    /// Preserves mandatory newlines (`\n`, `\r\n`, `U+2028`, `U+2029`), splits
    /// after whitespace/hyphens and at word boundaries returned by
    /// `Intl.Segmenter` (crucial for spaceless Thai/Lao/Khmer/Myanmar/CJK),
    /// and never splits inside multi-byte UTF-8 sequences or surrogate pairs.
    pub fn line_break_opportunities(&self, text: &str) -> Vec<LineBreakOpportunity> {
        if text.is_empty() {
            return Vec::new();
        }
        let word_result = self.segment(text, SegmentGranularity::Word);
        let mut breaks: Vec<LineBreakOpportunity> = Vec::new();

        for seg in &word_result.segments {
            if seg.text.contains('\n')
                || seg.text.contains('\u{2028}')
                || seg.text.contains('\u{2029}')
            {
                push_break(
                    &mut breaks,
                    LineBreakOpportunity {
                        byte_offset: seg.byte_end,
                        utf16_offset: seg.utf16_end,
                        mandatory: true,
                    },
                );
                continue;
            }
            if seg.byte_end == text.len() {
                continue;
            }
            let is_space = seg.text.chars().all(char::is_whitespace);
            let ends_with_hyphen = seg.text.ends_with('-') || seg.text.ends_with('\u{2010}');
            let is_cjk_or_dict = seg.text.chars().any(is_dictionary_or_cjk_char);
            if is_space || ends_with_hyphen || is_cjk_or_dict {
                push_break(
                    &mut breaks,
                    LineBreakOpportunity {
                        byte_offset: seg.byte_end,
                        utf16_offset: seg.utf16_end,
                        mandatory: false,
                    },
                );
            }
        }

        // Always allow a final soft break at the end of the string if not already mandatory.
        let end_utf16 = text.encode_utf16().count();
        push_break(
            &mut breaks,
            LineBreakOpportunity {
                byte_offset: text.len(),
                utf16_offset: end_utf16,
                mandatory: false,
            },
        );
        breaks
    }

    /// Convert raw UTF-16 segment tuples `(utf16_index, segment_str, is_word_like)`
    /// (the exact shape returned by JS `Intl.Segmenter`) into a [`SegmentResult`].
    pub fn from_utf16_segment_records(
        locale: &str,
        text: &str,
        granularity: SegmentGranularity,
        records: &[(usize, &str, bool)],
        source: SegmenterSource,
    ) -> SegmentResult {
        let utf16_to_utf8 = build_utf16_to_utf8_table(text);
        let mut segments = Vec::with_capacity(records.len());

        for &(utf16_start, seg_text, is_word_like) in records {
            let utf16_len = seg_text.encode_utf16().count();
            let utf16_end = (utf16_start + utf16_len).min(utf16_to_utf8.len().saturating_sub(1));
            let clamped_start = utf16_start.min(utf16_end);
            let byte_start = utf16_to_utf8[clamped_start];
            let byte_end = utf16_to_utf8[utf16_end];
            segments.push(TextSegment {
                byte_start,
                byte_end,
                utf16_start: clamped_start,
                utf16_end,
                text: seg_text.to_owned(),
                is_word_like,
            });
        }

        SegmentResult {
            source,
            locale: locale.to_owned(),
            granularity,
            segments,
        }
    }
}

fn push_break(out: &mut Vec<LineBreakOpportunity>, next: LineBreakOpportunity) {
    if let Some(last) = out.last_mut() {
        if last.byte_offset == next.byte_offset {
            last.mandatory |= next.mandatory;
            return;
        }
    }
    out.push(next);
}

fn build_utf16_to_utf8_table(text: &str) -> Vec<usize> {
    let mut table = Vec::with_capacity(text.len() + 1);
    for (byte_idx, ch) in text.char_indices() {
        table.push(byte_idx);
        if ch.len_utf16() == 2 {
            // Map interior surrogate index safely to the start of the scalar value.
            table.push(byte_idx);
        }
    }
    table.push(text.len());
    table
}

fn segment_fallback(locale: &str, text: &str, granularity: SegmentGranularity) -> SegmentResult {
    let mut segments = Vec::new();
    let mut utf16_cursor = 0usize;

    match granularity {
        SegmentGranularity::Grapheme => {
            for (byte_start, g) in text.grapheme_indices(true) {
                let u16_len = g.encode_utf16().count();
                segments.push(TextSegment {
                    byte_start,
                    byte_end: byte_start + g.len(),
                    utf16_start: utf16_cursor,
                    utf16_end: utf16_cursor + u16_len,
                    text: g.to_owned(),
                    is_word_like: g.chars().any(char::is_alphanumeric),
                });
                utf16_cursor += u16_len;
            }
        }
        SegmentGranularity::Word => {
            for (byte_start, w) in text.split_word_bound_indices() {
                let u16_len = w.encode_utf16().count();
                segments.push(TextSegment {
                    byte_start,
                    byte_end: byte_start + w.len(),
                    utf16_start: utf16_cursor,
                    utf16_end: utf16_cursor + u16_len,
                    text: w.to_owned(),
                    is_word_like: w.chars().any(char::is_alphanumeric),
                });
                utf16_cursor += u16_len;
            }
        }
        SegmentGranularity::Sentence => {
            for (byte_start, s) in text.split_sentence_bound_indices() {
                let u16_len = s.encode_utf16().count();
                segments.push(TextSegment {
                    byte_start,
                    byte_end: byte_start + s.len(),
                    utf16_start: utf16_cursor,
                    utf16_end: utf16_cursor + u16_len,
                    text: s.to_owned(),
                    is_word_like: s.chars().any(char::is_alphanumeric),
                });
                utf16_cursor += u16_len;
            }
        }
    }

    SegmentResult {
        source: SegmenterSource::UnicodeFallback,
        locale: locale.to_owned(),
        granularity,
        segments,
    }
}

fn is_dictionary_or_cjk_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0E00..=0x0E7F // Thai
        | 0x0E80..=0x0EFF // Lao
        | 0x1000..=0x109F // Myanmar
        | 0x1780..=0x17FF // Khmer
        | 0x3040..=0x30FF // Hiragana + Katakana
        | 0x3400..=0x4DBF // CJK Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
    )
}

#[cfg(all(target_arch = "wasm32", feature = "wasm-intl-segmenter"))]
mod wasm_impl {
    use super::{IntlSegmenterBridge, SegmentGranularity, SegmentResult, SegmenterSource};
    use js_sys::{Array, Function, Object, Reflect};
    use wasm_bindgen::{JsCast, JsValue};

    pub(super) fn resolve_intl_segmenter_ctor() -> Option<Function> {
        let global = js_sys::global();
        let intl = Reflect::get(&global, &JsValue::from_str("Intl")).ok()?;
        if intl.is_undefined() || intl.is_null() {
            return None;
        }
        let ctor = Reflect::get(&intl, &JsValue::from_str("Segmenter")).ok()?;
        ctor.dyn_into::<Function>().ok()
    }

    pub(super) fn segment_via_browser(
        locale: &str,
        text: &str,
        granularity: SegmentGranularity,
    ) -> Option<SegmentResult> {
        let ctor = resolve_intl_segmenter_ctor()?;
        let opts = Object::new();
        Reflect::set(
            &opts,
            &JsValue::from_str("granularity"),
            &JsValue::from_str(granularity.as_js_str()),
        )
        .ok()?;

        let args = Array::new();
        args.push(&JsValue::from_str(locale));
        args.push(&opts.into());

        let segmenter = Reflect::construct(&ctor, &args).ok()?;
        let segment_fn = Reflect::get(&segmenter, &JsValue::from_str("segment"))
            .ok()?
            .dyn_into::<Function>()
            .ok()?;

        let iter_args = Array::of1(&JsValue::from_str(text));
        let segments_iterable = Reflect::apply(&segment_fn, &segmenter, &iter_args).ok()?;
        let iter = js_sys::try_iter(&segments_iterable).ok()??;

        let mut raw_owned: Vec<(usize, String, bool)> = Vec::new();
        for item in iter {
            let entry = item.ok()?;
            let seg = Reflect::get(&entry, &JsValue::from_str("segment"))
                .ok()?
                .as_string()?;
            let index = Reflect::get(&entry, &JsValue::from_str("index"))
                .ok()?
                .as_f64()?
                .max(0.0) as usize;
            let is_word_like = Reflect::get(&entry, &JsValue::from_str("isWordLike"))
                .ok()
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            raw_owned.push((index, seg, is_word_like));
        }

        let borrowed: Vec<(usize, &str, bool)> = raw_owned
            .iter()
            .map(|(idx, s, wl)| (*idx, s.as_str(), *wl))
            .collect();
        Some(IntlSegmenterBridge::from_utf16_segment_records(
            locale,
            text,
            granularity,
            &borrowed,
            SegmenterSource::BrowserIntlSegmenter,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_thai_lao_khmer_myanmar_and_cjk_scripts() {
        assert!(!requires_dictionary_segmenter("Hello OpenPencil 123"));
        assert!(requires_dictionary_segmenter("ภาษาไทย"));
        assert!(requires_dictionary_segmenter("ພາສາລາວ"));
        assert!(requires_dictionary_segmenter("ភាសាខ្មែរ"));
        assert!(requires_dictionary_segmenter("မြန်မာဘာသာ"));
        assert!(requires_dictionary_segmenter("设计工具"));
        assert!(requires_dictionary_segmenter("こんにちは"));
    }

    #[test]
    fn maps_intl_segmenter_utf16_records_to_exact_utf8_byte_offsets_with_emoji_and_thai() {
        // "😀" = 2 UTF-16 units / 4 UTF-8 bytes; Thai "ภาษา" = 4 UTF-16 units / 12 UTF-8 bytes.
        let text = "😀ภาษาไทย";
        let records = [
            (0usize, "😀", false),
            (2usize, "ภาษา", true),
            (6usize, "ไทย", true),
        ];
        let result = IntlSegmenterBridge::from_utf16_segment_records(
            "th",
            text,
            SegmentGranularity::Word,
            &records,
            SegmenterSource::BrowserIntlSegmenter,
        );
        assert_eq!(result.source, SegmenterSource::BrowserIntlSegmenter);
        assert_eq!(result.segments.len(), 3);
        assert_eq!(
            &text[result.segments[0].byte_start..result.segments[0].byte_end],
            "😀"
        );
        assert_eq!(
            &text[result.segments[1].byte_start..result.segments[1].byte_end],
            "ภาษา"
        );
        assert_eq!(
            &text[result.segments[2].byte_start..result.segments[2].byte_end],
            "ไทย"
        );
        assert_eq!(result.segments[2].byte_end, text.len());
    }

    #[test]
    fn fallback_segments_graphemes_preserving_zwj_emoji_and_computes_line_breaks() {
        let bridge = IntlSegmenterBridge::new("zh-CN");
        let graphemes = bridge.segment("A👨‍👩‍👧‍👦设", SegmentGranularity::Grapheme);
        assert_eq!(graphemes.source, SegmenterSource::UnicodeFallback);
        assert_eq!(graphemes.segments.len(), 3);
        assert_eq!(graphemes.segments[1].text, "👨‍👩‍👧‍👦");

        let breaks = bridge.line_break_opportunities("Hello 设计\nworld");
        assert!(breaks
            .iter()
            .any(|b| b.mandatory && b.byte_offset == "Hello 设计\n".len()));
        assert!(breaks
            .iter()
            .all(|b| "Hello 设计\nworld".is_char_boundary(b.byte_offset)));
        assert_eq!(
            breaks.last().unwrap().byte_offset,
            "Hello 设计\nworld".len()
        );
    }
}

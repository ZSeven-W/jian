//! Icon-font glyph resolution: turn an `icon_font` node's
//! `(iconFontFamily, iconFontName)` into one vector outline.
//!
//! Icon fonts such as Material Symbols address their glyphs by name through
//! an OpenType ligature (`home` → one glyph) and also by private-use code
//! point (`U+E88A`). Other icon fonts (Font Awesome, Ionicons) only carry code
//! points plus `post` glyph names. [`IconFontFace::resolve`] tries, in order:
//!
//! 1. an explicit code point (`U+E88A`, `0xE88A`, ``, `&#xE88A;`,
//!    `&#59530;`, or the private-use character itself);
//! 2. the name shaped with the face's default features (`liga` / `rlig` /
//!    `calt`), accepted only when the whole name collapses into one glyph;
//!    kebab-case and upper-case spellings retry as Material's snake-case;
//! 3. an exact `post` / `CFF` glyph name;
//! 4. a bare hexadecimal code point (`e88a`), last because a hex string can
//!    also be a real ligature name (`face`, `add`).
//!
//! The outline comes back as SVG path data in a square `em × em` box with
//! y pointing down, placed the way a browser lays the glyph out at
//! `font-size: em; line-height: 1`: the advance centred horizontally and the
//! line's content area centred vertically. Hosts scale that box onto the
//! node's `min(width, height)` square, so the icon matches what the source
//! design (CSS, Figma, Pencil) showed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, GlyphNames, MetadataProvider};

use crate::font_registry::font_generation;
use crate::font_system::FontSystem;

/// Font bytes shared with the font collection without copying.
pub type SharedFontData = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// "Missing icon" placeholder drawn in place of an icon-font glyph whose
/// family or name does not resolve: the familiar `.notdef` box with a cross,
/// in a [`MISSING_ICON_VIEWBOX`]-unit square, y down, non-zero fill.
pub const MISSING_ICON_PATH: &str = "M3 3 H21 V21 H3 Z M4.5 4.5 V19.5 H19.5 V4.5 Z \
M4.5 6.6 L6.6 4.5 L19.5 17.4 L17.4 19.5 Z M17.4 4.5 L19.5 6.6 L6.6 19.5 L4.5 17.4 Z";

/// Side of the square [`MISSING_ICON_PATH`] is drawn in.
pub const MISSING_ICON_VIEWBOX: f32 = 24.0;

/// Alpha multiplier for [`MISSING_ICON_PATH`], so the placeholder reads as
/// a stand-in rather than a real glyph.
pub const MISSING_ICON_ALPHA: f32 = 0.6;

/// The square an icon paints into: `min(width, height)` on a side, centred
/// in the node's `(x, y, width, height)` box. Returns `(x, y, side)`.
pub fn icon_square(x: f32, y: f32, width: f32, height: f32) -> (f32, f32, f32) {
    let side = width.min(height).max(0.0);
    (x + (width - side) / 2.0, y + (height - side) / 2.0, side)
}

/// One resolved icon glyph outline.
#[derive(Clone, Debug, PartialEq)]
pub struct IconGlyph {
    /// Glyph id inside the resolving face.
    pub glyph_id: u32,
    /// SVG path data (absolute `M`/`L`/`Q`/`C`/`Z`) inside a `0..em` square,
    /// y down. Filled with the non-zero rule.
    pub path: Arc<str>,
    /// Side of the square box `path` is drawn in (the face's units per em).
    pub em: f32,
}

/// Outcome of resolving an icon by family + name.
#[derive(Clone, Debug, PartialEq)]
pub enum IconGlyphLookup {
    /// The family resolved and the name maps to a glyph with an outline.
    Found(Arc<IconGlyph>),
    /// No face for the family is registered, imported, or installed.
    MissingFamily,
    /// The family resolved, but the name maps to no drawable glyph.
    MissingGlyph,
}

impl IconGlyphLookup {
    /// The glyph, when one resolved.
    pub fn glyph(&self) -> Option<&Arc<IconGlyph>> {
        match self {
            Self::Found(glyph) => Some(glyph),
            Self::MissingFamily | Self::MissingGlyph => None,
        }
    }

    /// What to fill for this lookup: `(path, viewbox, alpha)` — the glyph
    /// outline in its em box at full strength, or [`MISSING_ICON_PATH`] at
    /// [`MISSING_ICON_ALPHA`] when the family or glyph is unavailable.
    pub fn paint_path(&self) -> (&str, f32, f32) {
        match self.glyph() {
            Some(glyph) => (&glyph.path, glyph.em, 1.0),
            None => (MISSING_ICON_PATH, MISSING_ICON_VIEWBOX, MISSING_ICON_ALPHA),
        }
    }
}

/// A font face prepared for repeated icon lookups.
pub struct IconFontFace {
    data: SharedFontData,
    index: u32,
    shaper: harfrust::Font,
}

impl std::fmt::Debug for IconFontFace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IconFontFace")
            .field("index", &self.index)
            .field("byte_len", &self.bytes().len())
            .finish()
    }
}

impl IconFontFace {
    /// Prepare the face at `index` of `data`; `None` when it does not parse.
    pub fn new(data: SharedFontData, index: u32) -> Option<Self> {
        FontRef::from_index(data.as_ref().as_ref(), index).ok()?;
        let shaper = harfrust::Font::new(Arc::clone(&data), index)?;
        Some(Self {
            data,
            index,
            shaper,
        })
    }

    /// Prepare face 0 of an owned font file.
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        Self::new(Arc::new(bytes), 0)
    }

    fn bytes(&self) -> &[u8] {
        self.data.as_ref().as_ref()
    }

    /// Resolve `name` to a drawable glyph of this face (see the module docs
    /// for the lookup order). `None` when nothing matches or the matching
    /// glyph has no outline.
    pub fn resolve(&self, name: &str) -> Option<IconGlyph> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let font = FontRef::from_index(self.bytes(), self.index).ok()?;
        let glyph_id = parse_icon_code_point(name)
            .and_then(|ch| font.charmap().map(ch))
            .or_else(|| self.ligature_candidates(name))
            .or_else(|| glyph_by_name(&font, name))
            .or_else(|| parse_bare_hex_code_point(name).and_then(|ch| font.charmap().map(ch)))?;
        icon_outline(&font, glyph_id)
    }

    fn ligature_candidates(&self, name: &str) -> Option<GlyphId> {
        let snake = name.replace(['-', ' '], "_");
        let lower = snake.to_ascii_lowercase();
        let candidates = [name, snake.as_str(), lower.as_str()];
        candidates
            .iter()
            .find_map(|candidate| self.shape_single_glyph(candidate))
    }

    /// Shape `text` with the face's default features; `Some` only when the
    /// whole string collapsed into one real glyph.
    fn shape_single_glyph(&self, text: &str) -> Option<GlyphId> {
        let mut buffer = harfrust::Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        harfrust::shape(
            &harfrust::ShaperFont::new(&self.shaper),
            &mut buffer,
            harfrust::ShapeOptions::new(),
        )
        .ok()?;
        match buffer.glyph_infos() {
            [only] if only.glyph_id != 0 => Some(GlyphId::new(only.glyph_id)),
            _ => None,
        }
    }
}

fn glyph_by_name(font: &FontRef<'_>, name: &str) -> Option<GlyphId> {
    let names = GlyphNames::new(font);
    names
        .iter()
        .find(|(gid, glyph_name)| {
            gid.to_u32() != 0 && !glyph_name.is_synthesized() && glyph_name.as_str() == name
        })
        .map(|(gid, _)| gid)
}

/// Explicit code-point spellings: `U+E88A`, `0xE88A`, ``, `\u{e88a}`,
/// `&#xE88A;`, `&#59530;`, or a single non-ASCII character (the private-use
/// glyph itself, as copied from a cheat sheet).
pub fn parse_icon_code_point(name: &str) -> Option<char> {
    let name = name.trim();
    let mut chars = name.chars();
    if let (Some(only), None) = (chars.next(), chars.next()) {
        return (!only.is_ascii()).then_some(only);
    }
    let lower = name.to_ascii_lowercase();
    let hex = lower
        .strip_prefix("u+")
        .or_else(|| lower.strip_prefix("0x"))
        .or_else(|| {
            lower
                .strip_prefix("\\u{")
                .and_then(|rest| rest.strip_suffix('}'))
        })
        .or_else(|| lower.strip_prefix("\\u"))
        .or_else(|| {
            lower
                .strip_prefix("&#x")
                .map(|rest| rest.strip_suffix(';').unwrap_or(rest))
        });
    if let Some(hex) = hex {
        return hex_code_point(hex);
    }
    let decimal = lower.strip_prefix("&#")?;
    let decimal = decimal.strip_suffix(';').unwrap_or(decimal);
    decimal.parse::<u32>().ok().and_then(char::from_u32)
}

fn parse_bare_hex_code_point(name: &str) -> Option<char> {
    (4..=6)
        .contains(&name.len())
        .then(|| hex_code_point(name))?
}

fn hex_code_point(hex: &str) -> Option<char> {
    if hex.is_empty() || hex.len() > 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
}

fn icon_outline(font: &FontRef<'_>, glyph_id: GlyphId) -> Option<IconGlyph> {
    let location = LocationRef::default();
    let metrics = font.metrics(Size::unscaled(), location);
    let em = f32::from(metrics.units_per_em.max(1));
    let advance = font
        .glyph_metrics(Size::unscaled(), location)
        .advance_width(glyph_id)
        .unwrap_or(em);
    // CSS `line-height: 1` centres the content area (ascent + |descent|)
    // in the em-high line box; the baseline then sits this far from the top.
    let baseline = em / 2.0 + (metrics.ascent + metrics.descent) / 2.0;
    let mut pen = SvgPathPen {
        d: String::new(),
        dx: (em - advance) / 2.0,
        baseline,
    };
    let outline = font.outline_glyphs().get(glyph_id)?;
    outline
        .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
        .ok()?;
    if pen.d.is_empty() {
        return None;
    }
    Some(IconGlyph {
        glyph_id: glyph_id.to_u32(),
        path: Arc::from(pen.d),
        em,
    })
}

/// Writes outline commands as SVG path data, flipping y into the box.
struct SvgPathPen {
    d: String,
    dx: f32,
    baseline: f32,
}

impl SvgPathPen {
    fn point(&mut self, x: f32, y: f32) {
        let _ = write!(
            self.d,
            "{} {}",
            fmt_coord(x + self.dx),
            fmt_coord(self.baseline - y)
        );
    }

    fn command(&mut self, cmd: char) {
        if !self.d.is_empty() {
            self.d.push(' ');
        }
        self.d.push(cmd);
    }
}

impl OutlinePen for SvgPathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.command('M');
        self.point(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.command('L');
        self.point(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.command('Q');
        self.point(cx0, cy0);
        self.d.push(' ');
        self.point(x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.command('C');
        self.point(cx0, cy0);
        self.d.push(' ');
        self.point(cx1, cy1);
        self.d.push(' ');
        self.point(x, y);
    }

    fn close(&mut self) {
        self.command('Z');
    }
}

fn fmt_coord(v: f32) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

/// Cached family → face → glyph resolution over one [`FontSystem`].
///
/// Results are cached per `(family, name)` and dropped whenever the global
/// font registry changes, so importing the missing icon font (or removing
/// it) is picked up on the next paint.
pub struct IconGlyphResolver {
    fonts: FontSystem,
    generation: u64,
    faces: HashMap<String, Option<Arc<IconFontFace>>>,
    glyphs: HashMap<(String, String), IconGlyphLookup>,
}

impl IconGlyphResolver {
    /// Resolve against `fonts` (system, bundled, and imported faces).
    pub fn new(fonts: FontSystem) -> Self {
        Self {
            fonts,
            generation: font_generation(),
            faces: HashMap::new(),
            glyphs: HashMap::new(),
        }
    }

    /// Resolve `name` in `family`.
    pub fn resolve(&mut self, family: &str, name: &str) -> IconGlyphLookup {
        let generation = font_generation();
        if generation != self.generation {
            self.generation = generation;
            self.faces.clear();
            self.glyphs.clear();
        }
        let family = family.trim();
        let key = (family.to_lowercase(), name.trim().to_string());
        if let Some(hit) = self.glyphs.get(&key) {
            return hit.clone();
        }
        let lookup = match self.face(family) {
            None => IconGlyphLookup::MissingFamily,
            Some(face) => face
                .resolve(name)
                .map(|glyph| IconGlyphLookup::Found(Arc::new(glyph)))
                .unwrap_or(IconGlyphLookup::MissingGlyph),
        };
        self.glyphs.insert(key, lookup.clone());
        lookup
    }

    /// Whether `family` resolves to a face at all.
    pub fn has_family(&mut self, family: &str) -> bool {
        self.face(family.trim()).is_some()
    }

    fn face(&mut self, family: &str) -> Option<Arc<IconFontFace>> {
        if family.is_empty() {
            return None;
        }
        let key = family.to_lowercase();
        if let Some(face) = self.faces.get(&key) {
            return face.clone();
        }
        let face = self
            .fonts
            .regular_face_data(family)
            .and_then(|(data, index)| IconFontFace::new(data, index))
            .map(Arc::new);
        self.faces.insert(key, face.clone());
        face
    }
}

thread_local! {
    static SHARED_RESOLVER: RefCell<Option<IconGlyphResolver>> = const { RefCell::new(None) };
}

/// Resolve an icon glyph against this thread's shared resolver, built on
/// [`FontSystem::new`] (platform fonts on native; registered and imported
/// faces everywhere). Paint paths call this every frame; hits are cached.
pub fn resolve_icon_glyph(family: &str, name: &str) -> IconGlyphLookup {
    SHARED_RESOLVER.with(|slot| {
        let mut slot = slot.borrow_mut();
        slot.get_or_insert_with(|| IconGlyphResolver::new(FontSystem::new()))
            .resolve(family, name)
    })
}

#[cfg(test)]
#[path = "icon_glyph_tests.rs"]
mod tests;

//! CSS `font-family` stack parsing and platform generic family mapping.
//!
//! Mirrors `jian-skia`'s CSS family parsing rules so `JianMeasure` and
//! `JianTextGeometry` resolve authored font stacks identically to Skia Paragraph.

/// CSS generic font family keywords.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GenericFontFamily {
    SystemUi,
    SansSerif,
    Serif,
    Monospace,
    Cursive,
    Fantasy,
    Emoji,
    UiSansSerif,
    UiSerif,
    UiMonospace,
    UiRounded,
}

/// One entry in a parsed CSS `font-family` stack.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum FontFamilyItem {
    Named(String),
    Generic(GenericFontFamily),
}

/// Parse a CSS `font-family` comma-separated stack, preserving authored order,
/// handling single/double quotes and backslash escapes.
pub fn split_font_family_stack(stack: &str) -> Vec<String> {
    let mut families = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;

    for ch in stack.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            ',' => push_trimmed(&mut families, &mut current),
            _ => current.push(ch),
        }
    }
    if escaped {
        current.push('\\');
    }
    push_trimmed(&mut families, &mut current);
    families
}

fn push_trimmed(families: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        families.push(trimmed.to_string());
    }
    current.clear();
}

/// Parse a CSS `font-family` stack into structured named/generic items.
pub fn parse_font_family_stack(stack: Option<&str>) -> Vec<FontFamilyItem> {
    let Some(stack) = stack else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for raw in split_font_family_stack(stack) {
        let item = match raw.to_ascii_lowercase().as_str() {
            "system-ui" => FontFamilyItem::Generic(GenericFontFamily::SystemUi),
            "-apple-system" | "blinkmacsystemfont" => {
                if cfg!(any(target_os = "macos", target_os = "ios")) {
                    FontFamilyItem::Generic(GenericFontFamily::SystemUi)
                } else {
                    continue;
                }
            }
            "sans-serif" => FontFamilyItem::Generic(GenericFontFamily::SansSerif),
            "serif" => FontFamilyItem::Generic(GenericFontFamily::Serif),
            "monospace" => FontFamilyItem::Generic(GenericFontFamily::Monospace),
            "cursive" => FontFamilyItem::Generic(GenericFontFamily::Cursive),
            "fantasy" => FontFamilyItem::Generic(GenericFontFamily::Fantasy),
            "emoji" => FontFamilyItem::Generic(GenericFontFamily::Emoji),
            "ui-sans-serif" => FontFamilyItem::Generic(GenericFontFamily::UiSansSerif),
            "ui-serif" => FontFamilyItem::Generic(GenericFontFamily::UiSerif),
            "ui-monospace" => FontFamilyItem::Generic(GenericFontFamily::UiMonospace),
            "ui-rounded" => FontFamilyItem::Generic(GenericFontFamily::UiRounded),
            _ => FontFamilyItem::Named(raw),
        };
        if !items.contains(&item) {
            items.push(item);
        }
    }
    items
}

/// Expand a CSS `font-family` stack into deduplicated platform family names
/// matching `jian-skia`'s concrete resolution order.
pub fn concrete_family_candidates(stack: Option<&str>) -> Vec<String> {
    let Some(stack) = stack else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for family in split_font_family_stack(stack) {
        let Some(concrete) = concrete_font_family(&family) else {
            continue;
        };
        if !candidates
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(concrete))
        {
            candidates.push(concrete.to_string());
        }
    }
    candidates
}

fn concrete_font_family(family: &str) -> Option<&str> {
    let lower = family.to_ascii_lowercase();
    match lower.as_str() {
        "system-ui" | "ui-sans-serif" | "ui-rounded" => Some(platform_system_ui_family()),
        "-apple-system" | "blinkmacsystemfont" => platform_apple_system_family(),
        "sans-serif" => Some(platform_sans_serif_family()),
        "serif" | "ui-serif" => Some(platform_serif_family()),
        "monospace" | "ui-monospace" => Some(platform_monospace_family()),
        _ => Some(family),
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn platform_system_ui_family() -> &'static str {
    ".AppleSystemUIFont"
}

#[cfg(target_os = "windows")]
fn platform_system_ui_family() -> &'static str {
    "Segoe UI"
}

#[cfg(target_env = "ohos")]
fn platform_system_ui_family() -> &'static str {
    "HarmonyOS Sans SC"
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_env = "ohos"
)))]
fn platform_system_ui_family() -> &'static str {
    "sans-serif"
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn platform_apple_system_family() -> Option<&'static str> {
    Some(".AppleSystemUIFont")
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
fn platform_apple_system_family() -> Option<&'static str> {
    None
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
fn platform_sans_serif_family() -> &'static str {
    "Arial"
}

#[cfg(target_env = "ohos")]
fn platform_sans_serif_family() -> &'static str {
    "HarmonyOS Sans SC"
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_env = "ohos"
)))]
fn platform_sans_serif_family() -> &'static str {
    "sans-serif"
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn platform_serif_family() -> &'static str {
    "Times"
}

#[cfg(target_os = "windows")]
fn platform_serif_family() -> &'static str {
    "Times New Roman"
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
fn platform_serif_family() -> &'static str {
    "serif"
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn platform_monospace_family() -> &'static str {
    "Menlo"
}

#[cfg(target_os = "windows")]
fn platform_monospace_family() -> &'static str {
    "Consolas"
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
fn platform_monospace_family() -> &'static str {
    "monospace"
}

/// System fonts tried after every authored stack, before script fallback.
///
/// Script fallback picks one family per script from a single sample character
/// and without a locale. On Windows that is often a Japanese font, which lacks
/// simplified Chinese characters, and symbols such as `\u{2318}` have no usable
/// fallback on Windows or Apple systems at all.
pub(crate) fn system_fallback_families() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        static FAMILIES: std::sync::OnceLock<&[&str]> = std::sync::OnceLock::new();
        FAMILIES.get_or_init(|| {
            windows_fallback_families(&sys_locale::get_locale().unwrap_or_default())
        })
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        &["Apple Symbols", "Menlo", "Zapf Dingbats"]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "ios")))]
    {
        &[]
    }
}

/// The shapes of many Han characters differ by language, so the font of the
/// user's language comes first. Microsoft YaHei covers what the others lack.
#[cfg(any(target_os = "windows", test))]
fn windows_fallback_families(locale: &str) -> &'static [&'static str] {
    let locale = locale.to_ascii_lowercase().replace('_', "-");
    let tags: Vec<&str> = locale.split('-').collect();
    let traditional = !tags.contains(&"hans")
        && ["hant", "tw", "hk", "mo"]
            .iter()
            .any(|tag| tags.contains(tag));
    match tags.first().copied() {
        Some("ja") => &[
            "Yu Gothic UI",
            "Microsoft YaHei",
            "SimSun",
            "Segoe UI Symbol",
        ],
        Some("ko") => &[
            "Malgun Gothic",
            "Microsoft YaHei",
            "SimSun",
            "Segoe UI Symbol",
        ],
        Some("zh") if traditional => &[
            "Microsoft JhengHei",
            "Microsoft YaHei",
            "SimSun",
            "Segoe UI Symbol",
        ],
        _ => &["Microsoft YaHei", "SimSun", "Segoe UI Symbol"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_fallback_starts_with_the_font_of_the_user_language() {
        for (locale, first) in [
            ("zh-CN", "Microsoft YaHei"),
            ("zh-Hans-HK", "Microsoft YaHei"),
            ("zh-Hant-TW", "Microsoft JhengHei"),
            ("zh_HK", "Microsoft JhengHei"),
            ("ja-JP", "Yu Gothic UI"),
            ("ko", "Malgun Gothic"),
            ("en-US", "Microsoft YaHei"),
            ("", "Microsoft YaHei"),
        ] {
            let families = windows_fallback_families(locale);
            assert_eq!(families[0], first, "{locale}");
            assert!(families.contains(&"Microsoft YaHei"), "{locale}");
        }
    }

    #[test]
    fn splits_quoted_and_escaped_family_names() {
        assert_eq!(
            split_font_family_stack(r#""ACME, Display", 'DM Sans', Inter, sans-serif"#),
            vec!["ACME, Display", "DM Sans", "Inter", "sans-serif"]
        );
    }

    #[test]
    fn parses_generics_and_deduplicates() {
        let items = parse_font_family_stack(Some("Inter, sans-serif, SANS-SERIF, monospace"));
        assert_eq!(
            items,
            vec![
                FontFamilyItem::Named("Inter".to_string()),
                FontFamilyItem::Generic(GenericFontFamily::SansSerif),
                FontFamilyItem::Generic(GenericFontFamily::Monospace),
            ]
        );
    }

    #[test]
    fn expands_concrete_candidates_without_duplicates() {
        let candidates =
            concrete_family_candidates(Some("Inter, system-ui, ui-sans-serif, monospace"));
        assert_eq!(candidates[0], "Inter");
        assert!(candidates.len() >= 3);
    }
}

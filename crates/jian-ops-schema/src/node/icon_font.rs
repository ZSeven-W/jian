use super::base::PenNodeBase;
use crate::sizing::SizingBehavior;
use crate::style::{PenFill, PenStroke};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct IconFontNode {
    #[serde(flatten)]
    pub base: PenNodeBase,
    pub icon_font_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<SizingBehavior>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<SizingBehavior>,
    #[serde(flatten)]
    pub limits: crate::sizing::SizeLimits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Vec<PenFill>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<PenStroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<crate::state::StateSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bindings: Option<crate::events::Bindings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Box<crate::events::EventHandlers>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<Box<crate::lifecycle::NodeLifecycleHooks>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantics: Option<Box<crate::semantics::SemanticsMeta>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gestures: Option<Box<crate::gestures::GestureOverrides>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<crate::navigation::NavigationRoute>,
}

/// `iconFontFamily` values painted from a built-in SVG icon catalog rather
/// than a font file. Every other family names an icon *font* (Material
/// Symbols, Font Awesome, ...) whose glyphs come from its ligature / code
/// point tables, so it needs the font installed or imported like any text
/// font.
pub const SVG_CATALOG_ICON_FAMILIES: &[&str] = &["lucide", "feather", "simple-icons"];

/// Whether `family` is served by a built-in SVG catalog (see
/// [`SVG_CATALOG_ICON_FAMILIES`]). An absent or blank family defaults to
/// `lucide`, so it counts as a catalog family too.
pub fn is_svg_catalog_icon_family(family: Option<&str>) -> bool {
    let family = family.map(str::trim).unwrap_or("");
    family.is_empty()
        || SVG_CATALOG_ICON_FAMILIES
            .iter()
            .any(|catalog| catalog.eq_ignore_ascii_case(family))
}

impl IconFontNode {
    /// The icon font family this node needs loaded, or `None` when it is
    /// painted from a built-in SVG catalog.
    pub fn icon_font_family_needing_font(&self) -> Option<&str> {
        let family = self.icon_font_family.as_deref()?;
        (!is_svg_catalog_icon_family(Some(family))).then(|| family.trim())
    }
}

#[cfg(test)]
mod catalog_family_tests {
    use super::*;

    #[test]
    fn catalog_families_are_case_insensitive_and_default_to_lucide() {
        assert!(is_svg_catalog_icon_family(None));
        assert!(is_svg_catalog_icon_family(Some("  ")));
        assert!(is_svg_catalog_icon_family(Some("Lucide")));
        assert!(is_svg_catalog_icon_family(Some("feather")));
        assert!(!is_svg_catalog_icon_family(Some(
            "Material Symbols Rounded"
        )));
    }

    #[test]
    fn only_font_families_need_a_font() {
        let node: IconFontNode = serde_json::from_value(serde_json::json!({
            "id": "a", "iconFontName": "home", "iconFontFamily": " Material Symbols Rounded "
        }))
        .expect("icon node");
        assert_eq!(
            node.icon_font_family_needing_font(),
            Some("Material Symbols Rounded")
        );
        let node: IconFontNode = serde_json::from_value(serde_json::json!({
            "id": "b", "iconFontName": "house", "iconFontFamily": "lucide"
        }))
        .expect("icon node");
        assert_eq!(node.icon_font_family_needing_font(), None);
    }
}

//! A data-only component exchange. Catalog entries select local, audited templates.
//! There is no remote code execution, postinstall or arbitrary source substitution.
use super::design;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub category: String,
    pub version: String,
}
pub fn catalog(custom: Option<&str>) -> Result<Vec<Item>, String> {
    let items: Vec<Item> =
        serde_json::from_str(custom.unwrap_or(include_str!("../../catalog.json")))
            .map_err(|e| e.to_string())?;
    let mut seen = BTreeSet::new();
    for item in &items {
        if !matches!(
            item.kind.as_str(),
            "button"
                | "icon"
                | "stepper"
                | "switch"
                | "checkbox"
                | "segments"
                | "input"
                | "textarea"
        ) || item.id.is_empty()
            || item.id.starts_with('-')
            || !item
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || item.label.trim().is_empty()
            || item.label.len() > 256
            || !seen.insert(&item.id)
            || item.version.split('.').count() != 3
            || !item.version.split('.').all(|x| x.parse::<u32>().is_ok())
        {
            return Err(format!("invalid or duplicate component {:?}", item.id));
        }
    }
    Ok(items)
}
pub fn search(items: &[Item], query: &str) -> Vec<Item> {
    let q = query.to_lowercase();
    items
        .iter()
        .filter(|item| {
            [&item.id, &item.kind, &item.label, &item.category]
                .iter()
                .any(|s| s.to_lowercase().contains(&q))
        })
        .cloned()
        .collect()
}

fn source(item: &Item) -> (String, Value) {
    let mut state = "";
    let mut init = "";
    let mut id = "sample";
    let widget = match item.kind.as_str() {
        "button" => {
            r#"jian_kit::Button::new("sample", @LABEL@).theme(t).on_click(move |_, app| _handle.update(app, |s, c| { s.value += 1; c.notify(); }))"#
        }
        "icon" => {
            r#"jian_kit::IconButton::new("sample", "+", @LABEL@).theme(t).on_click(move |_, app| _handle.update(app, |s, c| { s.value += 1; c.notify(); }))"#
        }
        "stepper" => {
            id = "sample:inc";
            r#"jian_kit::Stepper::new("sample", @LABEL@, self.value, 0, 100).theme(t).on_change(move |v, _, app| _handle.update(app, |s, c| { s.value = v; c.notify(); }))"#
        }
        "switch" => {
            r#"jian_kit::Switch::new("sample", @LABEL@, self.value != 0).theme(t).on_change(move |v, _, app| _handle.update(app, |s, c| { s.value = i32::from(v); c.notify(); }))"#
        }
        "checkbox" => {
            r#"jian_kit::Checkbox::new("sample", @LABEL@, self.value != 0).theme(t).on_change(move |v, _, app| _handle.update(app, |s, c| { s.value = i32::from(v); c.notify(); }))"#
        }
        "segments" => {
            id = "sample:b";
            r#"jian_kit::SegmentedControl::new("sample", @LABEL@, vec![jian_kit::SegmentItem::new("a","List"), jian_kit::SegmentItem::new("b","Grid")], self.value as usize).theme(t).on_change(move |v, _, app| _handle.update(app, |s, c| { s.value = v as i32; c.notify(); }))"#
        }
        "input" => {
            state = "field: Entity<jian_kit::InputState>,";
            init = r#"field: _cx.new_entity(|_| jian_kit::InputState::new("")),"#;
            r#"jian_kit::Input::new("sample", self.field.clone()).label(@LABEL@).theme(t)"#
        }
        "textarea" => {
            state = "field: Entity<jian_kit::TextAreaState>,";
            init = r#"field: _cx.new_entity(|_| jian_kit::TextAreaState::new("")),"#;
            r#"jian_kit::TextArea::new("sample", self.field.clone()).label(@LABEL@).theme(t)"#
        }
        _ => unreachable!("validated catalog entry"),
    };
    let main = include_str!("starter.rs.in")
        .replace("@STATE@", state)
        .replace("@INIT@", init)
        .replace("@WIDGET@", widget)
        .replace("@LABEL@", &format!("{:?}", item.label));
    let steps = if matches!(item.kind.as_str(), "input" | "textarea") {
        let role = if item.kind == "input" {
            "textInput"
        } else {
            "multilineTextInput"
        };
        json!([{"op":"click","id":id},{"op":"text","text":"Jian 简"},{"op":"expect","role":role,"label":item.label,"value":"Jian 简"}])
    } else {
        json!([{"op":"click","id":id},{"op":"expect","role":"status","label":"Value","value":"1"}])
    };
    (main, json!({"steps":steps}))
}

pub fn install(
    items: &[Item],
    id: &str,
    dest: &Path,
    local: Option<&Path>,
    tokens: &Value,
) -> Result<Value, String> {
    let item = items
        .iter()
        .find(|i| i.id == id)
        .ok_or("unknown component")?;
    design::apply(tokens)?;
    let root = local
        .map(fs::canonicalize)
        .transpose()
        .map_err(|e| e.to_string())?;
    let mut manifest=String::from("[package]\nname = \"jian-starter\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n[workspace]\n\n[dependencies]\nserde_json = \"1\"\n");
    for name in ["jian-ui", "jian-gallery", "jian-kit", "jian-ui-test"] {
        let mut line = match &root {
            Some(r) => {
                let path = r.join("crates").join(name);
                if !path.join("Cargo.toml").is_file() {
                    return Err(format!("missing {}", path.display()));
                }
                format!("path = {:?}", path.to_string_lossy())
            }
            None => format!("version = \"={}\"", env!("CARGO_PKG_VERSION")),
        };
        if name == "jian-kit" {
            line.push_str(", features = [\"design-tokens\"]");
        }
        if name == "jian-ui-test" {
            manifest.push_str("\n[dev-dependencies]\n");
            line.push_str(", default-features = false");
        }
        manifest.push_str(&format!("{name} = {{ {line} }}\n"));
    }
    let (main, plan) = source(item);
    fs::create_dir(dest).map_err(|e| format!("provide a new project directory: {e}"))?;
    fs::create_dir(dest.join("src")).map_err(|e| e.to_string())?;
    for (name, data) in [
        ("Cargo.toml", manifest),
        ("src/main.rs", main),
        ("tokens.json", serde_json::to_string_pretty(tokens).unwrap()),
        (
            "interaction.json",
            serde_json::to_string_pretty(&plan).unwrap(),
        ),
        (
            "component.json",
            serde_json::to_string_pretty(item).unwrap(),
        ),
        (".gitignore", "/target\n".into()),
    ] {
        fs::write(dest.join(name), data).map_err(|e| e.to_string())?;
    }
    Ok(json!({"ok":true,"project":dest,"component":item,"run":["cargo test","cargo run"]}))
}
pub fn browse(items: &[Item]) -> String {
    let data = serde_json::to_string(items)
        .unwrap()
        .replace('<', "\\u003c");
    include_str!("market.html").replace("__CATALOG__", &data)
}

//! Versioned interchange for Jian Kit themes, including spacing and interaction metrics.
use crate::{Density, Theme, ThemeMode};
use jian_ui::Color;
use serde_json::{json, Value};

pub const THEMES: [&str; 4] = ["dark", "light", "hc-dark", "hc-light"];
pub const DENSITIES: [&str; 3] = ["compact", "default", "touch"];

fn color_hex(c: Color) -> String {
    let byte = |v: f32| (v * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        byte(c.r),
        byte(c.g),
        byte(c.b),
        byte(c.a)
    )
}

fn color(s: &str) -> Result<Color, String> {
    let raw = s.strip_prefix('#').ok_or("expected #RRGGBB or #RRGGBBAA")?;
    if !matches!(raw.len(), 6 | 8) || !raw.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid color".into());
    }
    let b = |i| u8::from_str_radix(&raw[i..i + 2], 16).unwrap();
    Ok(Color::rgba_u8(
        b(0),
        b(2),
        b(4),
        if raw.len() == 8 {
            f32::from(b(6)) / 255.
        } else {
            1.
        },
    ))
}

pub fn theme(mode: &str, density: &str) -> Result<Theme, String> {
    Ok(Theme::new(
        match mode {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            "hc-dark" => ThemeMode::HighContrastDark,
            "hc-light" => ThemeMode::HighContrastLight,
            _ => return Err(format!("unknown theme {mode}")),
        },
        match density {
            "default" => Density::Default,
            "compact" => Density::Compact,
            "touch" => Density::Touch,
            _ => return Err(format!("unknown density {density}")),
        },
    ))
}

macro_rules! palette {
    ($apply:ident) => {
        $apply!(
            background,
            surface,
            surface_elevated,
            surface_hover,
            border,
            border_strong,
            text_primary,
            text_secondary,
            text_muted,
            accent,
            accent_hover,
            accent_foreground,
            destructive,
            destructive_foreground,
            success,
            warning,
            focus_ring,
            overlay_backdrop
        );
    };
}

pub fn tokens(mode: &str, density: &str) -> Result<Value, String> {
    let t = theme(mode, density)?;
    let d = t.density;
    let mut colors = json!({});
    macro_rules! export {($($field:ident),*)=>{$(colors[stringify!($field)]=json!(color_hex(t.$field));)*}}
    palette!(export);
    Ok(
        json!({"version":1,"theme":mode,"density":density,"colors":colors,
        "radius":[t.radius_sm,t.radius_md,t.radius_lg],"focus_width":t.focus_ring_width,
        "metrics":{"gap":d.gap(),"padding_x":d.padding_x(),"padding_y":d.padding_y(),"control":d.control_height(),"font":d.font_size(),"min_target":d.min_hit_target()},
        "contrast":t.primary_text_contrast()}),
    )
}

pub fn apply(doc: &Value) -> Result<Theme, String> {
    if doc["version"] != 1 {
        return Err("expected design token version 1".into());
    }
    let mut t = theme(
        doc["theme"].as_str().ok_or("missing theme")?,
        doc["density"].as_str().ok_or("missing density")?,
    )?;
    let colors = doc["colors"].as_object().ok_or("missing colors")?;
    macro_rules! import {($($field:ident),*)=>{for (name,value) in colors {
        match name.as_str(){
            $(stringify!($field)=> t.$field=color(value.as_str().ok_or("expected hex color")?)?,)*
            _=>return Err(format!("unknown color token {name}")),
        }
    }}}
    palette!(import);
    let dimension = |v: &Value| {
        v.as_f64()
            .filter(|n| (0.0..=128.0).contains(n))
            .map(|n| n as f32)
            .ok_or("invalid dimension")
    };
    if let Some(r) = doc.get("radius") {
        if r.as_array().map(Vec::len) != Some(3) {
            return Err("expected three radii".into());
        }
        t.radius_sm = dimension(&r[0])?;
        t.radius_md = dimension(&r[1])?;
        t.radius_lg = dimension(&r[2])?;
    }
    if let Some(f) = doc.get("focus_width") {
        t.focus_ring_width = dimension(f)?;
    }
    Ok(t)
}

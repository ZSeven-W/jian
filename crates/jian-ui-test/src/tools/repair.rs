//! Conservative copy-on-write repair for explicitly positioned .op tap targets.
//! Never modifies actions, capabilities, bindings or the input file.
use serde_json::{json, Value};

fn dimensions(node: &Value) -> Option<[f64; 4]> {
    Some([
        node.get("x").map_or(Some(0.), Value::as_f64)?,
        node.get("y").map_or(Some(0.), Value::as_f64)?,
        node["width"].as_f64()?,
        node["height"].as_f64()?,
    ])
}
fn walk(nodes: &mut [Value], width: f64, height: f64, path: &str, edits: &mut Vec<Value>) {
    let before: Vec<_> = nodes.iter().map(dimensions).collect();
    let mut occupied = before;
    for (i, n) in nodes.iter_mut().enumerate() {
        let Some([x, y, w, h]) = occupied[i] else {
            continue;
        };
        let target = format!("{path}/{i}");
        if n["events"]["onTap"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
            && n.get("bindings").is_none()
            && n.get("rotation").is_none()
            && width >= 44.
            && height >= 44.
            && w > 0.
            && h > 0.
            && w <= width
            && h <= height
        {
            let (nw, nh) = (w.max(44.), h.max(44.));
            let (nx, ny) = (x.clamp(0., width - nw), y.clamp(0., height - nh));
            let after = [nx, ny, nw, nh];
            if after != [x, y, w, h] {
                let blocked = occupied.iter().enumerate().any(|(j, b)| {
                    j != i
                        && b.is_none_or(|[a, b, c, d]| {
                            nx < a + c && a < nx + nw && ny < b + d && b < ny + nh
                        })
                });
                if !blocked {
                    edits
                        .push(json!({"path":target,"id":n["id"],"before":[x,y,w,h],"after":after}));
                    for (k, v) in ["x", "y", "width", "height"].into_iter().zip(after) {
                        n[k] = json!(v);
                    }
                    occupied[i] = Some(after);
                }
            }
        }
        if n["layout"].as_str().is_none_or(|l| l == "none") && n.get("bindings").is_none() {
            if let Some(children) = n.get_mut("children").and_then(Value::as_array_mut) {
                walk(children, w, h, &format!("{target}/children"), edits);
            }
        }
    }
}

/// Only return a candidate if the repaired document mounts and every edited
/// control has an unobstructed path through its actual runtime hit test.
pub fn repair(source: &str, width: u32, height: u32) -> Result<Value, String> {
    if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
        return Err("invalid viewport".into());
    }
    let mut doc: Value = serde_json::from_str(source).map_err(|e| e.to_string())?;
    let mut edits = vec![];
    let children = doc
        .get_mut("children")
        .and_then(Value::as_array_mut)
        .ok_or("expected a document with children")?;
    walk(
        children,
        width.into(),
        height.into(),
        "/children",
        &mut edits,
    );
    let mut session = super::session::Session::new(
        "op",
        Some(&doc.to_string()),
        &Default::default(),
        Default::default(),
        &[],
        "",
    )?;
    session.cx.window.resize(width as f32, height as f32, 1.);
    let tree = session.cx.inspect().map_err(|e| e.to_string())?;
    for e in &edits {
        if !tree.controls.iter().any(|c| {
            c.embedded
                && c.id == e["id"]
                && c.visible
                && c.clickable
                && c.bounds.size.x >= 44.
                && c.bounds.size.y >= 44.
        }) {
            return Err(format!("{} could not be verified after repair", e["path"]));
        }
    }
    Ok(json!({"ok":true,"edits":edits,"document":doc}))
}

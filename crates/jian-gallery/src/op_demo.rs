//! Embedded `.op` DSL showcase documents for Gallery 2.0's live [`OpDslView`].
//!
//! Demonstrates spec §5.2 & §5.4: a real `.op` document running inside a
//! `jian-ui` view with reactive `$app.*` signals bridging strictly one-way to
//! `Entity<OpDslView>` `cx.notify()`, live hot-reload state preservation, and
//! `.op` `semantics` projected into the unified `accesskit::TreeUpdate`.

use jian_ui::{OpDslView, UiResult};

/// Initial interactive `.op` DSL document mounted in Gallery 2.0's `OpDsl` tab.
pub const GALLERY_OP_DEMO_V1: &str = r##"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "jian-gallery-op-demo",
  "app": {
    "name": "Jian Gallery Live .op",
    "version": "1.0.0",
    "id": "dev.jian.gallery.op",
    "entry": "/"
  },
  "state": {
    "taps": { "type": "number", "default": 0 },
    "boost": { "type": "number", "default": 1 }
  },
  "children": [
    {
      "type": "frame",
      "id": "op-demo-root",
      "width": 520,
      "height": 340,
      "cornerRadius": 12,
      "fill": [{ "type": "solid", "color": "#162033" }],
      "children": [
        {
          "type": "text",
          "id": "op-demo-heading",
          "x": 24,
          "y": 22,
          "content": "Live .op DSL Runtime (V1)",
          "fill": [{ "type": "solid", "color": "#f1f5f9" }],
          "semantics": {
            "role": "heading",
            "label": "Live .op DSL Runtime V1"
          }
        },
        {
          "type": "frame",
          "id": "op-demo-tap-btn",
          "x": 24,
          "y": 68,
          "width": 220,
          "height": 54,
          "cornerRadius": 10,
          "fill": [{ "type": "solid", "color": "#2563eb" }],
          "events": {
            "onTap": [{ "set": { "$app.taps": "$app.taps + 1" } }]
          },
          "semantics": {
            "role": "button",
            "label": "Increment Live .op Counter"
          },
          "children": [
            {
              "type": "text",
              "id": "op-demo-tap-btn-label",
              "x": 18,
              "y": 18,
              "content": "Tap .op Signal (+1)",
              "fill": [{ "type": "solid", "color": "#ffffff" }]
            }
          ]
        },
        {
          "type": "rectangle",
          "id": "op-demo-status-card",
          "x": 24,
          "y": 144,
          "width": 472,
          "height": 96,
          "cornerRadius": 10,
          "fill": [{ "type": "solid", "color": "#1e293b" }]
        },
        {
          "type": "text",
          "id": "op-demo-taps-readout",
          "x": 40,
          "y": 176,
          "content": "Signal $app.taps = 0",
          "bindings": { "content": "'Signal $app.taps = ' + $app.taps" },
          "fill": [{ "type": "solid", "color": "#38bdf8" }],
          "semantics": {
            "role": "text",
            "label": "Live .op Counter Readout"
          }
        }
      ]
    }
  ]
}"##;

/// Hot-reloaded V2 `.op` DSL document preserving live `$app.taps` state while
/// switching accent colors and button label live.
pub const GALLERY_OP_DEMO_V2: &str = r##"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "jian-gallery-op-demo",
  "app": {
    "name": "Jian Gallery Live .op",
    "version": "2.0.0",
    "id": "dev.jian.gallery.op",
    "entry": "/"
  },
  "state": {
    "taps": { "type": "number", "default": 0 },
    "boost": { "type": "number", "default": 1 }
  },
  "children": [
    {
      "type": "frame",
      "id": "op-demo-root",
      "width": 520,
      "height": 340,
      "cornerRadius": 12,
      "fill": [{ "type": "solid", "color": "#112420" }],
      "children": [
        {
          "type": "text",
          "id": "op-demo-heading",
          "x": 24,
          "y": 22,
          "content": "Live .op DSL Runtime (V2 Hot-Reloaded)",
          "fill": [{ "type": "solid", "color": "#ecfdf5" }],
          "semantics": {
            "role": "heading",
            "label": "Live .op DSL Runtime V2"
          }
        },
        {
          "type": "frame",
          "id": "op-demo-tap-btn",
          "x": 24,
          "y": 68,
          "width": 220,
          "height": 54,
          "cornerRadius": 10,
          "fill": [{ "type": "solid", "color": "#10b981" }],
          "events": {
            "onTap": [{ "set": { "$app.taps": "$app.taps + 1" } }]
          },
          "semantics": {
            "role": "button",
            "label": "Increment Live .op Counter V2"
          },
          "children": [
            {
              "type": "text",
              "id": "op-demo-tap-btn-label",
              "x": 18,
              "y": 18,
              "content": "Tap V2 .op Signal (+1)",
              "fill": [{ "type": "solid", "color": "#052e16" }]
            }
          ]
        },
        {
          "type": "rectangle",
          "id": "op-demo-status-card",
          "x": 24,
          "y": 144,
          "width": 472,
          "height": 96,
          "cornerRadius": 10,
          "fill": [{ "type": "solid", "color": "#134e4a" }]
        },
        {
          "type": "text",
          "id": "op-demo-taps-readout",
          "x": 40,
          "y": 176,
          "content": "Signal $app.taps = 0",
          "bindings": { "content": "'Preserved $app.taps = ' + $app.taps" },
          "fill": [{ "type": "solid", "color": "#6ee7b7" }],
          "semantics": {
            "role": "text",
            "label": "Live .op Counter Readout V2"
          }
        }
      ]
    }
  ]
}"##;

/// Construct a fresh [`OpDslView`] loaded with [`GALLERY_OP_DEMO_V1`].
pub fn build_gallery_op_view() -> UiResult<OpDslView> {
    let view = OpDslView::from_source(GALLERY_OP_DEMO_V1)?.with_id("gallery-op-dsl-view");
    Ok(view)
}

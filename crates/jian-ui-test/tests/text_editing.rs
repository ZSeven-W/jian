//! Run the same CLI event path that exercises normalization and focus routing.
#![cfg(all(feature = "tools", not(target_arch = "wasm32")))]

use jian_ui_test::{tools::session::Session, Scenario};
use serde_json::json;

fn replay(app: &str, steps: serde_json::Value) {
    let mut session =
        Session::new(app, None, &Default::default(), Default::default(), &[], "").unwrap();
    let plan = Scenario::parse(&json!({"steps":steps}).to_string()).unwrap();
    let report = plan.run(&mut session.cx);
    assert!(report.ok, "{report:?}");
}

#[test]
fn cli_text_and_ime_cannot_tab_into_a_neighbor() {
    for commit in [
        json!({"op":"text","text":"甲\t乙"}),
        json!({"op":"ime","commit":"甲\t乙"}),
    ] {
        replay(
            "forms",
            json!([
                {"op":"click","id":"kit-input-name"},
                {"op":"key","key":"ctrl-a"},
                commit,
                {"op":"expect","role":"textInput","label":"Layer Name","value":"甲 乙","focused":true},
                {"op":"expect","role":"multilineTextInput","label":"Design Notes",
                  "value":"Multi-line design notes\nSupports UTF-16 & CJK 字体测试","focused":false},
                {"op":"key","key":"ctrl-z"},
                {"op":"expect","role":"textInput","label":"Layer Name","value":"Hero Artboard"},
                {"op":"key","key":"tab"},
                {"op":"expect","role":"multilineTextInput","label":"Design Notes","focused":true}
            ]),
        );
    }
}

#[test]
fn cli_editor_respects_graphemes_and_named_keys() {
    let mut steps = vec![json!({"op":"click","id":"layer-name"})];
    for (text, key, expected) in [
        ("A", "arrowup", "A"),
        ("A", "arrowdown", "A"),
        ("A", "pageup", "A"),
        ("A", "pagedown", "A"),
        ("A", "space", "A "),
        ("A图", "backspace", "A"),
        ("A😀", "backspace", "A"),
        ("Ae\u{301}", "backspace", "A"),
        ("A👩‍💻", "backspace", "A"),
        ("A🇨🇳", "backspace", "A"),
        ("A👍🏽", "backspace", "A"),
    ] {
        steps.extend([
            json!({"op":"key","key":"ctrl-a"}),
            json!({"op":"ime","commit":text}),
            json!({"op":"expect","role":"textInput","label":"Layer name","value":text}),
            json!({"op":"key","key":key}),
            json!({"op":"expect","role":"textInput","label":"Layer name","value":expected}),
        ]);
    }
    replay("editor", json!(steps));
}

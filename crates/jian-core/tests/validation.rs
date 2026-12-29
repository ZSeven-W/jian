//! Offline semantic validation checks.

use jian_core::validation::{validate_document, ValidationSeverity};
use jian_ops_schema::load_str;

fn diags(src: &str) -> Vec<jian_core::validation::ValidationDiagnostic> {
    let doc = load_str(src).expect("fixture parses").value;
    validate_document(&doc)
}

fn doc_with(children: &str, state: &str, caps: &str) -> String {
    format!(
        r#"{{
          "version":"1.2","formatVersion":"1.2","id":"v.demo",
          "app":{{"id":"v.demo","name":"V","version":"1.0","capabilities":{caps}}},
          "state":{state},
          "children":[{children}]
        }}"#
    )
}

fn button(id: &str, events: &str) -> String {
    format!(r#"{{"type":"rectangle","id":"{id}","width":100,"height":40,"events":{events}}}"#)
}

#[test]
fn v01_invalid_actions_and_expressions_report_with_legal_controls() {
    let src = doc_with(
        &button(
            "save",
            r#"{"onTap":[
              {"not_an_action":{}},
              {"set":{"$app.saved":"1 +"}},
              {"set":7}
            ]}"#,
        ),
        r#"{"saved":{"type":"bool","default":false}}"#,
        "[]",
    );
    let found = diags(&src);
    assert_eq!(
        found
            .iter()
            .filter(|d| d.severity == ValidationSeverity::Error)
            .count(),
        3,
        "{found:?}"
    );
    assert!(found.iter().any(|d| d.code == "unknown_action"
        && d.path == "/children/0/events/onTap/0"
        && d.node_id.as_deref() == Some("save")
        && d.action.as_deref() == Some("not_an_action")
        && d.message.contains("not_an_action")));
    assert!(found.iter().any(
        |d| d.code == "invalid_expression" && d.path.starts_with("/children/0/events/onTap/1")
    ));
    assert!(found.iter().any(|d| d.code == "invalid_field"
        && d.path == "/children/0/events/onTap/2"
        && d.field.as_deref() == Some("body")));

    let legal = doc_with(
        &button("save", r#"{"onTap":[{"set":{"$app.saved":"true"}}]}"#),
        r#"{"saved":{"type":"bool","default":false}}"#,
        "[]",
    );
    assert!(diags(&legal).is_empty());
}

#[test]
fn v02_deep_callbacks_and_branches_report_every_independent_error() {
    let src = doc_with(
        &button(
            "save",
            r#"{"onTap":[{"if":{"expr":"true","then":[
                  {"set":{"$storage.answer":"1"}},
                  {"parallel":[
                    [{"storage_wipe":{"on_error":[{"not_an_action":{}}]}}],
                    {"confirm":{"title":"'t'","message":"'m'","on_confirm":[
                       {"set":{"$app.saved.name":"1"}}
                    ]}}
                  ]}
              ],"else":[{"for_each":{"in":"$app.items","as":"item","do":[
                  {"set":{"$app.saved":"false"}}
              ]}}]}}]}"#,
        ),
        r#"{"saved":{"type":"bool","default":false},"items":{"type":{"array":"string"},"default":[]}}"#,
        r#"["storage"]"#,
    );
    let found = diags(&src);
    let errors: Vec<_> = found
        .iter()
        .filter(|d| d.severity == ValidationSeverity::Error)
        .collect();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors
        .iter()
        .any(|d| d.code == "read_only_target" && d.path.contains("/onTap/0/if/then/0/set")));
    assert!(errors.iter().any(|d| d.code == "unknown_action"
        && d.path
            .contains("/onTap/0/if/then/1/parallel/0/0/storage_wipe/on_error/0")));
    assert!(errors.iter().any(|d| d.code == "state_type_mismatch"
        && d.path
            .contains("/onTap/0/if/then/1/parallel/1/confirm/on_confirm/0/set")));
    assert!(
        errors.iter().all(|d| d.node_id.as_deref() == Some("save")),
        "nested errors keep the node context"
    );
}

#[test]
fn v03_inactive_pages_and_variants_and_lifecycles_are_covered() {
    let src = r#"{
      "version":"1.2","formatVersion":"1.2","id":"v.pages","responsive":true,
      "app":{"id":"v.pages","name":"Pages","version":"1.0","capabilities":[]},
      "lifecycle":{"onLaunch":[{"not_an_action":{}}]},
      "pages":[
        {"id":"active","name":"Active","children":[
          {"type":"frame","id":"home","screen":"/","children":[
            {"type":"text","id":"title","content":"hi","fontSize":"1 +",
             "bindings":{"content":"$app.ok +"}}
          ]}
        ]},
        {"id":"inactive","name":"Inactive",
         "lifecycle":{"onEnter":[{"set":{"$route.path":"'/x'"}}]},
         "children":[
          {"type":"switch","id":"toggle","checked":"$app.flag +",
           "events":{"onTap":[{"not_an_action":{}}]}}
        ]}
      ],
      "children":[]
    }"#;
    let found = diags(src);
    for code in ["unknown_action", "invalid_expression", "read_only_target"] {
        assert!(found.iter().any(|d| d.code == code), "{code}: {found:?}");
    }
    assert!(found.iter().any(|d| d.path.starts_with("/pages/1/")));
    assert!(found
        .iter()
        .any(|d| d.path == "/pages/0/children/0/children/0/fontSize"));
    assert!(found
        .iter()
        .any(|d| d.path == "/pages/0/children/0/children/0/bindings/content"));
    assert!(found.iter().any(|d| d.node_id.as_deref() == Some("toggle")));
    assert!(found.iter().any(|d| d.node_id.as_deref() == Some("title")));
}

#[test]
fn v04_state_paths_types_capabilities_and_legal_dynamic_cases() {
    let src = doc_with(
        &button(
            "save",
            r#"{"onTap":[
              {"set":{"$app.saved.name":"1"}},
              {"set":{"$app.items[-1].title":"'x'"}},
              {"toggle":"$app.count"},
              {"fetch":{"url":"'https://example.invalid'","into":"$app.profile.name"}},
              {"set":{"$self.missing":"1"}}
            ]}"#,
        ),
        r#"{
          "saved":{"type":"bool","default":false},
          "items":{"type":{"array":{"object":{"title":"string"}}},"default":[]},
          "count":{"type":"int","default":0},
          "profile":{"type":{"object":{"name":"string"}},"default":{"name":""}},
          "flag":{"type":"bool","default":false}
        }"#,
        "[]",
    );
    let found = diags(&src);
    assert!(found
        .iter()
        .any(|d| d.code == "state_type_mismatch" && d.path.contains("/onTap/0/set")));
    assert!(found
        .iter()
        .any(|d| d.code == "invalid_state_path" && d.path.contains("/onTap/1/set")));
    assert!(found
        .iter()
        .any(|d| d.code == "state_type_mismatch" && d.path.ends_with("/onTap/2/toggle")));
    assert!(found.iter().any(|d| d.code == "missing_capability"
        && d.path == "/children/0/events/onTap/3"
        && d.action.as_deref() == Some("fetch")));
    let lifecycle = r#"{"version":"1.2","formatVersion":"1.2","id":"v.self","app":{"id":"v.self","name":"V","version":"1","capabilities":[]},"lifecycle":{"onLaunch":[{"set":{"$self.missing":"1"}}]},"children":[]}"#;
    assert!(diags(lifecycle)
        .iter()
        .any(|d| d.code == "missing_context" && d.path.contains("/lifecycle/onLaunch/0/set")));

    let legal = doc_with(
        &button(
            "save",
            r#"{"onTap":[
              {"set":{"$app.profile.name":"'简'","$app.items[0].title":"'a'"}},
              {"toggle":"$app.flag"},
              {"delete":"$app.items[0]"},
              {"set":{"$app.draft.child":"'x'"}},
              {"for_each":{"in":"$app.items","as":"item","do":[
                {"toast":"'ok'"}
              ]}}
            ]}"#,
        ),
        r#"{
          "items":{"type":{"array":{"object":{"title":"string"}}},"default":[]},
          "profile":{"type":{"object":{"name":"string"}},"default":{"name":""}},
          "flag":{"type":"bool","default":false}
        }"#,
        "[]",
    );
    let errors: Vec<_> = diags(&legal)
        .into_iter()
        .filter(|d| d.severity == ValidationSeverity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn v04_oneof_and_dynamic_objects_are_conservative() {
    let src = doc_with(
        &button(
            "save",
            r#"{"onTap":[
              {"set":{"$app.choice.value":"1"}},
              {"set":{"$app.items[0].title":"1"}},
              {"set":{"$app.items[5].title":"1"}}
            ]}"#,
        ),
        r#"{
          "choice":{"type":{"oneOf":["int","string"]},"default":0},
          "items":{"type":{"array":{"object":{"title":"string"}}},"default":[]}
        }"#,
        "[]",
    );
    let found = diags(&src);
    assert!(found
        .iter()
        .any(|d| d.code == "state_type_mismatch" && d.path.contains("/onTap/0/set")));
    assert!(!found.iter().any(|d| d.path.contains("/onTap/1/set")));
    assert!(!found.iter().any(|d| d.path.contains("/onTap/2/set")));
}

#[test]
fn f06_oneof_toggle_composes_all_candidates_regardless_of_order() {
    let make = |options: &str| {
        doc_with(
            &button("save", r#"{"onTap":[{"toggle":"$app.obj.field"}]}"#),
            &format!(r#"{{"obj":{{"type":{{"oneOf":{options}}},"default":{{"field":true}}}}}}"#),
            "[]",
        )
    };
    for options in [
        r#"[{"object":{"field":"string"}},{"object":{"field":"bool"}}]"#,
        r#"[{"object":{"field":"bool"}},{"object":{"field":"string"}}]"#,
    ] {
        let found = diags(&make(options));
        assert!(
            !found.iter().any(|d| d.code == "state_type_mismatch"),
            "{options}: {found:?}"
        );
    }
    for options in [
        r#"[{"object":{"field":"string"}},{"object":{"field":"int"}}]"#,
        r#"[{"object":{"field":"int"}},{"object":{"field":"string"}}]"#,
    ] {
        let found = diags(&make(options));
        assert!(
            found
                .iter()
                .any(|d| d.code == "state_type_mismatch" && d.path.ends_with("/toggle")),
            "{options}: {found:?}"
        );
    }
}

#[test]
fn f06_final_new_keys_are_allowed_but_missing_intermediates_are_rejected() {
    let src = doc_with(
        &button(
            "save",
            r#"{"onTap":[
              {"set":{"$app.obj.new":"42"}},
              {"set":{"$app.obj.missing.child":"42"}},
              {"set":{"$app.obj.name.child":"'x'"}},
              {"set":{"$app.items[0].new":"42"}}
            ]}"#,
        ),
        r#"{
          "obj":{"type":{"object":{"name":"string"}},"default":{"name":"test"}},
          "items":{"type":{"array":{"object":{"title":"string"}}},"default":[]}
        }"#,
        "[]",
    );
    let found = diags(&src);
    let errors: Vec<_> = found
        .iter()
        .filter(|d| d.severity == ValidationSeverity::Error)
        .collect();
    assert!(
        !errors.iter().any(|d| d.path.contains("/onTap/0/set")),
        "new final key must be allowed: {errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|d| d.code == "state_type_mismatch" && d.path.contains("/onTap/1/set")),
        "missing intermediate is rejected: {errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|d| d.code == "state_type_mismatch" && d.path.contains("/onTap/2/set")),
        "primitive intermediate is rejected: {errors:?}"
    );
    assert!(
        !errors.iter().any(|d| d.path.contains("/onTap/3/set")),
        "new key inside array element is allowed: {errors:?}"
    );
}

#[test]
fn f06_non_string_path_fields_report_invalid_field_with_actual_pointer() {
    let src = doc_with(
        &button(
            "save",
            r#"{"onTap":[
              {"fetch":{"url":"'https://example.invalid'","into":42}},
              {"fetch":{"url":"'https://example.invalid'","loading":true}},
              {"paste":{"into":42}},
              {"call":{"module":"m","function":"f","into":42}}
            ]}"#,
        ),
        r#"{"flag":{"type":"bool","default":false}}"#,
        r#"["network","clipboard"]"#,
    );
    let found = diags(&src);
    let expected = [
        ("fetch", "into", "/children/0/events/onTap/0/fetch/into"),
        (
            "fetch",
            "loading",
            "/children/0/events/onTap/1/fetch/loading",
        ),
        ("paste", "into", "/children/0/events/onTap/2/paste/into"),
        ("call", "into", "/children/0/events/onTap/3/call/into"),
    ];
    for (action, field, path) in expected {
        assert!(
            found.iter().any(|d| d.code == "invalid_field"
                && d.action.as_deref() == Some(action)
                && d.field.as_deref() == Some(field)
                && d.path == path),
            "missing {action}/{field} at {path}: {found:?}"
        );
    }
    assert_eq!(
        found
            .iter()
            .filter(|d| d.code == "invalid_field" && d.field.as_deref() == Some("into"))
            .count(),
        3,
        "factory fallback must not duplicate validation diagnostics: {found:?}"
    );
    let valid = doc_with(
        &button(
            "save",
            r#"{"onTap":[{"fetch":{"url":"'https://example.invalid'"}}]}"#,
        ),
        r#"{"flag":{"type":"bool","default":false}}"#,
        r#"["network"]"#,
    );
    let errors: Vec<_> = diags(&valid)
        .into_iter()
        .filter(|d| d.severity == ValidationSeverity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn design_only_docs_extensions_templates_and_depth_are_safe() {
    let design = r#"{
      "version":"1.2","formatVersion":"1.2","id":"design","children":[
        {"type":"frame","id":"root","width":100,"height":100,
         "futureField":{"x":"not an expression"},
         "children":[{"type":"text","id":"t","content":"hello"}]}
      ]
    }"#;
    assert!(diags(design).is_empty());

    let extension = doc_with(
        &button(
            "save",
            r#"{"onTap":[],"onFutureGesture":[{"not_an_action":{}}]}"#,
        ),
        "{}",
        "[]",
    );
    assert!(diags(&extension).is_empty());

    let mut nested = "{\"toast\":\"'ok'\"}".to_owned();
    for _ in 0..8 {
        nested = format!("{{\"if\":{{\"expr\":\"true\",\"then\":[{nested}]}}}}");
    }
    let deep_src = doc_with(
        &button("save", &format!("{{\"onTap\":[{nested}]}}")),
        "{}",
        "[]",
    );
    let doc = load_str(&deep_src).expect("deep fixture parses").value;
    let found = validate_document(&doc);
    assert!(found.is_empty(), "{found:?}");
    let limited = jian_core::validation::validate_document_with_options(
        &doc,
        &jian_core::validation::ValidationOptions { max_depth: 5 },
    );
    assert!(
        limited.iter().any(|d| d.code == "max_depth_exceeded"),
        "{limited:?}"
    );
}

//! Offline semantic validation for loaded Jian documents.
//!
//! This module never executes actions, opens windows, or touches host I/O.
//! It validates action names and bodies through the real default action
//! registry factories, checks expression-typed schema fields, and applies
//! conservative state-path/type/capability checks with stable diagnostics.

use crate::action::default_registry;
use crate::action::error::ActionError;
use crate::action::registry::ActionRegistry;
use crate::capability::from_schema_capability;
use crate::capability::map::required_capabilities;
use crate::capability::Capability;
use crate::expression::Expression;
use crate::state::{PathError, StatePath};
use jian_ops_schema::document::PenDocument;
use jian_ops_schema::state::{PrimitiveType, StateSchema, StateType};
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashSet};

pub const MAX_VALIDATION_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationDiagnostic {
    pub severity: ValidationSeverity,
    pub code: &'static str,
    pub message: String,
    pub path: String,
    pub node_id: Option<String>,
    pub action: Option<String>,
    pub field: Option<String>,
}

impl ValidationDiagnostic {
    fn new(
        severity: ValidationSeverity,
        code: &'static str,
        message: impl Into<String>,
        path: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code,
            message: message.into(),
            path: path.into(),
            node_id: None,
            action: None,
            field: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ValidationOptions {
    pub max_depth: usize,
}

impl Default for ValidationOptions {
    fn default() -> Self {
        Self {
            max_depth: MAX_VALIDATION_DEPTH,
        }
    }
}

/// Validate a loaded document and return ordered diagnostics.
pub fn validate_document(doc: &PenDocument) -> Vec<ValidationDiagnostic> {
    validate_document_with_options(doc, &ValidationOptions::default())
}

pub fn validate_document_with_options(
    doc: &PenDocument,
    options: &ValidationOptions,
) -> Vec<ValidationDiagnostic> {
    let value = match serde_json::to_value(doc) {
        Ok(value) => value,
        Err(error) => {
            return vec![ValidationDiagnostic::new(
                ValidationSeverity::Error,
                "internal_error",
                format!("Unable to inspect document: {error}"),
                "",
            )];
        }
    };
    let declared: HashSet<Capability> = doc
        .app
        .as_ref()
        .and_then(|app| app.capabilities.as_ref())
        .map(|caps| caps.iter().copied().map(from_schema_capability).collect())
        .unwrap_or_default();
    let app_state = parse_state(value.get("state"));
    let mut validator = Validator {
        registry: default_registry(),
        declared_capabilities: declared,
        doc_state: app_state.clone(),
        diagnostics: Vec::new(),
        max_depth: options.max_depth.max(1),
    };
    let root_scope = NodeScope {
        page_state: None,
        node_state: None,
        has_node: false,
        node_id: None,
    };
    if let Some(lifecycle) = value.get("lifecycle") {
        validator.validate_app_lifecycle(lifecycle, "/lifecycle", &app_state, &root_scope, 0);
    }
    let pages = value.get("pages").and_then(Value::as_array);
    if let Some(pages) = pages.filter(|pages| !pages.is_empty()) {
        for (index, page) in pages.iter().enumerate() {
            let page_pointer = format!("/pages/{index}");
            let page_state = parse_state(page.get("state"));
            let page_scope = NodeScope {
                page_state: page_state.clone(),
                node_state: None,
                has_node: false,
                node_id: None,
            };
            if let Some(lifecycle) = page.get("lifecycle") {
                validator.validate_page_lifecycle(
                    lifecycle,
                    &format!("{page_pointer}/lifecycle"),
                    &page_state,
                    &page_scope,
                    0,
                );
            }
            if let Some(children) = page.get("children").and_then(Value::as_array) {
                for (child_index, child) in children.iter().enumerate() {
                    validator.validate_node(
                        child,
                        &format!("{page_pointer}/children/{child_index}"),
                        &page_state,
                        false,
                        0,
                    );
                }
            }
        }
    } else if let Some(children) = value.get("children").and_then(Value::as_array) {
        for (index, child) in children.iter().enumerate() {
            validator.validate_node(child, &format!("/children/{index}"), &app_state, false, 0);
        }
    }
    validator.diagnostics
}

#[derive(Clone)]
struct NodeScope {
    page_state: Option<StateSchema>,
    node_state: Option<StateSchema>,
    has_node: bool,
    node_id: Option<String>,
}

struct Validator {
    registry: std::rc::Rc<std::cell::RefCell<ActionRegistry>>,
    declared_capabilities: HashSet<Capability>,
    doc_state: Option<StateSchema>,
    diagnostics: Vec<ValidationDiagnostic>,
    max_depth: usize,
}

impl Validator {
    #[allow(clippy::too_many_arguments)]
    fn push_at(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        path: impl Into<String>,
        scope: &NodeScope,
        action: Option<&str>,
        field: Option<&str>,
        severity: ValidationSeverity,
    ) {
        let mut diagnostic = ValidationDiagnostic::new(severity, code, message, path);
        diagnostic.node_id = scope.node_id.clone();
        diagnostic.action = action.map(str::to_owned);
        diagnostic.field = field.map(str::to_owned);
        self.diagnostics.push(diagnostic);
    }

    fn validate_app_lifecycle(
        &mut self,
        value: &Value,
        pointer: &str,
        app_state: &Option<StateSchema>,
        scope: &NodeScope,
        depth: usize,
    ) {
        for hook in ["onLaunch", "onResume", "onBackground", "onTerminate"] {
            if let Some(list) = value.get(hook) {
                self.validate_action_list(
                    list,
                    &format!("{pointer}/{hook}"),
                    app_state,
                    scope,
                    depth,
                );
            }
        }
    }

    fn validate_page_lifecycle(
        &mut self,
        value: &Value,
        pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        depth: usize,
    ) {
        for hook in ["onEnter", "onLeave", "onForeground", "onBackground"] {
            if let Some(list) = value.get(hook) {
                self.validate_action_list(
                    list,
                    &format!("{pointer}/{hook}"),
                    page_state,
                    scope,
                    depth,
                );
            }
        }
    }

    fn validate_node_lifecycle(
        &mut self,
        value: &Value,
        pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        depth: usize,
    ) {
        for hook in ["onMount", "onUnmount"] {
            if let Some(list) = value.get(hook) {
                self.validate_action_list(
                    list,
                    &format!("{pointer}/{hook}"),
                    page_state,
                    scope,
                    depth,
                );
            }
        }
    }

    fn validate_node(
        &mut self,
        node: &Value,
        pointer: &str,
        page_state: &Option<StateSchema>,
        inherited_node: bool,
        depth: usize,
    ) {
        if depth > self.max_depth {
            let scope = NodeScope {
                page_state: page_state.clone(),
                node_state: None,
                has_node: inherited_node,
                node_id: None,
            };
            self.push_at(
                "max_depth_exceeded",
                "Document nesting exceeds the validation depth limit",
                pointer,
                &scope,
                None,
                None,
                ValidationSeverity::Error,
            );
            return;
        }
        let node_id = node.get("id").and_then(Value::as_str).map(str::to_owned);
        let node_type = node.get("type").and_then(Value::as_str).unwrap_or("");
        let node_state = parse_state(node.get("state"));
        let scope = NodeScope {
            page_state: page_state.clone(),
            node_state: node_state.clone(),
            has_node: true,
            node_id: node_id.clone(),
        };

        for field in ["opacity", "enabled"] {
            if let Some(value) = node.get(field) {
                self.validate_expression_field(value, &format!("{pointer}/{field}"), &scope);
            }
        }
        for field in ["gap", "padding", "cornerRadius"] {
            if let Some(value) = node.get(field) {
                self.validate_expression_field(value, &format!("{pointer}/{field}"), &scope);
            }
        }
        if node_type == "text" {
            if let Some(value) = node.get("fontSize") {
                self.validate_expression_field(value, &format!("{pointer}/fontSize"), &scope);
            }
        }
        if matches!(node_type, "slider" | "progress" | "number_input") {
            if let Some(value) = node.get("value") {
                self.validate_expression_field(value, &format!("{pointer}/value"), &scope);
            }
        }
        if matches!(node_type, "switch" | "checkbox") {
            if let Some(value) = node.get("checked") {
                self.validate_expression_field(value, &format!("{pointer}/checked"), &scope);
            }
        }
        if let Some(bindings) = node.get("bindings").and_then(Value::as_object) {
            for (key, value) in bindings {
                let expression_pointer = format!("{pointer}/bindings/{}", escape_pointer(key));
                if let Some(source) = value.as_str() {
                    self.validate_expression_source(source, &expression_pointer, &scope, Some(key));
                }
            }
        }
        if let Some(gestures) = node.get("gestures").and_then(Value::as_object) {
            if let Some(value) = gestures.get("disabled") {
                self.validate_expression_field(
                    value,
                    &format!("{pointer}/gestures/disabled"),
                    &scope,
                );
            }
        }
        if let Some(semantics) = node.get("semantics").and_then(Value::as_object) {
            if let Some(value) = semantics.get("disabled") {
                self.validate_expression_field(
                    value,
                    &format!("{pointer}/semantics/disabled"),
                    &scope,
                );
            }
            if let Some(actions) = semantics.get("actions").and_then(Value::as_array) {
                for (index, action) in actions.iter().enumerate() {
                    if let Some(handler) = action.get("handler") {
                        self.validate_action_list(
                            handler,
                            &format!("{pointer}/semantics/actions/{index}/handler"),
                            page_state,
                            &scope,
                            depth + 1,
                        );
                    }
                }
            }
        }
        if let Some(events) = node.get("events").and_then(Value::as_object) {
            self.validate_events(
                events,
                &format!("{pointer}/events"),
                page_state,
                &scope,
                depth,
            );
        }
        if let Some(lifecycle) = node.get("lifecycle") {
            self.validate_node_lifecycle(
                lifecycle,
                &format!("{pointer}/lifecycle"),
                page_state,
                &scope,
                depth + 1,
            );
        }
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for (index, child) in children.iter().enumerate() {
                self.validate_node(
                    child,
                    &format!("{pointer}/children/{index}"),
                    page_state,
                    false,
                    depth + 1,
                );
            }
        }
        if let Some(descendants) = node.get("descendants").and_then(Value::as_object) {
            for (key, partial) in descendants {
                let descendant_pointer = format!("{pointer}/descendants/{}", escape_pointer(key));
                let partial_scope = NodeScope {
                    page_state: page_state.clone(),
                    node_state: parse_state(partial.get("state")),
                    has_node: true,
                    node_id: partial
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .or_else(|| Some(key.clone())),
                };
                if let Some(events) = partial.get("events").and_then(Value::as_object) {
                    self.validate_events(
                        events,
                        &format!("{descendant_pointer}/events"),
                        page_state,
                        &partial_scope,
                        depth + 1,
                    );
                }
                if let Some(lifecycle) = partial.get("lifecycle") {
                    self.validate_node_lifecycle(
                        lifecycle,
                        &format!("{descendant_pointer}/lifecycle"),
                        page_state,
                        &partial_scope,
                        depth + 1,
                    );
                }
                if let Some(bindings) = partial.get("bindings").and_then(Value::as_object) {
                    for (key, value) in bindings {
                        if let Some(source) = value.as_str() {
                            self.validate_expression_source(
                                source,
                                &format!("{descendant_pointer}/bindings/{}", escape_pointer(key)),
                                &partial_scope,
                                Some(key),
                            );
                        }
                    }
                }
            }
        }
    }

    fn validate_events(
        &mut self,
        events: &Map<String, Value>,
        pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        depth: usize,
    ) {
        const HOOKS: [&str; 27] = [
            "onTap",
            "onDoubleTap",
            "onLongPress",
            "onPanStart",
            "onPanUpdate",
            "onPanEnd",
            "onScaleStart",
            "onScaleUpdate",
            "onScaleEnd",
            "onRotateStart",
            "onRotateUpdate",
            "onRotateEnd",
            "onHoverEnter",
            "onHoverLeave",
            "onPressStart",
            "onPressEnd",
            "onPressCancel",
            "onSwipe",
            "onContextMenu",
            "onRawPointer",
            "onChange",
            "onSubmit",
            "onFocus",
            "onBlur",
            "onKey",
            "onScroll",
            "onReachEnd",
        ];
        for hook in HOOKS {
            if let Some(list) = events.get(hook) {
                self.validate_action_list(
                    list,
                    &format!("{pointer}/{hook}"),
                    page_state,
                    scope,
                    depth + 1,
                );
            }
        }
    }

    fn validate_expression_field(&mut self, value: &Value, pointer: &str, scope: &NodeScope) {
        if let Some(source) = value.as_str() {
            self.validate_expression_source(source, pointer, scope, None);
        }
    }

    fn validate_expression_source(
        &mut self,
        source: &str,
        pointer: &str,
        scope: &NodeScope,
        field: Option<&str>,
    ) {
        if let Err(diagnostic) = Expression::compile(source) {
            self.push_at(
                "invalid_expression",
                format!("Invalid expression: {}", diagnostic.message),
                pointer,
                scope,
                None,
                field,
                ValidationSeverity::Error,
            );
        }
    }

    fn validate_action_list(
        &mut self,
        value: &Value,
        pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        depth: usize,
    ) {
        let Some(list) = value.as_array() else {
            self.push_at(
                "invalid_action",
                "ActionList must be a JSON array",
                pointer,
                scope,
                None,
                None,
                ValidationSeverity::Error,
            );
            return;
        };
        for (index, action) in list.iter().enumerate() {
            self.validate_action(
                action,
                &format!("{pointer}/{index}"),
                page_state,
                scope,
                &BTreeSet::new(),
                depth + 1,
            );
        }
    }

    fn validate_action(
        &mut self,
        value: &Value,
        pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        locals: &BTreeSet<String>,
        depth: usize,
    ) {
        if depth > self.max_depth {
            self.push_at(
                "max_depth_exceeded",
                "Action nesting exceeds the validation depth limit",
                pointer,
                scope,
                None,
                None,
                ValidationSeverity::Error,
            );
            return;
        }
        let Some(object) = value.as_object() else {
            self.push_at(
                "invalid_action",
                "Action must be a JSON object",
                pointer,
                scope,
                None,
                None,
                ValidationSeverity::Error,
            );
            return;
        };
        if object.len() != 1 {
            self.push_at(
                "invalid_action",
                format!("Action must have exactly one key, got {}", object.len()),
                pointer,
                scope,
                None,
                None,
                ValidationSeverity::Error,
            );
            return;
        }
        let (name, body) = object.iter().next().expect("single key checked");
        let name = name.as_str();
        let known = {
            let registry = self.registry.borrow();
            registry.contains(name)
        };
        if !known {
            self.push_at(
                "unknown_action",
                format!("Unknown action '{name}'"),
                pointer,
                scope,
                Some(name),
                None,
                ValidationSeverity::Error,
            );
            return;
        }
        for capability in required_capabilities(name) {
            if !self.declared_capabilities.contains(capability) {
                self.push_at(
                    "missing_capability",
                    format!(
                        "Action '{name}' requires capability '{}' which is not declared by the document",
                        capability_name(*capability)
                    ),
                    pointer,
                    scope,
                    Some(name),
                    None,
                    ValidationSeverity::Error,
                );
            }
        }

        let mut sanitized_body = body.clone();
        let mut path_error_reported = false;
        self.validate_action_nested(
            name,
            body,
            pointer,
            page_state,
            scope,
            locals,
            depth,
            &mut sanitized_body,
            &mut path_error_reported,
        );

        let sanitized_action = Value::Object({
            let mut map = Map::new();
            map.insert(name.to_owned(), sanitized_body);
            map
        });
        let parse_result = {
            let registry = self.registry.borrow();
            registry.parse_single(&sanitized_action)
        };
        if let Err(error) = parse_result {
            if path_error_reported && is_path_error(&error) {
                return;
            }
            if let Some(field) = factory_error_field(&error) {
                if self.field_diagnostic_reported(name, field, pointer) {
                    return;
                }
            }
            self.record_factory_error(name, &error, pointer, scope);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_action_nested(
        &mut self,
        name: &str,
        body: &Value,
        pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        locals: &BTreeSet<String>,
        depth: usize,
        sanitized_body: &mut Value,
        path_error_reported: &mut bool,
    ) {
        let action_pointer = format!("{pointer}/{name}");
        match name {
            "set" => self.validate_set(
                body,
                &action_pointer,
                page_state,
                scope,
                path_error_reported,
            ),
            "toggle" => {
                self.validate_single_path(
                    body,
                    &action_pointer,
                    page_state,
                    scope,
                    true,
                    path_error_reported,
                );
            }
            "delete" => {
                self.validate_single_path(
                    body,
                    &action_pointer,
                    page_state,
                    scope,
                    false,
                    path_error_reported,
                );
            }
            "paste" => {
                let target = match body {
                    Value::String(path) => Some((path.as_str(), action_pointer.clone())),
                    Value::Object(object) => match object.get("into") {
                        Some(Value::String(path)) => {
                            Some((path.as_str(), format!("{action_pointer}/into")))
                        }
                        Some(_) => {
                            self.report_invalid_string_field(name, "into", &action_pointer, scope);
                            None
                        }
                        None => None,
                    },
                    _ => None,
                };
                if let Some((path, ptr)) = target {
                    self.validate_state_write_path(
                        path,
                        &ptr,
                        page_state,
                        scope,
                        path_error_reported,
                        false,
                    );
                }
            }
            "fetch" => {
                if let Some(object) = body.as_object() {
                    for field in ["into", "loading"] {
                        match object.get(field) {
                            None => {}
                            Some(Value::String(path)) => {
                                self.validate_state_write_path(
                                    path,
                                    &format!("{action_pointer}/{field}"),
                                    page_state,
                                    scope,
                                    path_error_reported,
                                    false,
                                );
                            }
                            Some(_) => {
                                self.report_invalid_string_field(
                                    name,
                                    field,
                                    &action_pointer,
                                    scope,
                                );
                            }
                        }
                    }
                    self.validate_nested_field(
                        object.get("on_error"),
                        "on_error",
                        &action_pointer,
                        page_state,
                        scope,
                        locals,
                        depth,
                        sanitized_body,
                    );
                }
            }
            "call" => {
                if let Some(object) = body.as_object() {
                    match object.get("into") {
                        None => {}
                        Some(Value::String(path)) => {
                            self.validate_state_write_path(
                                path,
                                &format!("{action_pointer}/into"),
                                page_state,
                                scope,
                                path_error_reported,
                                false,
                            );
                        }
                        Some(_) => {
                            self.report_invalid_string_field(name, "into", &action_pointer, scope);
                        }
                    }
                    self.validate_nested_field(
                        object.get("on_error"),
                        "on_error",
                        &action_pointer,
                        page_state,
                        scope,
                        locals,
                        depth,
                        sanitized_body,
                    );
                }
            }
            "storage_wipe" => {
                if let Some(object) = body.as_object() {
                    self.validate_nested_field(
                        object.get("on_error"),
                        "on_error",
                        &action_pointer,
                        page_state,
                        scope,
                        locals,
                        depth,
                        sanitized_body,
                    );
                }
            }
            "if" => {
                if let Some(object) = body.as_object() {
                    for field in ["then", "else"] {
                        self.validate_nested_field(
                            object.get(field),
                            field,
                            &action_pointer,
                            page_state,
                            scope,
                            locals,
                            depth,
                            sanitized_body,
                        );
                    }
                }
            }
            "for_each" => {
                if let Some(object) = body.as_object() {
                    let mut child_locals = locals.clone();
                    let as_name = object
                        .get("as")
                        .and_then(Value::as_str)
                        .unwrap_or("item")
                        .to_owned();
                    child_locals.insert(as_name);
                    child_locals.insert("index".to_owned());
                    self.validate_nested_field(
                        object.get("do"),
                        "do",
                        &action_pointer,
                        page_state,
                        scope,
                        &child_locals,
                        depth,
                        sanitized_body,
                    );
                }
            }
            "parallel" | "race" => {
                if let Some(items) = body.as_array() {
                    for (index, item) in items.iter().enumerate() {
                        let item_pointer = format!("{action_pointer}/{index}");
                        if let Some(nested) = item.as_array() {
                            for (nested_index, nested_item) in nested.iter().enumerate() {
                                self.validate_action(
                                    nested_item,
                                    &format!("{item_pointer}/{nested_index}"),
                                    page_state,
                                    scope,
                                    locals,
                                    depth + 1,
                                );
                            }
                        } else if item.is_object() {
                            self.validate_action(
                                item,
                                &item_pointer,
                                page_state,
                                scope,
                                locals,
                                depth + 1,
                            );
                        } else {
                            self.push_at(
                                "invalid_action",
                                "parallel/race entries must be actions or action lists",
                                &item_pointer,
                                scope,
                                Some(name),
                                None,
                                ValidationSeverity::Error,
                            );
                        }
                    }
                    *sanitized_body = Value::Array(Vec::new());
                }
            }
            "confirm" => {
                if let Some(object) = body.as_object() {
                    for field in ["on_confirm", "on_cancel"] {
                        self.validate_nested_field(
                            object.get(field),
                            field,
                            &action_pointer,
                            page_state,
                            scope,
                            locals,
                            depth,
                            sanitized_body,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_nested_field(
        &mut self,
        value: Option<&Value>,
        field: &str,
        action_pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        locals: &BTreeSet<String>,
        depth: usize,
        sanitized_body: &mut Value,
    ) {
        let Some(value) = value else {
            return;
        };
        if let Some(list) = value.as_array() {
            for (index, item) in list.iter().enumerate() {
                self.validate_action(
                    item,
                    &format!("{action_pointer}/{field}/{index}"),
                    page_state,
                    scope,
                    locals,
                    depth + 1,
                );
            }
            if let Value::Object(map) = sanitized_body {
                map.insert(field.to_owned(), Value::Array(Vec::new()));
            }
        }
    }

    fn validate_set(
        &mut self,
        body: &Value,
        action_pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        path_error_reported: &mut bool,
    ) {
        let Some(object) = body.as_object() else {
            return;
        };
        if let (Some(target), Some(value)) = (object.get("target"), object.get("value")) {
            if let (Some(target), Some(_)) = (target.as_str(), value.as_str()) {
                self.validate_state_write_path(
                    target,
                    &format!("{action_pointer}/target"),
                    page_state,
                    scope,
                    path_error_reported,
                    false,
                );
            }
            return;
        }
        for (target, value) in object {
            if value.as_str().is_none() {
                continue;
            }
            self.validate_state_write_path(
                target,
                &format!("{action_pointer}/{}", escape_pointer(target)),
                page_state,
                scope,
                path_error_reported,
                false,
            );
        }
    }

    fn validate_single_path(
        &mut self,
        body: &Value,
        action_pointer: &str,
        page_state: &Option<StateSchema>,
        scope: &NodeScope,
        require_bool: bool,
        path_error_reported: &mut bool,
    ) {
        let Some(path) = body.as_str() else {
            return;
        };
        self.validate_state_write_path(
            path,
            action_pointer,
            page_state,
            scope,
            path_error_reported,
            require_bool,
        );
    }

    fn validate_state_write_path(
        &mut self,
        source: &str,
        pointer: &str,
        _page_state: &Option<StateSchema>,
        scope: &NodeScope,
        path_error_reported: &mut bool,
        require_bool: bool,
    ) {
        let path = match StatePath::parse(source) {
            Ok(path) => path,
            Err(error) => {
                *path_error_reported = true;
                self.push_at(
                    "invalid_state_path",
                    format!("Invalid state path '{source}': {error}"),
                    pointer,
                    scope,
                    None,
                    None,
                    ValidationSeverity::Error,
                );
                return;
            }
        };
        if let Err(error) = path.check_writable() {
            *path_error_reported = true;
            let code = match error {
                PathError::ReadOnlyScope(_) => "read_only_target",
                _ => "invalid_state_path",
            };
            let message = match &error {
                PathError::ReadOnlyScope(scope_prefix) => format!(
                    "Cannot write to read-only scope {}",
                    scope_prefix.as_prefix()
                ),
                _ => format!("Invalid state path '{source}': {error}"),
            };
            self.push_at(
                code,
                message,
                pointer,
                scope,
                None,
                None,
                ValidationSeverity::Error,
            );
            return;
        }
        if matches!(path.scope, crate::state::Scope::SelfNode) && !scope.has_node {
            *path_error_reported = true;
            self.push_at(
                "missing_context",
                "$self write requires a node context",
                pointer,
                scope,
                None,
                None,
                ValidationSeverity::Error,
            );
            return;
        }
        let schema = match path.scope {
            crate::state::Scope::App => self.doc_state.clone(),
            crate::state::Scope::Page => scope.page_state.clone(),
            crate::state::Scope::SelfNode => scope.node_state.clone(),
            _ => None,
        };
        if schema.is_none() {
            return;
        }
        let schema = schema.as_ref().expect("checked");
        if require_bool {
            match state_path_type(schema, &path) {
                TypeProbe::Resolved(types) if !types.iter().any(|ty| type_may_be_bool(ty)) => {
                    self.push_at(
                        "state_type_mismatch",
                        format!(
                            "toggle target '{source}' is declared as {} rather than bool",
                            describe_types(&types)
                        ),
                        pointer,
                        scope,
                        None,
                        None,
                        ValidationSeverity::Error,
                    );
                }
                _ => {}
            }
        } else if let Err(message) = validate_state_path_type(schema, &path) {
            self.push_at(
                "state_type_mismatch",
                format!("Invalid write to '{source}': {message}"),
                pointer,
                scope,
                None,
                None,
                ValidationSeverity::Error,
            );
        }
    }

    fn report_invalid_string_field(
        &mut self,
        action: &str,
        field: &str,
        action_pointer: &str,
        scope: &NodeScope,
    ) {
        self.push_at(
            "invalid_field",
            format!("Action '{action}' has invalid field '{field}': must be string (state path)"),
            format!("{action_pointer}/{field}"),
            scope,
            Some(action),
            Some(field),
            ValidationSeverity::Error,
        );
    }

    fn field_diagnostic_reported(&self, action: &str, field: &str, pointer: &str) -> bool {
        let expected_path = format!("{pointer}/{action}/{field}");
        self.diagnostics.iter().any(|diagnostic| {
            diagnostic.action.as_deref() == Some(action)
                && diagnostic.field.as_deref() == Some(field)
                && diagnostic.path == expected_path
        })
    }

    fn record_factory_error(
        &mut self,
        action: &str,
        error: &ActionError,
        pointer: &str,
        scope: &NodeScope,
    ) {
        let (code, message, field) = match error {
            ActionError::UnknownAction(name) => {
                ("unknown_action", format!("Unknown action '{name}'"), None)
            }
            ActionError::Expression(diagnostic) => (
                "invalid_expression",
                format!("Invalid expression: {}", diagnostic.message),
                None,
            ),
            ActionError::MissingField { name, field } => (
                "missing_field",
                format!("Action '{name}' is missing required field '{field}'"),
                Some((*field).to_owned()),
            ),
            ActionError::FieldType {
                name,
                field,
                message,
            } => (
                "invalid_field",
                format!("Action '{name}' has invalid field '{field}': {message}"),
                Some((*field).to_owned()),
            ),
            ActionError::Custom(message) if is_path_message(message) => {
                ("invalid_state_path", message.clone(), None)
            }
            ActionError::Custom(message) => ("invalid_action", message.clone(), None),
            other => ("invalid_action", other.to_string(), None),
        };
        let mut diagnostic =
            ValidationDiagnostic::new(ValidationSeverity::Error, code, message, pointer);
        diagnostic.node_id = scope.node_id.clone();
        diagnostic.action = Some(action.to_owned());
        diagnostic.field = field;
        self.diagnostics.push(diagnostic);
    }
}

fn is_path_error(error: &ActionError) -> bool {
    matches!(error, ActionError::Custom(message) if is_path_message(message))
}

fn factory_error_field(error: &ActionError) -> Option<&'static str> {
    match error {
        ActionError::MissingField { field, .. } | ActionError::FieldType { field, .. } => {
            Some(*field)
        }
        _ => None,
    }
}

fn is_path_message(message: &str) -> bool {
    message.starts_with("set.")
        || message.starts_with("toggle:")
        || message.starts_with("delete:")
        || message.starts_with("fetch.into:")
        || message.starts_with("fetch.loading:")
        || message.starts_with("paste.into:")
        || message.starts_with("call.into:")
}

fn parse_state(value: Option<&Value>) -> Option<StateSchema> {
    value
        .cloned()
        .and_then(|value| serde_json::from_value::<StateSchema>(value).ok())
}

fn escape_pointer(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

fn capability_name(capability: Capability) -> &'static str {
    match capability {
        Capability::Storage => "storage",
        Capability::Network => "network",
        Capability::Camera => "camera",
        Capability::Microphone => "microphone",
        Capability::Location => "location",
        Capability::Notifications => "notifications",
        Capability::Clipboard => "clipboard",
        Capability::Biometric => "biometric",
        Capability::FileSystem => "file_system",
        Capability::Haptic => "haptic",
        #[cfg(feature = "dev-asp")]
        Capability::Automation(_) => "automation",
    }
}

#[derive(Debug)]
enum TypeProbe<'a> {
    Resolved(Vec<&'a StateType>),
    Dynamic,
    Missing,
}

fn state_path_type<'a>(schema: &'a StateSchema, path: &StatePath) -> TypeProbe<'a> {
    let Some(crate::state::Segment::Key(root)) = path.segments.first() else {
        return TypeProbe::Missing;
    };
    let Some(entry) = schema.get(root) else {
        return TypeProbe::Missing;
    };
    let mut candidates = vec![&entry.kind];
    let segment_count = path.segments.len();
    for (index, segment) in path.segments[1..].iter().enumerate() {
        let final_segment = index + 2 == segment_count;
        match step_type_candidates(&candidates, segment, final_segment) {
            TypeStep::Candidates(next) => candidates = next,
            TypeStep::Dynamic => return TypeProbe::Dynamic,
            TypeStep::Invalid => return TypeProbe::Missing,
        }
    }
    TypeProbe::Resolved(candidates)
}

fn validate_state_path_type(schema: &StateSchema, path: &StatePath) -> Result<(), String> {
    let Some(crate::state::Segment::Key(root)) = path.segments.first() else {
        return Ok(());
    };
    let Some(entry) = schema.get(root) else {
        return Ok(());
    };
    let mut candidates = vec![&entry.kind];
    let segment_count = path.segments.len();
    for (index, segment) in path.segments[1..].iter().enumerate() {
        let final_segment = index + 2 == segment_count;
        match step_type_candidates(&candidates, segment, final_segment) {
            TypeStep::Candidates(next) => candidates = next,
            TypeStep::Dynamic => return Ok(()),
            TypeStep::Invalid => {
                return Err(format!(
                    "declared type {} does not support this segment",
                    describe_types(&candidates)
                ));
            }
        }
    }
    Ok(())
}

enum TypeStep<'a> {
    Candidates(Vec<&'a StateType>),
    Dynamic,
    Invalid,
}

fn step_type_candidates<'a>(
    candidates: &[&'a StateType],
    segment: &crate::state::Segment,
    final_segment: bool,
) -> TypeStep<'a> {
    use crate::state::Segment;
    let mut flat = Vec::new();
    for candidate in candidates {
        expand_one_of(candidate, &mut flat);
    }
    let mut next = Vec::new();
    let mut dynamic = false;
    for ty in flat {
        match ty {
            StateType::OneOf { .. } => {}
            StateType::Object { object } => match segment {
                Segment::Key(key) => match object.get(key) {
                    Some(child) => next.push(child),
                    None if final_segment => dynamic = true,
                    None => {}
                },
                Segment::Index(_) => {}
            },
            StateType::Array { array } => match segment {
                Segment::Index(_) => next.push(array.as_ref()),
                Segment::Key(_) => {}
            },
            StateType::Primitive(primitive) => match (primitive, segment) {
                (PrimitiveType::Object, Segment::Key(_)) => dynamic = true,
                (PrimitiveType::Array, Segment::Index(_)) => dynamic = true,
                _ => {}
            },
        }
    }
    if dynamic {
        TypeStep::Dynamic
    } else if next.is_empty() {
        TypeStep::Invalid
    } else {
        TypeStep::Candidates(next)
    }
}

fn expand_one_of<'a>(ty: &'a StateType, out: &mut Vec<&'a StateType>) {
    match ty {
        StateType::OneOf { options } => {
            for option in options {
                expand_one_of(option, out);
            }
        }
        other => out.push(other),
    }
}

fn describe_types(types: &[&StateType]) -> String {
    let mut names: Vec<String> = types.iter().map(|ty| describe_type(ty)).collect();
    names.sort();
    names.dedup();
    names.join(" or ")
}

fn type_may_be_bool(ty: &StateType) -> bool {
    match ty {
        StateType::Primitive(PrimitiveType::Bool) => true,
        StateType::OneOf { options } => options.iter().any(type_may_be_bool),
        _ => false,
    }
}

fn describe_type(ty: &StateType) -> String {
    match ty {
        StateType::Primitive(primitive) => match primitive {
            PrimitiveType::Int => "int".into(),
            PrimitiveType::Float => "float".into(),
            PrimitiveType::Number => "number".into(),
            PrimitiveType::String => "string".into(),
            PrimitiveType::Bool => "bool".into(),
            PrimitiveType::Array => "array".into(),
            PrimitiveType::Object => "object".into(),
            PrimitiveType::Date => "date".into(),
        },
        StateType::OneOf { .. } => "oneOf".into(),
        StateType::Array { .. } => "array".into(),
        StateType::Object { .. } => "object".into(),
    }
}

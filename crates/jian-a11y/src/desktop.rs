//! Desktop accessibility bridge (`accesskit_macos`, `accesskit_windows`,
//! `accesskit_unix`) and platform-independent AccessKit action translation.

use std::collections::HashMap;

use accesskit::{Action, ActionData, ActionRequest, NodeId, TreeUpdate};

use crate::error::{A11yError, A11yResult};

/// High-level action intent resolved from an [`accesskit::ActionRequest`] and a
/// `NodeId -> schema_id` lookup table.
#[derive(Clone, Debug, PartialEq)]
pub enum A11yActionIntent {
    Click { schema_id: String },
    Focus { schema_id: String },
    Blur { schema_id: String },
    Increment { schema_id: String },
    Decrement { schema_id: String },
    SetValue { schema_id: String, value: String },
    SetNumericValue { schema_id: String, value: f64 },
    ScrollIntoView { schema_id: String },
    Expand { schema_id: String },
    Collapse { schema_id: String },
}

/// Translate an incoming [`accesskit::ActionRequest`] into a typed
/// [`A11yActionIntent`] targeting a `.op` schema node id.
pub fn translate_action_request(
    request: &ActionRequest,
    id_map: &HashMap<NodeId, String>,
) -> A11yResult<A11yActionIntent> {
    let schema_id = id_map
        .get(&request.target_node)
        .cloned()
        .ok_or(A11yError::UnknownNodeId(request.target_node.0))?;

    match request.action {
        Action::Click => Ok(A11yActionIntent::Click { schema_id }),
        Action::Focus => Ok(A11yActionIntent::Focus { schema_id }),
        Action::Blur => Ok(A11yActionIntent::Blur { schema_id }),
        Action::Increment => Ok(A11yActionIntent::Increment { schema_id }),
        Action::Decrement => Ok(A11yActionIntent::Decrement { schema_id }),
        Action::ScrollIntoView => Ok(A11yActionIntent::ScrollIntoView { schema_id }),
        Action::Expand => Ok(A11yActionIntent::Expand { schema_id }),
        Action::Collapse => Ok(A11yActionIntent::Collapse { schema_id }),
        Action::SetValue => match request.data.as_ref() {
            Some(ActionData::Value(val)) => Ok(A11yActionIntent::SetValue {
                schema_id,
                value: val.to_string(),
            }),
            Some(ActionData::NumericValue(num)) => Ok(A11yActionIntent::SetNumericValue {
                schema_id,
                value: *num,
            }),
            _ => Err(A11yError::UnsupportedAction(
                "SetValue requires Value or NumericValue ActionData".into(),
            )),
        },
        other => Err(A11yError::UnsupportedAction(format!("{other:?}"))),
    }
}

/// Stateful desktop accessibility coordinator holding the latest projected
/// `TreeUpdate` and pending assistive-technology action intents.
#[derive(Debug, Default)]
pub struct DesktopBridge {
    latest_update: Option<TreeUpdate>,
    id_map: HashMap<NodeId, String>,
    pending_intents: Vec<A11yActionIntent>,
    active: bool,
}

impl DesktopBridge {
    pub fn new() -> Self {
        Self::default()
    }

    /// Mark whether an OS screen reader or assistive client is active.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Store the latest projected [`TreeUpdate`] and reverse ID map.
    pub fn publish_update(&mut self, update: TreeUpdate, id_map: HashMap<NodeId, String>) {
        self.latest_update = Some(update);
        self.id_map = id_map;
    }

    /// Handle an [`accesskit::ActivationHandler::request_initial_tree`] callback.
    pub fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.active = true;
        self.latest_update.clone()
    }

    /// Queue a translated [`A11yActionIntent`] from an incoming [`ActionRequest`].
    pub fn enqueue_action(&mut self, request: &ActionRequest) -> A11yResult<()> {
        let intent = translate_action_request(request, &self.id_map)?;
        self.pending_intents.push(intent);
        Ok(())
    }

    /// Drain all queued action intents for execution on the UI runtime.
    pub fn drain_intents(&mut self) -> Vec<A11yActionIntent> {
        std::mem::take(&mut self.pending_intents)
    }

    /// Name of the native desktop AccessKit backend compiled in for this target.
    pub const fn compiled_backend_name() -> &'static str {
        #[cfg(all(feature = "desktop", target_os = "macos"))]
        {
            "accesskit_macos"
        }
        #[cfg(all(feature = "desktop", target_os = "windows"))]
        {
            "accesskit_windows"
        }
        #[cfg(all(
            feature = "desktop",
            not(any(
                target_os = "macos",
                target_os = "windows",
                target_os = "ios",
                target_os = "android",
                target_arch = "wasm32",
                target_env = "ohos"
            ))
        ))]
        {
            "accesskit_unix"
        }
        #[cfg(not(all(
            feature = "desktop",
            not(any(
                target_os = "ios",
                target_os = "android",
                target_arch = "wasm32",
                target_env = "ohos"
            ))
        )))]
        {
            "headless"
        }
    }
}

/// Native macOS `accesskit_macos` adapter re-export (when `desktop` feature is enabled).
#[cfg(all(feature = "desktop", target_os = "macos"))]
pub mod native {
    pub use accesskit_macos::{Adapter, QueuedEvents, SubclassingAdapter};
}

/// Native Windows `accesskit_windows` adapter re-export (when `desktop` feature is enabled).
#[cfg(all(feature = "desktop", target_os = "windows"))]
pub mod native {
    pub use accesskit_windows::{Adapter, QueuedEvents, SubclassingAdapter};
}

/// Native Unix/Linux `accesskit_unix` adapter re-export (when `desktop` feature is enabled).
#[cfg(all(
    feature = "desktop",
    not(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "ios",
        target_os = "android",
        target_arch = "wasm32",
        target_env = "ohos"
    ))
))]
pub mod native {
    pub use accesskit_unix::Adapter;
}

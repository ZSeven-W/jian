//! Headless scenarios for a mounted Jian UI view. Only the caller owns the
//! application and any external services. Steps run synchronously in order.

use accesskit::Role;
use jian_ui::{Keystroke, TestAppContext};
use serde::{Deserialize, Serialize};

/// A reusable JSON test plan. Parse the whole plan before sending any input.
pub struct Scenario {
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Click {
        id: String,
    },
    ClickRole {
        role: Role,
        label: String,
    },
    Key {
        key: String,
    },
    Text {
        text: String,
    },
    Resize {
        width: u32,
        height: u32,
    },
    Expect {
        role: Role,
        label: String,
        value: Option<String>,
        focused: Option<bool>,
        disabled: Option<bool>,
    },
    ExpectSize {
        id: String,
        min_width: u32,
        min_height: u32,
    },
    ExpectAbsent {
        id: String,
    },
}

/// A first failure uses one-based step numbers and never echoes input text.
#[derive(Debug, Serialize)]
pub struct Failure {
    pub step: usize,
    pub op: &'static str,
    pub message: String,
}

/// Stable machine-readable result. No wall-clock timings or process-local IDs.
#[derive(Debug, Serialize)]
pub struct Report {
    pub ok: bool,
    pub passed_steps: usize,
    pub total_steps: usize,
    pub viewport: [f32; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

impl Scenario {
    /// Reject malformed fields and invalid operations before invoking the host.
    pub fn parse(json: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plan {
            steps: Vec<Step>,
        }
        let plan: Plan = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if plan.steps.is_empty() {
            return Err("expected at least one step".into());
        }
        for (i, step) in plan.steps.iter().enumerate() {
            let error = match step {
                Step::Resize { width, height }
                    if !(1..=4096).contains(width) || !(1..=4096).contains(height) =>
                {
                    Some("logical dimensions must be between 1 and 4096")
                }
                Step::Key { key } if Keystroke::parse(key).is_err() => Some("invalid keystroke"),
                Step::Text { text } if text.is_empty() => Some("expected nonempty text"),
                Step::ExpectSize {
                    min_width: 0,
                    min_height: 0,
                    ..
                } => Some("at least one minimum dimension must be positive"),
                _ => None,
            };
            if let Some(error) = error {
                return Err(format!("step {} ({}): {error}", i + 1, step.name()));
            }
        }
        Ok(Self { steps: plan.steps })
    }

    /// Run against a mounted view. Stops at the first failure, leaving the
    /// app available for inspection. No window, GPU or system input required.
    pub fn run(&self, cx: &mut TestAppContext) -> Report {
        let mut failure = None;
        let mut passed_steps = 0;
        for (i, step) in self.steps.iter().enumerate() {
            if let Err(message) = step.execute(cx) {
                failure = Some(Failure {
                    step: i + 1,
                    op: step.name(),
                    message,
                });
                break;
            }
            passed_steps += 1;
        }
        let (w, h) = cx.window.viewport_size();
        Report {
            ok: failure.is_none(),
            passed_steps,
            total_steps: self.steps.len(),
            viewport: [w, h],
            failure,
        }
    }
}

impl Step {
    fn name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::ClickRole { .. } => "click_role",
            Self::Text { .. } => "text",
            Self::Key { .. } => "key",
            Self::Resize { .. } => "resize",
            Self::Expect { .. } => "expect",
            Self::ExpectSize { .. } => "expect_size",
            Self::ExpectAbsent { .. } => "expect_absent",
        }
    }

    fn execute(&self, cx: &mut TestAppContext) -> Result<(), String> {
        match self {
            Self::Click { id } => {
                cx.click_on(id.clone()).map_err(|e| e.to_string())?;
            }
            Self::ClickRole { role, label } => {
                cx.click_by_role(*role, label).map_err(|e| e.to_string())?;
            }
            Self::Text { text } => {
                cx.render_frame().map_err(|e| e.to_string())?;
                if !cx.window.wants_text_input() {
                    return Err("focus an editable text control before committing text".into());
                }
                if !cx.text_input(text) {
                    return Err("focused control did not handle text".into());
                }
            }
            Self::Key { key } => {
                cx.render_frame().map_err(|e| e.to_string())?;
                let stroke = Keystroke::parse(key).map_err(|e| e.to_string())?;
                if !cx.key_down(&stroke.key, stroke.modifiers) {
                    return Err(format!("unhandled key {key:?}"));
                }
            }
            Self::Resize { width, height } => {
                cx.window
                    .resize(*width as f32, *height as f32, cx.window.scale_factor());
                cx.render_frame().map_err(|e| e.to_string())?;
            }
            Self::Expect {
                role,
                label,
                value,
                focused,
                disabled,
            } => {
                let frame = cx.render_frame().map_err(|e| e.to_string())?;
                let (id, node) = frame.by_role(*role, label).map_err(|e| e.to_string())?;
                if value
                    .as_ref()
                    .is_some_and(|v| node.value() != Some(v.as_str()))
                {
                    return Err(format!("{role:?} {label:?} value mismatch"));
                }
                let has_focus = frame.a11y_tree.focus == id;
                if focused.is_some_and(|want| has_focus != want) {
                    return Err(format!("{role:?} {label:?} focused={has_focus}"));
                }
                if disabled.is_some_and(|want| node.is_disabled() != want) {
                    return Err(format!(
                        "{role:?} {label:?} disabled={}",
                        node.is_disabled()
                    ));
                }
            }
            Self::ExpectSize {
                id,
                min_width,
                min_height,
            } => {
                let rect = cx.unique_bounds(id.clone()).map_err(|e| e.to_string())?;
                if !rect.size.is_finite()
                    || rect.size.x < *min_width as f32
                    || rect.size.y < *min_height as f32
                {
                    return Err(format!(
                        "id={id} measured {}x{}, expected at least {min_width}x{min_height}",
                        rect.size.x, rect.size.y
                    ));
                }
            }
            Self::ExpectAbsent { id } => {
                let frame = cx.render_frame().map_err(|e| e.to_string())?;
                if frame.bounds(id.clone()).is_some() {
                    return Err(format!("id={id} still present in layout"));
                }
            }
        }
        Ok(())
    }
}

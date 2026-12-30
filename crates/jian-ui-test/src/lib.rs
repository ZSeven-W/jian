//! Deterministic scenarios for mounted native views and embedded Jian documents.
//! See the included scenarios for examples of the public JSON contract.
pub mod fixtures;
mod input;
#[cfg(all(feature = "tools", not(target_arch = "wasm32")))]
pub mod tools;

use accesskit::Role;
use jian_ui::{test_harness::TargetError, Keystroke, TestAppContext};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Serialize)]
pub struct Scenario {
    steps: Vec<Step>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Locator {
    role: Role,
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    within: Option<String>,
}

fn segments() -> u32 {
    6
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Click {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        fallback: Option<Locator>,
    },
    ClickRole {
        role: Role,
        label: String,
        within: Option<String>,
    },
    Key {
        key: String,
    },
    Text {
        text: String,
    },
    Ime {
        #[serde(default)]
        preedit: String,
        commit: Option<String>,
    },
    Resize {
        width: u32,
        height: u32,
        scale: Option<f32>,
    },
    Advance {
        ms: u64,
    },
    WaitFor {
        role: Role,
        label: String,
        within: Option<String>,
        value: Option<String>,
        timeout_ms: u64,
    },
    Hover {
        id: String,
    },
    Scroll {
        id: String,
        #[serde(default)]
        dx: f32,
        dy: f32,
    },
    Touch {
        id: String,
    },
    Drag {
        id: String,
        dx: f32,
        dy: f32,
        #[serde(default = "segments")]
        steps: u32,
        #[serde(default)]
        touch: bool,
    },
    Expect {
        role: Role,
        label: String,
        within: Option<String>,
        value: Option<String>,
        focused: Option<bool>,
        disabled: Option<bool>,
        visible: Option<bool>,
    },
    ExpectSize {
        id: String,
        min_width: u32,
        min_height: u32,
    },
    ExpectAbsent {
        id: String,
    },
    ExpectBlocked {
        id: String,
    },
    ExpectState {
        key: String,
        value: Value,
        within: Option<String>,
    },
    ExpectCaret {
        visible: bool,
    },
    ExpectPreedit {
        text: String,
    },
}

#[derive(Debug, Serialize)]
pub struct Failure {
    pub step: usize,
    pub op: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub ok: bool,
    pub passed_steps: usize,
    pub total_steps: usize,
    pub viewport: [f32; 2],
    pub time_ms: u64,
    pub pending: Vec<(u64, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repaired: Vec<usize>,
}

impl Scenario {
    pub fn parse(source: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plan {
            steps: Vec<Step>,
        }
        let plan: Plan = serde_json::from_str(source).map_err(|e| e.to_string())?;
        if plan.steps.is_empty() || plan.steps.len() > 4096 {
            return Err("expected 1..4096 steps".into());
        }
        for (i, s) in plan.steps.iter().enumerate() {
            let problem = match s {
                Step::Resize {
                    width,
                    height,
                    scale,
                } if !(1..=4096).contains(width)
                    || !(1..=4096).contains(height)
                    || scale.is_some_and(|f| {
                        !(0.5..=4.).contains(&f) || f * (*width).max(*height) as f32 > 8192.
                    }) =>
                {
                    Some("invalid viewport or scale")
                }
                Step::Key { key } if Keystroke::parse(key).is_err() => Some("invalid keystroke"),
                Step::Text { text } if text.is_empty() => Some("expected nonempty text"),
                Step::Drag { steps, .. } if !(1..=128).contains(steps) => {
                    Some("invalid drag segment count")
                }
                Step::WaitFor { timeout_ms, .. } if *timeout_ms > 60_000 => {
                    Some("timeout exceeds 60000 ms")
                }
                Step::ExpectSize {
                    min_width: 0,
                    min_height: 0,
                    ..
                } => Some("a minimum dimension must be positive"),
                _ => None,
            };
            if let Some(reason) = problem {
                return Err(format!("step {} ({}): {reason}", i + 1, s.name()));
            }
        }
        Ok(Self { steps: plan.steps })
    }

    pub fn run(&self, cx: &mut TestAppContext) -> Report {
        self.clone().replay(cx, false)
    }

    /// Repair only stale IDs with an explicitly recorded, still unique semantic locator.
    /// Never weaken an assertion or bypass a disabled or intercepted control.
    pub fn replay(&mut self, cx: &mut TestAppContext, repair: bool) -> Report {
        cx.window.use_virtual_time();
        let mut failure = None;
        let mut repaired = Vec::new();
        let mut passed_steps = 0;
        for (i, step) in self.steps.iter_mut().enumerate() {
            let result = step.execute(cx, repair);
            match result {
                Ok(Some(replacement)) => {
                    *step = replacement;
                    repaired.push(i + 1);
                }
                Ok(None) => {}
                Err(message) => {
                    failure = Some(Failure {
                        step: i + 1,
                        op: step.name(),
                        message,
                    });
                    break;
                }
            }
            passed_steps += 1;
        }
        let (w, h) = cx.window.viewport_size();
        let mut pending = cx.window.pending_work();
        for entity in cx.window.op_views() {
            if let Some(next) = entity.read(&cx.app).last_frame_directive().next_wake_ms {
                pending.push((next, "op-runtime".into()));
            }
        }
        Report {
            ok: failure.is_none(),
            passed_steps,
            total_steps: self.steps.len(),
            viewport: [w, h],
            failure,
            repaired,
            time_ms: cx.window.virtual_time_ms().unwrap_or_default(),
            pending,
        }
    }
}

fn frame(cx: &mut TestAppContext) -> Result<(), String> {
    cx.render_frame().map(|_| ()).map_err(|e| e.to_string())
}
fn advance(cx: &mut TestAppContext, ms: u64) -> Result<(), String> {
    cx.window
        .advance_time(ms, &mut cx.app)
        .map_err(|e| e.to_string())?;
    frame(cx)
}

impl Step {
    fn name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::ClickRole { .. } => "click_role",
            Self::Key { .. } => "key",
            Self::Text { .. } => "text",
            Self::Ime { .. } => "ime",
            Self::Resize { .. } => "resize",
            Self::Advance { .. } => "advance",
            Self::WaitFor { .. } => "wait_for",
            Self::Hover { .. } => "hover",
            Self::Scroll { .. } => "scroll",
            Self::Touch { .. } => "touch",
            Self::Drag { .. } => "drag",
            Self::Expect { .. } => "expect",
            Self::ExpectSize { .. } => "expect_size",
            Self::ExpectAbsent { .. } => "expect_absent",
            Self::ExpectBlocked { .. } => "expect_blocked",
            Self::ExpectState { .. } => "expect_state",
            Self::ExpectCaret { .. } => "expect_caret",
            Self::ExpectPreedit { .. } => "expect_preedit",
        }
    }
    fn execute(&self, cx: &mut TestAppContext, repair: bool) -> Result<Option<Step>, String> {
        match self {
            Self::Click { id, fallback } => match cx.click_on(id.clone()) {
                Ok(_) => {}
                Err(TargetError::Missing(_)) if repair && fallback.is_some() => {
                    let loc = fallback.as_ref().unwrap();
                    cx.click_by_role_in(loc.role, &loc.label, loc.within.as_deref())
                        .map_err(|e| e.to_string())?;
                    return Ok(Some(Step::ClickRole {
                        role: loc.role,
                        label: loc.label.clone(),
                        within: loc.within.clone(),
                    }));
                }
                Err(e) => return Err(e.to_string()),
            },
            Self::ClickRole {
                role,
                label,
                within,
            } => {
                cx.click_by_role_in(*role, label, within.as_deref())
                    .map_err(|e| e.to_string())?;
            }
            Self::Key { key } => {
                frame(cx)?;
                let stroke = Keystroke::parse(key).map_err(|e| e.to_string())?;
                if !cx.key_down(&stroke.key, stroke.modifiers) {
                    return Err(format!("unhandled key {key:?}"));
                }
            }
            Self::Text { .. } | Self::Ime { .. } => {
                frame(cx)?;
                let host = cx
                    .window
                    .op_views()
                    .find(|e| cx.window.is_focused(e.read(&cx.app).focus_handle()))
                    .cloned();
                if let Some(host) = host {
                    let composing = cx.window.ime_preedit().is_some();
                    let accepted =
                        host.update(&mut cx.app, |view, ctx| -> Result<bool, String> {
                            use jian_core::gesture::{ImeEvent, ImeKind};
                            let rt = view.runtime_mut();
                            let handled = match self {
                                Self::Text { text } => rt.dispatch_text_input(text),
                                Self::Ime { preedit, commit } => {
                                    if !composing {
                                        rt.dispatch_ime(ImeEvent {
                                            kind: ImeKind::CompositionStart,
                                            text: String::new(),
                                        })
                                        .map_err(|e| e.to_string())?;
                                    }
                                    if let Some(text) = commit {
                                        rt.dispatch_ime(ImeEvent {
                                            kind: ImeKind::CompositionEnd,
                                            text: text.clone(),
                                        })
                                    } else {
                                        rt.dispatch_ime(ImeEvent {
                                            kind: ImeKind::CompositionUpdate { selection: None },
                                            text: preedit.clone(),
                                        })
                                    }
                                }
                                _ => unreachable!(),
                            }
                            .map_err(|e| e.to_string())?;
                            view.sync_dirty_to_notify(ctx);
                            Ok(handled)
                        })?;
                    if !accepted {
                        return Err("embedded field rejected text".into());
                    }
                    let preedit = match self {
                        Self::Ime {
                            preedit,
                            commit: None,
                        } => Some(preedit.clone()),
                        _ => None,
                    };
                    cx.window.set_ime_preedit(preedit);
                } else {
                    if !cx.window.wants_text_input() {
                        return Err("focus an editable text control before committing text".into());
                    }
                    let commit = match self {
                        Self::Ime { preedit, commit } => {
                            cx.window.set_ime_preedit(Some(preedit.clone()));
                            commit.as_deref()
                        }
                        Self::Text { text } => Some(text.as_str()),
                        _ => unreachable!(),
                    };
                    if commit.is_some_and(|s| !cx.text_input(s)) {
                        return Err("unhandled committed text".into());
                    }
                }
            }
            Self::Resize {
                width,
                height,
                scale,
            } => {
                let scale = scale.unwrap_or(cx.window.scale_factor());
                if (*width).max(*height) as f32 * scale > 8192. {
                    return Err("physical viewport exceeds 8192".into());
                }
                cx.window.resize(*width as f32, *height as f32, scale);
                frame(cx)?;
            }
            Self::Advance { ms } => advance(cx, *ms)?,
            Self::WaitFor {
                role,
                label,
                within,
                value,
                timeout_ms,
            } => {
                let end = cx
                    .window
                    .virtual_time_ms()
                    .unwrap()
                    .saturating_add(*timeout_ms);
                loop {
                    let now = cx.window.virtual_time_ms().unwrap();
                    let tree = cx.inspect().map_err(|e| e.to_string())?;
                    match tree.find(*role, label, within.as_deref()) {
                        Ok(c) if c.visible && (value.is_none() || &c.value == value) => break,
                        Err(TargetError::Ambiguous(_)) => {
                            return Err(format!("multiple matches for {role:?} {label:?}"))
                        }
                        _ => {}
                    }
                    if now >= end {
                        return Err(format!(
                            "timeout after {timeout_ms}ms waiting for {role:?} {label:?}"
                        ));
                    }
                    let next = cx.window.pending_work().first().map(|p| p.0).unwrap_or(end);
                    let dt = next.saturating_sub(now).min(end - now).min(16);
                    advance(cx, dt)?;
                }
            }
            Self::Hover { id } => {
                let p = cx.pointer_target(id.clone()).map_err(|e| e.to_string())?;
                cx.mouse_move(p.x, p.y);
            }
            Self::Scroll { id, dx, dy } => {
                let p = cx.pointer_target(id.clone()).map_err(|e| e.to_string())?;
                if !cx.scroll(p.x, p.y, *dx, *dy) {
                    return Err(format!("unhandled scroll on {id}"));
                }
            }
            Self::Drag {
                id,
                dx,
                dy,
                steps,
                touch,
            } => input::drag(cx, id, *dx, *dy, *steps, *touch)?,
            Self::Touch { id } => cx.touch_on(id.clone()).map_err(|e| e.to_string())?,
            Self::Expect {
                role,
                label,
                within,
                value,
                focused,
                disabled,
                visible,
            } => {
                let tree = cx.inspect().map_err(|e| e.to_string())?;
                let c = tree
                    .find(*role, label, within.as_deref())
                    .map_err(|e| e.to_string())?;
                if value.is_some() && *value != c.value {
                    return Err(format!("{role:?} {label:?} value mismatch"));
                }
                for (name, want, actual) in [
                    ("focused", focused, c.focused),
                    ("disabled", disabled, c.disabled),
                    ("visible", visible, c.visible),
                ] {
                    if want.is_some_and(|v| v != actual) {
                        return Err(format!("{role:?} {label:?} {name}={actual}"));
                    }
                }
            }
            Self::ExpectSize {
                id,
                min_width,
                min_height,
            } => {
                let r = cx.unique_bounds(id.clone()).map_err(|e| e.to_string())?;
                if !r.size.is_finite()
                    || r.size.x < *min_width as f32
                    || r.size.y < *min_height as f32
                {
                    return Err(format!(
                        "id={id} measured {}x{}, expected at least {min_width}x{min_height}",
                        r.size.x, r.size.y
                    ));
                }
            }
            Self::ExpectAbsent { id } => {
                let tree = cx.inspect().map_err(|e| e.to_string())?;
                if tree.frame.bounds(id.clone()).is_some()
                    || tree.controls.iter().any(|c| c.embedded && c.id == *id)
                {
                    return Err(format!("id={id} still present"));
                }
            }
            Self::ExpectBlocked { id } => {
                let tree = cx.inspect().map_err(|e| e.to_string())?;
                let mut hits = tree.controls.iter().filter(|c| c.id == *id);
                if !hits.next().is_some_and(|c| c.blocker.is_some()) || hits.next().is_some() {
                    return Err(format!("expected one occluded control {id}"));
                }
            }
            Self::ExpectState { key, value, within } => {
                frame(cx)?;
                let mut docs = cx.window.op_views().filter(|v| {
                    within
                        .as_deref()
                        .is_none_or(|host| v.read(&cx.app).host_id() == host)
                });
                let v = docs.next().ok_or("no mounted document")?;
                if docs.next().is_some() {
                    return Err("ambiguous document host".into());
                }
                let actual = v.read(&cx.app).runtime().state.app_get(key).map(|v| v.0);
                let numeric = value
                    .as_f64()
                    .zip(actual.as_ref().and_then(Value::as_f64))
                    .is_some_and(|(x, y)| x == y);
                if !numeric && actual.as_ref() != Some(value) {
                    return Err(format!("document state {key:?} mismatch"));
                }
            }
            Self::ExpectCaret { visible } => {
                if cx.window.caret_visible() != *visible {
                    return Err("caret phase mismatch".into());
                }
            }
            Self::ExpectPreedit { text } => {
                if cx.window.ime_preedit().unwrap_or_default() != text {
                    return Err("preedit mismatch".into());
                }
            }
        }
        Ok(None)
    }
}

/// Redacted-by-default semantic report. Labels may still contain application data.
pub fn inspect(cx: &mut TestAppContext) -> Result<Value, String> {
    let tree = cx.inspect().map_err(|e| e.to_string())?;
    let mut ids: Vec<_> = tree
        .frame
        .element_bounds
        .keys()
        .map(|i| i.stable_key())
        .collect();
    ids.sort();
    let controls:Vec<_>=tree.controls.iter().filter(|c|c.role!=Role::Label).map(|c|json!({
        "key":c.key.to_string(),"id":c.id,"within":c.ancestors,"role":c.role,"label":c.label,"visible":c.visible,
        "clickable":c.clickable,"blocked_by":c.blocker,"embedded":c.embedded,"focused":c.focused,
        "disabled":c.disabled,"hit_path":c.hit_path,
        "bounds":[c.bounds.origin.x,c.bounds.origin.y,c.bounds.size.x,c.bounds.size.y]
    })).collect();
    Ok(
        json!({"ids":ids,"controls":controls,"pending":cx.window.pending_work(),"time_ms":cx.window.virtual_time_ms()}),
    )
}

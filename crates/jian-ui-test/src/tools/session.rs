//! Shared in-process driver for the CLI, MCP and native test hosts.
use super::editor::Editor;
use crate::{fixtures::Fixtures, inspect, Locator, Scenario, Step};
use jian_gallery::{Gallery2App, GalleryTab};
use jian_kit::Theme;
use jian_render::JianTextEngine;
use jian_ui::{OpDslView, TestAppContext};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct Session {
    pub cx: TestAppContext,
    pub(super) agent: super::agent::Surface,
    recorded: Vec<Step>,
}
impl Session {
    pub fn new(
        name: &str,
        document: Option<&str>,
        fixtures: &Fixtures,
        theme: Theme,
        fonts: &[Vec<u8>],
        title: &str,
    ) -> Result<Self, String> {
        let mut cx = TestAppContext::new(1180., 820.);
        cx.window.use_virtual_time();
        cx.window.set_incremental_layout(true);
        if !fonts.is_empty() {
            let engine = JianTextEngine::bundled_with_registered_fallback();
            for f in fonts {
                engine.register_font_bytes(f.clone());
            }
            cx.window.set_text_engine(Arc::new(engine));
        }
        if let Some(src) = document {
            let mut v = OpDslView::from_source(src).map_err(|e| e.to_string())?;
            fixtures.install(v.runtime_mut());
            let e = cx.new_entity(|_| v);
            cx.mount_root_view(&e);
        } else {
            match name {
                "gallery" | "forms" | "workspace" => {
                    let root = cx.new_entity(|ctx| Gallery2App::new(ctx).expect("gallery fixture"));
                    cx.update_entity(&root, |g, ctx| {
                        g.set_theme_mode(theme.mode, ctx);
                        g.set_density(theme.density, ctx);
                        if name == "forms" {
                            g.set_tab(GalleryTab::Forms, ctx);
                        }
                        if name == "workspace" {
                            g.set_tab(GalleryTab::Workspace, ctx);
                        }
                        if !title.is_empty() {
                            ctx.update_entity(&g.forms.input, |field, c| {
                                field.set_value(title);
                                c.notify()
                            });
                        }
                        ctx.update_entity(&g.op_view, |v, _| {
                            fixtures.install(v.runtime_mut());
                        });
                    });
                    cx.mount_root_view(&root);
                }
                "editor" => {
                    let root = cx.new_entity(|ctx| {
                        Editor::new(ctx, theme, if title.is_empty() { "Layer 1" } else { title })
                    });
                    cx.mount_root_view(&root);
                }
                "island" => {
                    let root = cx.new_entity(|_| jian_gallery::island::Island::default());
                    cx.mount_root_view(&root);
                }
                _ => return Err(format!("unknown application {name}")),
            }
        }
        Ok(Self::from_context(cx))
    }
    /// Mount an arbitrary real view in a custom dev executable.
    pub fn from_context(mut cx: TestAppContext) -> Self {
        cx.window.use_virtual_time();
        Self {
            cx,
            agent: Default::default(),
            recorded: vec![],
        }
    }

    pub fn inspect(&mut self) -> Result<Value, String> {
        inspect(&mut self.cx)
    }

    /// Diagnostics describe geometry and semantics, never raw field contents.
    pub fn audit(&mut self) -> Result<Value, String> {
        let tree = self.cx.inspect().map_err(|e| e.to_string())?;
        let mut issues = vec![];
        for c in &tree.controls {
            if !c.clickable || c.disabled {
                continue;
            }
            let mut add = |code: &str, fix: &str| {
                issues.push(json!({"id":c.id,"key":c.key.to_string(),"code":code,"hint":fix}))
            };
            if c.blocker.is_some() {
                add(
                    "blocked",
                    "Dismiss the foreground layer or address it first",
                );
            } else if !c.visible {
                add("outside", "Scroll into view or reflow the parent layout");
            }
            if c.bounds.size.min_element() < 44. {
                add(
                    "small_touch_target",
                    "Check Touch density or increase the control minimum size",
                );
            }
            if c.label.as_deref().is_none_or(str::is_empty) {
                add("missing_label", "Add an accessible label");
            }
        }
        Ok(json!({"issues":issues,"controls":tree.controls.len()}))
    }

    /// Read-only ASP view of each mounted document. Never executes ASP state writes.
    pub fn asp(&mut self) -> Result<Value, String> {
        use jian_asp::{
            protocol::{InspectKind, Verb},
            session::Permission,
        };
        self.cx.render_frame().map_err(|e| e.to_string())?;
        let docs = self.cx.window.op_views().cloned().collect::<Vec<_>>();
        let mut results = vec![];
        for v in docs {
            let mut observer =
                jian_asp::session::Session::new(Permission::Observe, "jian-ui-test", "1");
            let (name, result) = v.update(&mut self.cx.app, |view, _| {
                let (result, _) = jian_asp::verb_impls::dispatch(
                    &Verb::Inspect {
                        selector: None,
                        what: InspectKind::AxTree,
                    },
                    view.runtime_mut(),
                    &mut observer,
                );
                (view.host_id(), result)
            });
            results.push(json!({"host":name,"inspection":result}));
        }
        Ok(json!({"documents":results}))
    }

    /// Replay and optionally turn successful interactions into regression assertions.
    pub fn run(
        &mut self,
        plan: &mut Scenario,
        repair: bool,
        record: bool,
    ) -> Result<Value, String> {
        self.agent.invalidate();
        if !record {
            return serde_json::to_value(plan.replay(&mut self.cx, repair))
                .map_err(|e| e.to_string());
        }
        let mut report = None;
        let mut repaired = vec![];
        let total = plan.steps.len();
        for (i, step) in plan.steps.iter_mut().enumerate() {
            let before = self.cx.inspect().map_err(|e| e.to_string())?;
            if let Step::Click { id, fallback } = step {
                if let Some(c) = before
                    .controls
                    .iter()
                    .find(|c| c.id == *id && c.label.is_some())
                {
                    let label = c.label.clone().unwrap();
                    let within = c.ancestors.last().cloned();
                    if fallback.is_none() && before.find(c.role, &label, within.as_deref()).is_ok()
                    {
                        *fallback = Some(Locator {
                            role: c.role,
                            label,
                            within,
                        });
                    }
                }
            }
            let mut single = Scenario {
                steps: vec![step.clone()],
            };
            let mut r = single.replay(&mut self.cx, repair);
            r.total_steps = total;
            r.passed_steps += i;
            if let Some(f) = &mut r.failure {
                f.step = i + 1;
            }
            if !r.repaired.is_empty() {
                repaired.push(i + 1);
            }
            r.repaired.clone_from(&repaired);
            let ok = r.ok;
            report = Some(r);
            if !ok {
                break;
            }
            *step = single.steps.pop().unwrap();
            self.recorded.push(step.clone());
            if matches!(
                step,
                Step::Expect { .. }
                    | Step::ExpectSize { .. }
                    | Step::ExpectAbsent { .. }
                    | Step::ExpectState { .. }
            ) {
                continue;
            }
            let after = self.cx.inspect().map_err(|e| e.to_string())?;
            for c in &after.controls {
                let Some(label) = &c.label else { continue };
                if matches!(c.role, accesskit::Role::Label | accesskit::Role::TextRun) {
                    continue;
                }
                let old = before.controls.iter().find(|b| b.key == c.key);
                if old.is_some_and(|b| {
                    b.value == c.value
                        && b.focused == c.focused
                        && b.disabled == c.disabled
                        && b.visible == c.visible
                }) {
                    continue;
                }
                let within = c.ancestors.last().cloned();
                if after.find(c.role, label, within.as_deref()).is_err() {
                    continue;
                }
                self.recorded.push(Step::Expect {
                    role: c.role,
                    label: label.clone(),
                    within,
                    value: c.value.clone(),
                    focused: Some(c.focused),
                    disabled: Some(c.disabled),
                    visible: Some(c.visible),
                });
            }
        }
        serde_json::to_value(report.ok_or("empty plan")?).map_err(|e| e.to_string())
    }
    pub fn recording(&self) -> Value {
        json!({"steps":self.recorded})
    }
}

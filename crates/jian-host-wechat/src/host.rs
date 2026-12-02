//! High-level WeChat Mini Program host runtime wrapping `jian_core::Runtime`
//! and translating scene commands + IME/service state into Canvas 2D JSON.

use crate::error::WeChatHostError;
use crate::measure::WeChatMeasureBackend;
use crate::protocol::{
    GradientStopWire, PathStep, WeChatDrawCmd, WeChatFramePayload, WeChatImeOverlay,
    WeChatTextSpan, WeChatViewport,
};
use crate::services::WeChatServiceBridge;
use base64::Engine as _;
use jian_core::geometry::{point, Point};
use jian_core::gesture::pointer::{PointerPhase, ScrollMode, WheelEvent};
use jian_core::gesture::PointerEvent;
use jian_core::render::{
    byte_to_utf16_offset, utf16_to_byte_offset, DrawOp, ImageSource, PathCommand,
    ScenePaintCommand, TextAlign,
};
use jian_core::runtime::EditableInputKind;
use jian_core::runtime::{ImeSnapshot, Runtime};
use jian_ops_schema::document::PenDocument;
use std::rc::Rc;

/// Stateful Jian runtime host tailored for WeChat Mini Program `<canvas type="2d">`.
pub struct WeChatRuntimeHost {
    runtime: Runtime,
    bridge: WeChatServiceBridge,
    measure: Rc<WeChatMeasureBackend>,
    viewport: WeChatViewport,
    dark_mode: bool,
    _deferred_bindings: Vec<jian_core::binding::BindingEffect>,
    pub(crate) last_output: Vec<u8>,
    pub(crate) last_error: Vec<u8>,
}

impl WeChatRuntimeHost {
    /// Construct a new host initialized to logical `(width, height)` and `dpr`.
    pub fn new(width: f32, height: f32, dpr: f32) -> Self {
        let viewport = WeChatViewport {
            width: sanitize_positive(width, 375.0),
            height: sanitize_positive(height, 667.0),
            dpr: sanitize_positive(dpr, 2.0),
            ..Default::default()
        };
        let bridge = WeChatServiceBridge::new();
        let measure = Rc::new(WeChatMeasureBackend::new());
        let mut runtime = Runtime::new();
        Self::install_host_backends(&mut runtime, &bridge, &measure, viewport);
        Self {
            runtime,
            bridge,
            measure,
            viewport,
            dark_mode: false,
            _deferred_bindings: Vec::new(),
            last_output: Vec::new(),
            last_error: Vec::new(),
        }
    }

    /// Construct a host with a custom Rust measurement callback (for tests).
    pub fn with_measure(
        width: f32,
        height: f32,
        dpr: f32,
        measure: Rc<WeChatMeasureBackend>,
    ) -> Self {
        let mut host = Self::new(width, height, dpr);
        host.measure = Rc::clone(&measure);
        host.runtime
            .layout
            .set_backend(Rc::clone(&measure) as Rc<dyn jian_core::layout::measure::MeasureBackend>);
        host
    }

    fn install_host_backends(
        runtime: &mut Runtime,
        bridge: &WeChatServiceBridge,
        measure: &Rc<WeChatMeasureBackend>,
        viewport: WeChatViewport,
    ) {
        runtime
            .layout
            .set_backend(Rc::clone(measure) as Rc<dyn jian_core::layout::measure::MeasureBackend>);
        runtime.network = Rc::new(bridge.clone());
        runtime.storage = Rc::new(bridge.clone());
        runtime.nav = Rc::new(bridge.clone());
        runtime.feedback = Rc::new(bridge.clone());
        runtime.async_feedback = Rc::new(bridge.clone());
        runtime.clipboard = Rc::new(bridge.clone());
        runtime.platform = Rc::new(bridge.clone());
        runtime.image_resolver = Rc::new(bridge.clone());
        runtime.enable_standalone_motion();
        runtime.set_standalone_presentation_size((viewport.width, viewport.height));
        runtime
            .state
            .set_viewport(viewport.width, viewport.height, viewport.dpr);
        runtime.state.set_viewport_occlusion(
            viewport.safe_top,
            viewport.safe_right,
            viewport.safe_bottom,
            viewport.safe_left,
            0.0,
        );
    }

    /// Load a `.op` JSON document, install WeChat services/layout, and prepare first paint.
    pub fn load_op_json(&mut self, src: &str) -> Result<(), WeChatHostError> {
        let loaded = jian_ops_schema::load_str(src).map_err(jian_core::error::CoreError::from)?;
        self.load_document(loaded.value)?;
        Ok(())
    }

    /// Load an already-parsed [`PenDocument`].
    pub fn load_document(&mut self, doc: PenDocument) -> Result<(), WeChatHostError> {
        let mut runtime = Runtime::new_from_document_with_viewport(
            doc,
            (self.viewport.width, self.viewport.height),
        )?;
        Self::install_host_backends(&mut runtime, &self.bridge, &self.measure, self.viewport);
        runtime.build_layout((self.viewport.width, self.viewport.height))?;
        let deferred = runtime.drain_deferred_bindings();
        runtime.rebuild_spatial();
        runtime.mark_dirty();
        self._deferred_bindings = deferred;
        self.runtime = runtime;
        Ok(())
    }

    /// Update viewport geometry and safe-area insets.
    pub fn set_viewport(&mut self, viewport: WeChatViewport) -> Result<(), WeChatHostError> {
        self.viewport = WeChatViewport {
            width: sanitize_positive(viewport.width, self.viewport.width),
            height: sanitize_positive(viewport.height, self.viewport.height),
            dpr: sanitize_positive(viewport.dpr, self.viewport.dpr),
            safe_top: sanitize_non_negative(viewport.safe_top),
            safe_bottom: sanitize_non_negative(viewport.safe_bottom),
            safe_left: sanitize_non_negative(viewport.safe_left),
            safe_right: sanitize_non_negative(viewport.safe_right),
        };
        self.runtime
            .set_viewport_size((self.viewport.width, self.viewport.height));
        self.runtime
            .set_standalone_presentation_size((self.viewport.width, self.viewport.height));
        self.runtime.state.set_viewport(
            self.viewport.width,
            self.viewport.height,
            self.viewport.dpr,
        );
        self.runtime.state.set_viewport_occlusion(
            self.viewport.safe_top,
            self.viewport.safe_right,
            self.viewport.safe_bottom,
            self.viewport.safe_left,
            0.0,
        );
        if self.runtime.document.is_some() {
            self.runtime
                .build_layout((self.viewport.width, self.viewport.height))?;
            self.runtime.rebuild_spatial();
        }
        self.runtime.mark_dirty();
        Ok(())
    }

    /// Toggle dark mode theme preference and mark frame dirty.
    pub fn set_dark_mode(&mut self, dark: bool) {
        if self.dark_mode != dark {
            self.dark_mode = dark;
            self.runtime.mark_dirty();
        }
    }

    /// Dispatch a touch/pointer event (`0 = Down, 1 = Move, 2 = Up, 3 = Cancel, 4 = Hover`).
    pub fn dispatch_pointer(
        &mut self,
        kind: u32,
        pointer_id: u32,
        x: f32,
        y: f32,
        now_ms: u64,
    ) -> Result<bool, WeChatHostError> {
        let phase = match kind {
            0 => PointerPhase::Down,
            1 => PointerPhase::Move,
            2 => PointerPhase::Up,
            3 => PointerPhase::Cancel,
            4 => PointerPhase::Hover,
            other => return Err(WeChatHostError::InvalidPointerPhase(other)),
        };
        let events = self.runtime.dispatch_pointer(PointerEvent::simple_at(
            pointer_id,
            phase,
            point(x, y),
            now_ms,
        ));
        if !events.is_empty() || matches!(phase, PointerPhase::Down | PointerPhase::Up) {
            self.runtime.mark_dirty();
        }
        Ok(!events.is_empty())
    }

    /// Dispatch a scroll gesture / wheel delta onto the scene.
    pub fn dispatch_scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32, now_ms: u64) -> bool {
        let events = self.runtime.dispatch_wheel(WheelEvent {
            position: point(x, y),
            delta: point(dx, dy),
            delta_z: 0.0,
            mode: ScrollMode::Pixel,
            modifiers: Default::default(),
            t_ms: now_ms,
        });
        if !events.is_empty() {
            self.runtime.mark_dirty();
        }
        !events.is_empty()
    }

    /// Apply full-value updates from WeChat's native `<input bindinput>` / `<textarea bindinput>`.
    pub fn dispatch_ime_input(
        &mut self,
        value: &str,
        cursor_utf16: i32,
        _is_composing: bool,
    ) -> bool {
        let Some(snap) = self.runtime.focused_editable_snapshot() else {
            return false;
        };
        if snap.text != value {
            let req_id = self.runtime.begin_ime_handshake(ImeSnapshot {
                field_key: (snap.page_id.clone(), snap.field_id.clone()),
                region: (0, snap.text.len()),
                text: snap.text.clone(),
                durable_text: snap.text,
            });
            let _ = self.runtime.confirm_ime_commit(req_id, value);
        }
        if cursor_utf16 >= 0 {
            let byte_pos = utf16_to_byte_offset(value, cursor_utf16 as u32);
            let _ = self.runtime.edit_set_selection(byte_pos, byte_pos);
        }
        self.runtime.mark_dirty();
        true
    }

    /// Confirm/commit IME completion from WeChat `<input bindconfirm>`.
    pub fn dispatch_ime_confirm(&mut self, request_id: u32, text: &str, cancelled: bool) -> bool {
        if request_id > 0 {
            let outcome = if cancelled {
                self.runtime.confirm_ime_cancel(u64::from(request_id))
            } else {
                self.runtime.confirm_ime_commit(u64::from(request_id), text)
            };
            self.runtime.mark_dirty();
            return !matches!(outcome, jian_core::runtime::ImeConfirmOutcome::NoOp);
        }
        if cancelled {
            let ok = self.runtime.edit_cancel();
            if ok {
                self.runtime.mark_dirty();
            }
            return ok;
        }
        let ok = self.dispatch_ime_input(text, -1, false);
        let _ = self.runtime.focus_clear();
        self.runtime.mark_dirty();
        ok
    }

    /// Handle `<input bindblur>` from WeChat Mini Program.
    pub fn dispatch_ime_blur(&mut self) -> bool {
        let had_focus = self.runtime.focused_widget_id().is_some();
        let _ = self.runtime.focus_clear();
        if had_focus {
            self.runtime.mark_dirty();
        }
        had_focus
    }

    /// Resolve a host service request returned by a previous `pump_and_render`.
    pub fn deliver_host_response(&mut self, req_id: u32, ok: bool, payload: &str) -> bool {
        let delivered = self.bridge.deliver_response(req_id, ok, payload);
        if delivered {
            self.runtime.mark_dirty();
        }
        delivered
    }

    /// Advance runtime timers/futures, emit Canvas 2D draw commands when dirty,
    /// drain WeChat host requests, and extract active IME overlay geometry.
    pub fn pump_and_render(&mut self, now_ms: u64) -> WeChatFramePayload {
        let directive = self.runtime.pump(now_ms);
        let mut commands = Vec::new();
        if directive.needs_paint && self.runtime.document.is_some() {
            let scene_cmds = self.runtime.standalone_paint_commands();
            commands = scene_cmds
                .into_iter()
                .filter_map(map_scene_command)
                .collect();
            self.runtime.frame_presented();
        }

        let ime_overlay = self.runtime.focused_editable_snapshot().map(|snap| {
            let cursor_utf16 = byte_to_utf16_offset(&snap.text, snap.selection.focus);
            WeChatImeOverlay {
                visible: true,
                node_id: snap.field_id,
                x: snap.bounds.origin.x,
                y: snap.bounds.origin.y,
                width: snap.bounds.size.width,
                height: snap.bounds.size.height,
                value: snap.text,
                multiline: snap.multiline,
                password: snap.input_kind == EditableInputKind::Secure,
                numeric: snap.input_kind == EditableInputKind::Number,
                font_size: snap.font_size,
                cursor_utf16,
                return_key_hint: snap.return_key_hint,
            }
        });

        let host_requests = self.bridge.take_outbox();
        let warnings = self.runtime.load_warnings().to_vec();
        let clear_color = if self.dark_mode {
            0x1118_27ff
        } else {
            0xffff_ffff
        };

        WeChatFramePayload {
            needs_paint: directive.needs_paint,
            next_wake_ms: directive.next_wake_ms,
            clear_color,
            viewport: self.viewport,
            commands,
            ime_overlay,
            host_requests,
            warnings,
        }
    }

    /// Return current reactive `$state` + viewport snapshot as a JSON value.
    pub fn state_snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "app": self.runtime.state.app_snapshot(),
            "vars": self.runtime.state.vars_snapshot(),
            "focused": self.runtime.focused_widget_id(),
            "viewport": self.viewport,
        })
    }
}

fn sanitize_positive(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        0.0
    }
}

fn map_align(align: TextAlign) -> String {
    match align {
        TextAlign::Start => "start",
        TextAlign::Center => "center",
        TextAlign::End => "end",
    }
    .to_owned()
}

fn map_path_command(cmd: &PathCommand) -> PathStep {
    match *cmd {
        PathCommand::MoveTo(Point { x, y, .. }) => PathStep::M { x, y },
        PathCommand::LineTo(Point { x, y, .. }) => PathStep::L { x, y },
        PathCommand::QuadTo(Point { x: cx, y: cy, .. }, Point { x, y, .. }) => {
            PathStep::Q { cx, cy, x, y }
        }
        PathCommand::CubicTo(
            Point { x: c1x, y: c1y, .. },
            Point { x: c2x, y: c2y, .. },
            Point { x, y, .. },
        ) => PathStep::C {
            c1x,
            c1y,
            c2x,
            c2y,
            x,
            y,
        },
        PathCommand::Close => PathStep::Z,
    }
}

fn map_image_source(source: &ImageSource) -> (String, String, String) {
    let cache_key = source.cache_key().into_owned();
    match source {
        ImageSource::DataUrl(url) => (cache_key, "dataUrl".to_owned(), url.clone()),
        ImageSource::Url(url) => (cache_key, "url".to_owned(), url.clone()),
        ImageSource::Bytes(bytes) | ImageSource::KeyedBytes { bytes, .. } => {
            let mime = detect_image_mime(bytes);
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes.as_slice());
            (
                cache_key,
                "dataUrl".to_owned(),
                format!("data:{mime};base64,{b64}"),
            )
        }
    }
}

fn detect_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else if bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") {
        "image/svg+xml"
    } else {
        "image/png"
    }
}

fn map_scene_command(cmd: ScenePaintCommand) -> Option<WeChatDrawCmd> {
    match cmd {
        ScenePaintCommand::PushClip(r) => Some(WeChatDrawCmd::PushClip {
            x: r.origin.x,
            y: r.origin.y,
            w: r.size.width,
            h: r.size.height,
        }),
        ScenePaintCommand::PushTransform(m) => Some(WeChatDrawCmd::PushTransform {
            m: [m.m11, m.m12, m.m21, m.m22, m.m31, m.m32],
        }),
        ScenePaintCommand::Pop => Some(WeChatDrawCmd::Pop),
        ScenePaintCommand::PushLayer(r) => Some(WeChatDrawCmd::PushLayer {
            x: r.origin.x,
            y: r.origin.y,
            w: r.size.width,
            h: r.size.height,
        }),
        ScenePaintCommand::PushOpacity(alpha) => Some(WeChatDrawCmd::PushOpacity { alpha }),
        ScenePaintCommand::PopLayer => Some(WeChatDrawCmd::PopLayer),
        ScenePaintCommand::ApplyBlur(sigma) => Some(WeChatDrawCmd::ApplyBlur { sigma }),
        ScenePaintCommand::ApplyShadow(s) => Some(WeChatDrawCmd::ApplyShadow {
            color: s.color.into(),
            dx: s.dx,
            dy: s.dy,
            blur: s.blur,
            spread: s.spread,
        }),
        ScenePaintCommand::RichText { run, plan } => Some(WeChatDrawCmd::RichText {
            x: run.origin.x,
            y: run.origin.y,
            max_width: run.max_width,
            align: map_align(run.align),
            line_height: run.line_height,
            spans: plan
                .spans
                .into_iter()
                .map(|s| WeChatTextSpan {
                    content: s.content,
                    font_family: s.font_family,
                    font_size: s.font_size,
                    font_weight: s.font_weight,
                    italic: s.italic,
                    letter_spacing: s.letter_spacing,
                    color: s.color.into(),
                })
                .collect(),
        }),
        ScenePaintCommand::Draw(op) => map_draw_op(op),
    }
}

fn map_draw_op(op: DrawOp) -> Option<WeChatDrawCmd> {
    Some(match op {
        DrawOp::Rect { rect, paint } => WeChatDrawCmd::Rect {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            fill: paint.fill.map(Into::into),
            stroke: paint.stroke.as_ref().map(Into::into),
            opacity: paint.opacity,
        },
        DrawOp::RoundedRect { rect, radii, paint } => WeChatDrawCmd::RoundedRect {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            radii: radii.into(),
            fill: paint.fill.map(Into::into),
            stroke: paint.stroke.as_ref().map(Into::into),
            opacity: paint.opacity,
        },
        DrawOp::Path { commands, paint } => WeChatDrawCmd::Path {
            steps: commands.iter().map(map_path_command).collect(),
            fill: paint.fill.map(Into::into),
            stroke: paint.stroke.as_ref().map(Into::into),
            opacity: paint.opacity,
        },
        DrawOp::Image {
            source,
            dst,
            opacity,
        } => {
            let (cache_key, kind, src) = map_image_source(&source);
            WeChatDrawCmd::Image {
                cache_key,
                kind,
                src,
                x: dst.origin.x,
                y: dst.origin.y,
                w: dst.size.width,
                h: dst.size.height,
                opacity,
            }
        }
        DrawOp::Text(run) => WeChatDrawCmd::Text {
            content: run.content,
            font_family: run.font_family,
            font_size: run.font_size,
            font_weight: run.font_weight,
            color: run.color.into(),
            x: run.origin.x,
            y: run.origin.y,
            max_width: run.max_width,
            align: map_align(run.align),
            line_height: run.line_height,
        },
        DrawOp::LinearGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => WeChatDrawCmd::LinearGradientRect {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            radii: radii.into(),
            angle_deg: gradient.angle_deg,
            stops: gradient
                .stops
                .into_iter()
                .map(|s| GradientStopWire {
                    offset: s.offset,
                    color: s.color.into(),
                })
                .collect(),
            opacity: gradient.opacity,
            stroke: stroke.as_ref().map(Into::into),
        },
        DrawOp::RadialGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => WeChatDrawCmd::RadialGradientRect {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            radii: radii.into(),
            cx: gradient.cx,
            cy: gradient.cy,
            radius: gradient.radius,
            stops: gradient
                .stops
                .into_iter()
                .map(|s| GradientStopWire {
                    offset: s.offset,
                    color: s.color.into(),
                })
                .collect(),
            opacity: gradient.opacity,
            stroke: stroke.as_ref().map(Into::into),
        },
        DrawOp::MeshGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => WeChatDrawCmd::MeshGradientRect {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            radii: radii.into(),
            rows: gradient.rows,
            cols: gradient.cols,
            colors: gradient.colors.into_iter().map(Into::into).collect(),
            opacity: gradient.opacity,
            stroke: stroke.as_ref().map(Into::into),
        },
        DrawOp::ShaderRect {
            rect,
            radii,
            shader,
            stroke,
        } => WeChatDrawCmd::ShaderRect {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            radii: radii.into(),
            fallback: shader.fallback.into(),
            opacity: shader.opacity,
            stroke: stroke.as_ref().map(Into::into),
        },
        DrawOp::ShadowedRect {
            rect,
            radii,
            shadow,
        } => WeChatDrawCmd::ShadowedRect {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            radii: radii.into(),
            color: shadow.color.into(),
            dx: shadow.dx,
            dy: shadow.dy,
            blur: shadow.blur,
            spread: shadow.spread,
        },
        DrawOp::Icon {
            rect,
            name,
            family,
            color,
        } => WeChatDrawCmd::Icon {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.width,
            h: rect.size.height,
            name,
            family,
            color: color.into(),
        },
    })
}

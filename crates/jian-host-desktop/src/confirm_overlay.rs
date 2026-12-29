use jian_core::action::services::FeedbackLevel;
use jian_core::geometry::{point, rect};
use jian_core::render::{DrawOp, Paint, TextAlign, TextRun};
use jian_core::scene::Color;
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::OnceLock;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

#[derive(Clone, Default)]
pub struct ConfirmOverlay(Rc<RefCell<State>>);

#[derive(Default)]
struct State {
    next_id: u64,
    revision: u64,
    active: Option<Dialog>,
    toast: Option<Toast>,
    alert: Option<AlertDialog>,
}

impl State {
    fn mark_changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

struct Dialog {
    id: u64,
    title: String,
    message: String,
    result: Option<bool>,
    waker: Option<Waker>,
}

struct Toast {
    message: String,
    level: FeedbackLevel,
    expires_at_ms: u64,
}

struct AlertDialog {
    title: String,
    message: String,
}

pub struct ConfirmFuture {
    overlay: ConfirmOverlay,
    id: u64,
}

#[derive(Clone)]
pub struct DismissHandle {
    overlay: ConfirmOverlay,
    id: u64,
}

pub fn desktop_now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

impl ConfirmOverlay {
    pub fn present(
        &self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> (ConfirmFuture, DismissHandle) {
        self.dismiss_active();
        let mut state = self.0.borrow_mut();
        state.next_id = state.next_id.wrapping_add(1).max(1);
        let id = state.next_id;
        state.active = Some(Dialog {
            id,
            title: title.into(),
            message: message.into(),
            result: None,
            waker: None,
        });
        state.mark_changed();
        (
            ConfirmFuture {
                overlay: self.clone(),
                id,
            },
            DismissHandle {
                overlay: self.clone(),
                id,
            },
        )
    }

    pub fn is_active(&self) -> bool {
        self.0.borrow().active.is_some()
    }

    /// Monotonic revision of visible overlay state. Hosts compare this value
    /// after each event-loop turn and request a repaint when it changes.
    pub fn revision(&self) -> u64 {
        self.0.borrow().revision
    }

    pub fn confirm(&self) {
        self.resolve_active(true);
    }

    pub fn cancel(&self) {
        self.resolve_active(false);
    }

    pub fn handle_key(&self, key: &str) -> bool {
        if matches!(key, "Enter" | "Escape") && self.is_alert_active() {
            self.dismiss_alert();
            return true;
        }
        match key {
            "Enter" => {
                self.confirm();
                self.is_active()
            }
            "Escape" => {
                self.cancel();
                self.is_active()
            }
            _ => false,
        }
    }

    pub fn handle_click(&self, x: f32, y: f32, width: f32, height: f32) -> bool {
        if self.is_alert_active() {
            self.dismiss_alert();
            return true;
        }
        if !self.is_active() {
            return false;
        }
        let panel_w = width.clamp(280.0, 480.0);
        let panel_h = 220.0;
        let left = (width - panel_w) / 2.0;
        let top = (height - panel_h) / 2.0;
        if y >= top + panel_h - 56.0 && y <= top + panel_h - 22.0 {
            if x >= left + panel_w - 104.0 && x <= left + panel_w - 24.0 {
                self.confirm();
                return true;
            }
            if x >= left + panel_w - 196.0 && x <= left + panel_w - 120.0 {
                self.cancel();
                return true;
            }
        }
        true
    }

    /// Remove a pending confirmation without resolving it. Used when the
    /// host reloads or closes the window so late UI input cannot run a
    /// callback against a stale page.
    pub fn cancel_active(&self) {
        let mut state = self.0.borrow_mut();
        if state.active.take().is_some() {
            state.mark_changed();
        }
    }

    pub fn show_toast(&self, message: impl Into<String>, level: FeedbackLevel, duration_ms: u32) {
        self.show_toast_at(message, level, duration_ms, desktop_now_ms());
    }

    pub fn show_toast_at(
        &self,
        message: impl Into<String>,
        level: FeedbackLevel,
        duration_ms: u32,
        now_ms: u64,
    ) {
        let expires_at_ms = now_ms.saturating_add(u64::from(duration_ms.max(1)));
        let mut state = self.0.borrow_mut();
        state.toast = Some(Toast {
            message: message.into(),
            level,
            expires_at_ms,
        });
        state.mark_changed();
    }

    pub fn toast_deadline_ms(&self) -> Option<u64> {
        self.0
            .borrow()
            .toast
            .as_ref()
            .map(|toast| toast.expires_at_ms)
    }

    pub fn tick_toast(&self) -> bool {
        self.tick_toast_at(desktop_now_ms())
    }

    pub fn tick_toast_at(&self, now_ms: u64) -> bool {
        let mut state = self.0.borrow_mut();
        let expired = state
            .toast
            .as_ref()
            .is_some_and(|toast| now_ms >= toast.expires_at_ms);
        if expired && state.toast.take().is_some() {
            state.mark_changed();
            true
        } else {
            expired
        }
    }

    pub fn toast_ops(&self, width: f32, height: f32) -> Vec<DrawOp> {
        self.toast_ops_at(width, height, desktop_now_ms())
    }

    pub fn toast_ops_at(&self, width: f32, _height: f32, now_ms: u64) -> Vec<DrawOp> {
        let state = self.0.borrow();
        let Some(toast) = state.toast.as_ref() else {
            return Vec::new();
        };
        if now_ms >= toast.expires_at_ms {
            return Vec::new();
        }
        let strip_w = width.clamp(160.0, 360.0);
        let x = (width - strip_w) / 2.0;
        let y = 16.0;
        let accent = match toast.level {
            FeedbackLevel::Success => Color::rgb(0x22, 0xc5, 0x5e),
            FeedbackLevel::Warning => Color::rgb(0xf5, 0x9e, 0x0b),
            FeedbackLevel::Error => Color::rgb(0xef, 0x44, 0x44),
            FeedbackLevel::Info => Color::rgb(0x3b, 0x82, 0xf6),
        };
        vec![
            DrawOp::Rect {
                rect: rect(x, y, strip_w, 40.0),
                paint: Paint::solid(Color::rgba(0x18, 0x18, 0x1b, 0xf2)),
            },
            DrawOp::Rect {
                rect: rect(x, y, 4.0, 40.0),
                paint: Paint::solid(accent),
            },
            DrawOp::Text(TextRun {
                content: toast.message.clone(),
                font_family: "system-ui".into(),
                font_size: 13.0,
                font_weight: 500,
                color: Color::rgb(0xff, 0xff, 0xff),
                origin: point(x + 16.0, y + 12.0),
                max_width: strip_w - 28.0,
                align: TextAlign::Start,
                line_height: 1.2,
            }),
        ]
    }

    pub fn show_alert(&self, title: impl Into<String>, message: impl Into<String>) {
        let mut state = self.0.borrow_mut();
        state.alert = Some(AlertDialog {
            title: title.into(),
            message: message.into(),
        });
        state.mark_changed();
    }

    pub fn is_alert_active(&self) -> bool {
        self.0.borrow().alert.is_some()
    }

    pub fn dismiss_alert(&self) {
        let mut state = self.0.borrow_mut();
        if state.alert.take().is_some() {
            state.mark_changed();
        }
    }

    fn resolve_active(&self, value: bool) {
        let mut state = self.0.borrow_mut();
        if let Some(dialog) = state.active.as_mut() {
            if dialog.result.is_some() {
                return;
            }
            dialog.result = Some(value);
            if let Some(waker) = dialog.waker.take() {
                waker.wake();
            }
        }
    }

    fn dismiss(&self, id: u64) {
        let mut state = self.0.borrow_mut();
        if state.active.as_ref().is_some_and(|dialog| dialog.id == id) {
            if let Some(mut dialog) = state.active.take() {
                dialog.result = Some(false);
                state.mark_changed();
                if let Some(waker) = dialog.waker.take() {
                    waker.wake();
                }
            }
        }
    }

    fn dismiss_active(&self) {
        let id = self.0.borrow().active.as_ref().map(|dialog| dialog.id);
        if let Some(id) = id {
            self.dismiss(id);
        }
    }

    fn panel_ops(
        title: &str,
        message: &str,
        width: f32,
        height: f32,
        confirm_label: &str,
    ) -> Vec<DrawOp> {
        let panel_w = width.clamp(280.0, 480.0);
        let panel_h = 220.0;
        let x = (width - panel_w) / 2.0;
        let y = (height - panel_h) / 2.0;
        let mut ops = vec![
            DrawOp::Rect {
                rect: rect(0.0, 0.0, width, height),
                paint: Paint::solid(Color::rgba(0, 0, 0, 0x88)),
            },
            DrawOp::Rect {
                rect: rect(x, y, panel_w, panel_h),
                paint: Paint::solid(Color::rgb(0x24, 0x24, 0x27)),
            },
            DrawOp::Text(TextRun {
                content: title.to_owned(),
                font_family: "system-ui".into(),
                font_size: 20.0,
                font_weight: 700,
                color: Color::rgb(0xff, 0xff, 0xff),
                origin: point(x + 24.0, y + 24.0),
                max_width: panel_w - 48.0,
                align: TextAlign::Start,
                line_height: 1.2,
            }),
            DrawOp::Text(TextRun {
                content: message.to_owned(),
                font_family: "system-ui".into(),
                font_size: 14.0,
                font_weight: 400,
                color: Color::rgb(0xd4, 0xd4, 0xd8),
                origin: point(x + 24.0, y + 72.0),
                max_width: panel_w - 48.0,
                align: TextAlign::Start,
                line_height: 1.4,
            }),
        ];
        if confirm_label != "OK" {
            // Alert: single closable OK button.
            ops.push(DrawOp::Rect {
                rect: rect(x + panel_w - 104.0, y + panel_h - 56.0, 80.0, 34.0),
                paint: Paint::solid(Color::rgb(0x25, 0x63, 0xeb)),
            });
            ops.push(DrawOp::Text(TextRun {
                content: confirm_label.to_owned(),
                font_family: "system-ui".into(),
                font_size: 14.0,
                font_weight: 600,
                color: Color::rgb(0xff, 0xff, 0xff),
                origin: point(x + panel_w - 104.0, y + panel_h - 48.0),
                max_width: 80.0,
                align: TextAlign::Center,
                line_height: 1.0,
            }));
            return ops;
        }
        ops.push(DrawOp::Rect {
            rect: rect(x + panel_w - 196.0, y + panel_h - 56.0, 76.0, 34.0),
            paint: Paint::solid(Color::rgb(0x3f, 0x3f, 0x46)),
        });
        ops.push(DrawOp::Text(TextRun {
            content: "Cancel".into(),
            font_family: "system-ui".into(),
            font_size: 14.0,
            font_weight: 500,
            color: Color::rgb(0xff, 0xff, 0xff),
            origin: point(x + panel_w - 196.0, y + panel_h - 48.0),
            max_width: 76.0,
            align: TextAlign::Center,
            line_height: 1.0,
        }));
        ops.push(DrawOp::Rect {
            rect: rect(x + panel_w - 104.0, y + panel_h - 56.0, 80.0, 34.0),
            paint: Paint::solid(Color::rgb(0x25, 0x63, 0xeb)),
        });
        ops.push(DrawOp::Text(TextRun {
            content: "OK".into(),
            font_family: "system-ui".into(),
            font_size: 14.0,
            font_weight: 600,
            color: Color::rgb(0xff, 0xff, 0xff),
            origin: point(x + panel_w - 104.0, y + panel_h - 48.0),
            max_width: 80.0,
            align: TextAlign::Center,
            line_height: 1.0,
        }));
        ops
    }

    pub fn draw_ops(&self, width: f32, height: f32) -> Vec<DrawOp> {
        let state = self.0.borrow();
        if let Some(alert) = state.alert.as_ref() {
            return Self::panel_ops(&alert.title, &alert.message, width, height, "Close");
        }
        let Some(dialog) = state.active.as_ref() else {
            return Vec::new();
        };
        Self::panel_ops(&dialog.title, &dialog.message, width, height, "OK")
    }
}

impl DismissHandle {
    pub fn dismiss(&self) {
        self.overlay.dismiss(self.id);
    }
}

impl Drop for ConfirmFuture {
    fn drop(&mut self) {
        self.overlay.dismiss(self.id);
    }
}

impl Future for ConfirmFuture {
    type Output = bool;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
        let mut state = self.overlay.0.borrow_mut();
        if !state
            .active
            .as_ref()
            .is_some_and(|dialog| dialog.id == self.id)
        {
            return Poll::Ready(false);
        }
        let result = state
            .active
            .as_mut()
            .and_then(|dialog| dialog.result.take());
        if let Some(value) = result {
            state.active = None;
            state.mark_changed();
            Poll::Ready(value)
        } else {
            if let Some(dialog) = state.active.as_mut() {
                dialog.waker = Some(cx.waker().clone());
            }
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll};
    #[test]
    fn enter_escape_and_dismiss_resolve_without_native_dialog() {
        let overlay = ConfirmOverlay::default();
        let (mut future, _) = overlay.present("Delete?", "This cannot be undone");
        let waker = futures::task::noop_waker();
        let mut context = Context::from_waker(&waker);
        assert!(matches!(
            Pin::new(&mut future).poll(&mut context),
            Poll::Pending
        ));
        assert!(overlay.handle_key("Enter"));
        assert!(futures::executor::block_on(future));
        let (future, dismiss) = overlay.present("Delete?", "Again");
        dismiss.dismiss();
        assert!(!futures::executor::block_on(future));
        assert!(!overlay.is_active());
        let (future, _) = overlay.present("Drop?", "Compensate");
        drop(future);
        assert!(!overlay.is_active());
    }

    #[test]
    fn revision_tracks_visible_changes_and_noops_are_quiet() {
        let overlay = ConfirmOverlay::default();
        let initial = overlay.revision();
        overlay.cancel_active();
        overlay.dismiss_alert();
        assert!(!overlay.tick_toast_at(10));
        assert!(!overlay.tick_toast());
        assert_eq!(
            overlay.revision(),
            initial,
            "no-op changes must not signal repaint"
        );

        let (mut future, _) = overlay.present("Delete?", "Sure?");
        let presented = overlay.revision();
        assert_ne!(presented, initial);
        let waker = futures::task::noop_waker();
        let mut context = Context::from_waker(&waker);
        assert!(matches!(
            Pin::new(&mut future).poll(&mut context),
            Poll::Pending
        ));
        assert_eq!(
            overlay.revision(),
            presented,
            "polling an unchanged dialog is quiet"
        );
        overlay.confirm();
        assert_eq!(
            overlay.revision(),
            presented,
            "resolving waits for the dialog to close"
        );
        assert!(matches!(
            Pin::new(&mut future).poll(&mut context),
            Poll::Ready(true)
        ));
        let closed = overlay.revision();
        assert_ne!(closed, presented);
        assert!(!overlay.is_active());

        overlay.show_toast_at("Saved", FeedbackLevel::Success, 500, 1000);
        let toasted = overlay.revision();
        assert_ne!(toasted, closed);
        assert!(!overlay.tick_toast_at(1499));
        assert_eq!(overlay.revision(), toasted);
        assert!(overlay.tick_toast_at(1500));
        let expired = overlay.revision();
        assert_ne!(expired, toasted);
        assert!(!overlay.tick_toast_at(1500));
        assert_eq!(
            overlay.revision(),
            expired,
            "expired toast is not re-signalled"
        );

        overlay.show_alert("Title", "Message");
        let alerted = overlay.revision();
        assert_ne!(alerted, expired);
        overlay.dismiss_alert();
        let dismissed = overlay.revision();
        assert_ne!(dismissed, alerted);
        overlay.dismiss_alert();
        assert_eq!(overlay.revision(), dismissed);

        let (future, _) = overlay.present("Reload", "Drop?");
        let reopened = overlay.revision();
        overlay.cancel_active();
        let cancelled = overlay.revision();
        assert_ne!(cancelled, reopened);
        drop(future);
        assert_eq!(
            overlay.revision(),
            cancelled,
            "dropping a cleared future is quiet"
        );
    }

    #[test]
    fn first_choice_wins_before_future_is_polled() {
        let overlay = ConfirmOverlay::default();
        let (future, _) = overlay.present("Choose", "Once");
        overlay.handle_key("Enter");
        overlay.handle_key("Escape");
        overlay.confirm();
        let waker = futures::task::noop_waker();
        let mut context = Context::from_waker(&waker);
        let mut future = future;
        assert!(matches!(
            Pin::new(&mut future).poll(&mut context),
            Poll::Ready(true)
        ));
    }
}

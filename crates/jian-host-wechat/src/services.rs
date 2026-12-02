//! `jian-core` service trait bridge translating IO/feedback/navigation/image
//! requests into [`WeChatHostRequest`] messages and completing async futures
//! when Mini Program JS calls back via `deliver_response`.

use crate::protocol::WeChatHostRequest;
use async_trait::async_trait;
use base64::Engine as _;
use futures::channel::oneshot;
use jian_core::action::services::router::NavigationHistory;
use jian_core::action::services::{
    AsyncFeedback, ClipboardService, FeedbackLevel, FeedbackSink, HttpRequest, HttpResponse,
    NetworkClient, PlatformService, RouteState, Router, ServiceError, StorageBackend,
};
use jian_core::motion::screen_transition::ScreenTransitionSpec;
use jian_core::render::image_store::ImageResolver;
use jian_core::runtime::{ImeControlOp, ImeHost};
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Default)]
struct BridgeInner {
    next_id: u32,
    outbox: Vec<WeChatHostRequest>,
    pending: BTreeMap<u32, oneshot::Sender<Result<String, String>>>,
}

impl BridgeInner {
    fn alloc_request(&mut self) -> (u32, oneshot::Receiver<Result<String, String>>) {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        let (tx, rx) = oneshot::channel();
        self.pending.insert(id, tx);
        (id, rx)
    }

    fn push(&mut self, req: WeChatHostRequest) {
        self.outbox.push(req);
    }
}

/// Shared service bridge installed on [`jian_core::Runtime`].
#[derive(Clone)]
pub struct WeChatServiceBridge {
    inner: Rc<RefCell<BridgeInner>>,
    history: Rc<NavigationHistory>,
}

impl Default for WeChatServiceBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl WeChatServiceBridge {
    /// Create a fresh bridge rooted at `"/"`.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(BridgeInner::default())),
            history: Rc::new(NavigationHistory::new("/".to_owned())),
        }
    }

    /// Drain all queued host requests emitted during input dispatch or `Runtime::pump`.
    pub fn take_outbox(&self) -> Vec<WeChatHostRequest> {
        std::mem::take(&mut self.inner.borrow_mut().outbox)
    }

    /// Resolve a pending async request initiated by [`WeChatHostRequest`].
    ///
    /// Returns `true` when `req_id` matched an active waiter.
    pub fn deliver_response(&self, req_id: u32, ok: bool, payload: &str) -> bool {
        let tx = self.inner.borrow_mut().pending.remove(&req_id);
        let Some(tx) = tx else {
            return false;
        };
        let result = if ok {
            Ok(payload.to_owned())
        } else {
            Err(payload.to_owned())
        };
        tx.send(result).is_ok()
    }

    /// Queue a custom host request (used internally by IME control & tests).
    pub fn enqueue(&self, req: WeChatHostRequest) {
        self.inner.borrow_mut().push(req);
    }

    async fn await_response(
        rx: oneshot::Receiver<Result<String, String>>,
    ) -> Result<String, String> {
        rx.await
            .map_err(|_| "wechat host request channel dropped".to_owned())?
    }
}

#[derive(Deserialize)]
struct WireHttpResponse {
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body: Value,
}

#[async_trait(?Send)]
impl NetworkClient for WeChatServiceBridge {
    async fn request(&self, req: HttpRequest) -> Result<HttpResponse, String> {
        let (_id, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::NetworkRequest {
                id,
                url: req.url,
                method: req.method,
                headers: req.headers,
                body: req.body,
                timeout_ms: req.timeout_ms,
            });
            (id, rx)
        };
        let raw = Self::await_response(rx).await?;
        if let Ok(parsed) = serde_json::from_str::<WireHttpResponse>(&raw) {
            return Ok(HttpResponse {
                status: parsed.status,
                headers: parsed.headers,
                body: parsed.body,
            });
        }
        let body = serde_json::from_str::<Value>(&raw).unwrap_or(Value::String(raw));
        Ok(HttpResponse {
            status: 200,
            headers: BTreeMap::new(),
            body,
        })
    }
}

#[async_trait(?Send)]
impl StorageBackend for WeChatServiceBridge {
    async fn get(&self, key: &str) -> Result<Option<Value>, ServiceError> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::StorageGet {
                id,
                key: key.to_owned(),
            });
            (id, rx)
        };
        let raw = Self::await_response(rx).await.map_err(ServiceError)?;
        if raw.is_empty() || raw == "null" {
            return Ok(None);
        }
        let val = serde_json::from_str::<Value>(&raw).unwrap_or(Value::String(raw));
        Ok(if val.is_null() { None } else { Some(val) })
    }

    async fn set(&self, key: &str, value: Value) -> Result<(), ServiceError> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::StorageSet {
                id,
                key: key.to_owned(),
                value,
            });
            (id, rx)
        };
        Self::await_response(rx).await.map_err(ServiceError)?;
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), ServiceError> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::StorageDelete {
                id,
                key: key.to_owned(),
            });
            (id, rx)
        };
        Self::await_response(rx).await.map_err(ServiceError)?;
        Ok(())
    }

    async fn clear(&self) -> Result<(), ServiceError> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::StorageClear { id });
            (id, rx)
        };
        Self::await_response(rx).await.map_err(ServiceError)?;
        Ok(())
    }

    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::StorageKeys { id });
            (id, rx)
        };
        let raw = Self::await_response(rx).await.map_err(ServiceError)?;
        serde_json::from_str::<Vec<String>>(&raw)
            .map_err(|err| ServiceError(format!("invalid storage keys JSON: {err}")))
    }
}

#[async_trait(?Send)]
impl ClipboardService for WeChatServiceBridge {
    async fn read_text(&self) -> Result<String, ServiceError> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::ClipboardRead { id });
            (id, rx)
        };
        Self::await_response(rx).await.map_err(ServiceError)
    }

    async fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::ClipboardWrite {
                id,
                text: text.to_owned(),
            });
            (id, rx)
        };
        Self::await_response(rx).await.map_err(ServiceError)?;
        Ok(())
    }
}

impl FeedbackSink for WeChatServiceBridge {
    fn toast(&self, message: &str, level: FeedbackLevel, duration_ms: u32) {
        let level_str = match level {
            FeedbackLevel::Info => "info",
            FeedbackLevel::Success => "success",
            FeedbackLevel::Warning => "warning",
            FeedbackLevel::Error => "error",
        };
        self.inner.borrow_mut().push(WeChatHostRequest::Toast {
            message: message.to_owned(),
            level: level_str.to_owned(),
            duration_ms,
        });
    }

    fn alert(&self, title: &str, message: &str) {
        self.inner.borrow_mut().push(WeChatHostRequest::Alert {
            title: title.to_owned(),
            message: message.to_owned(),
        });
    }
}

#[async_trait(?Send)]
impl AsyncFeedback for WeChatServiceBridge {
    async fn confirm(&self, title: &str, message: &str) -> bool {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::Confirm {
                id,
                title: title.to_owned(),
                message: message.to_owned(),
            });
            (id, rx)
        };
        match Self::await_response(rx).await {
            Ok(raw) => raw.trim() == "true" || raw.trim() == "1",
            Err(_) => false,
        }
    }
}

impl PlatformService for WeChatServiceBridge {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        self.inner.borrow_mut().push(WeChatHostRequest::OpenUrl {
            url: url.to_owned(),
        });
        Ok(())
    }
}

impl Router for WeChatServiceBridge {
    fn current(&self) -> RouteState {
        let stack = self.history.paths();
        let path = stack.last().cloned().unwrap_or_else(|| "/".to_owned());
        RouteState {
            path,
            params: BTreeMap::new(),
            query: BTreeMap::new(),
            stack,
        }
    }

    fn push(&self, path: &str) {
        self.history.push(path, None);
        self.inner.borrow_mut().push(WeChatHostRequest::Navigate {
            action: "push".to_owned(),
            path: path.to_owned(),
        });
    }

    fn replace(&self, path: &str) {
        self.history.replace(path, None);
        self.inner.borrow_mut().push(WeChatHostRequest::Navigate {
            action: "replace".to_owned(),
            path: path.to_owned(),
        });
    }

    fn pop(&self) {
        self.history.pop(None);
        let top = self
            .history
            .paths()
            .last()
            .cloned()
            .unwrap_or_else(|| "/".to_owned());
        self.inner.borrow_mut().push(WeChatHostRequest::Navigate {
            action: "back".to_owned(),
            path: top,
        });
    }

    fn reset(&self, path: &str) {
        self.history.restore(vec![path.to_owned()]);
        self.inner.borrow_mut().push(WeChatHostRequest::Navigate {
            action: "replace".to_owned(),
            path: path.to_owned(),
        });
    }

    fn last_transition(&self) -> Option<ScreenTransitionSpec> {
        self.history.last_transition()
    }
}

#[async_trait(?Send)]
impl ImageResolver for WeChatServiceBridge {
    async fn resolve(&self, url: &str) -> Result<Vec<u8>, String> {
        let (_, rx) = {
            let mut inner = self.inner.borrow_mut();
            let (id, rx) = inner.alloc_request();
            inner.push(WeChatHostRequest::ImageFetch {
                id,
                url: url.to_owned(),
            });
            (id, rx)
        };
        let b64 = Self::await_response(rx).await?;
        base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .map_err(|err| format!("invalid base64 image payload: {err}"))
    }
}

impl ImeHost for WeChatServiceBridge {
    fn request_ime_control(&mut self, op: ImeControlOp, request_id: u64) -> bool {
        let op_name = match op {
            ImeControlOp::Commit => "commit",
            ImeControlOp::Cancel => "cancel",
            ImeControlOp::Dismiss => "dismiss",
        };
        self.inner.borrow_mut().push(WeChatHostRequest::ImeControl {
            op: op_name.to_owned(),
            request_id,
        });
        true
    }
}

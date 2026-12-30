//! Lazy desktop clipboard adapter with trusted-intent enforcement.

use crate::trusted_input::{TrustedEffect, TrustedInputManager};
use async_trait::async_trait;
use jian_core::action::context::EffectRequestContext;
use jian_core::action::services::{ClipboardService, ServiceError};
use std::cell::RefCell;

/// Minimal synchronous text clipboard backend, allowing deterministic tests
/// of the desktop adapter without touching the system clipboard.
pub trait ClipboardBackend {
    fn read_text(&mut self) -> Result<String, String>;
    fn write_text(&mut self, text: &str) -> Result<(), String>;
}

#[cfg(feature = "clipboard")]
struct ArboardBackend(arboard::Clipboard);

#[cfg(feature = "clipboard")]
impl ClipboardBackend for ArboardBackend {
    fn read_text(&mut self) -> Result<String, String> {
        self.0.get_text().map_err(|error| error.to_string())
    }

    fn write_text(&mut self, text: &str) -> Result<(), String> {
        self.0
            .set_text(text.to_owned())
            .map_err(|error| error.to_string())
    }
}

type BackendLoader = Box<dyn Fn() -> Result<Box<dyn ClipboardBackend>, String>>;

pub struct DesktopClipboard {
    loader: BackendLoader,
    inner: RefCell<Option<Box<dyn ClipboardBackend>>>,
    init_error: RefCell<Option<String>>,
    trusted: TrustedInputManager,
}

impl DesktopClipboard {
    /// Lazy production constructor. Initialization happens on the main thread
    /// at first use; failures are remembered and surfaced per operation rather
    /// than aborting window startup.
    #[cfg(feature = "clipboard")]
    pub fn new() -> Result<Self, arboard::Error> {
        Self::new_with_trusted_input(TrustedInputManager::default())
    }

    #[cfg(feature = "clipboard")]
    pub fn new_with_trusted_input(trusted: TrustedInputManager) -> Result<Self, arboard::Error> {
        Ok(Self::with_trusted_input(
            || {
                arboard::Clipboard::new()
                    .map(|clipboard| {
                        Box::new(ArboardBackend(clipboard)) as Box<dyn ClipboardBackend>
                    })
                    .map_err(|error| error.to_string())
            },
            trusted,
        ))
    }

    pub fn with_backend(
        loader: impl Fn() -> Result<Box<dyn ClipboardBackend>, String> + 'static,
    ) -> Self {
        Self::with_trusted_input(loader, TrustedInputManager::default())
    }

    pub fn with_trusted_input(
        loader: impl Fn() -> Result<Box<dyn ClipboardBackend>, String> + 'static,
        trusted: TrustedInputManager,
    ) -> Self {
        Self {
            loader: Box::new(loader),
            inner: RefCell::new(None),
            init_error: RefCell::new(None),
            trusted,
        }
    }

    pub fn trusted_input(&self) -> TrustedInputManager {
        self.trusted.clone()
    }

    fn with_backend_service<T>(
        &self,
        operation: impl FnOnce(&mut Box<dyn ClipboardBackend>) -> Result<T, String>,
    ) -> Result<T, ServiceError> {
        let mut inner = self.inner.borrow_mut();
        if inner.is_none() {
            if let Some(error) = self.init_error.borrow().as_ref() {
                return Err(ServiceError(format!("clipboard unavailable: {error}")));
            }
            match (self.loader)() {
                Ok(backend) => *inner = Some(backend),
                Err(error) => {
                    *self.init_error.borrow_mut() = Some(error.clone());
                    return Err(ServiceError(format!("clipboard unavailable: {error}")));
                }
            }
        }
        let backend = inner.as_mut().expect("initialized above");
        operation(backend)
            .map_err(|error| ServiceError(format!("clipboard operation failed: {error}")))
    }

    fn require_intent(&self, ctx: &EffectRequestContext) -> Result<(), ServiceError> {
        self.trusted
            .verify_and_consume(TrustedEffect::Clipboard, ctx)
            .map_err(|rejection| ServiceError(format!("clipboard permission denied: {rejection}")))
    }
}

#[async_trait(?Send)]
impl ClipboardService for DesktopClipboard {
    async fn read_text(&self) -> Result<String, ServiceError> {
        Err(ServiceError(
            "clipboard permission denied: user intent required".into(),
        ))
    }

    async fn write_text(&self, _text: &str) -> Result<(), ServiceError> {
        Err(ServiceError(
            "clipboard permission denied: user intent required".into(),
        ))
    }

    async fn read_text_with_context(
        &self,
        ctx: &EffectRequestContext,
    ) -> Result<String, ServiceError> {
        self.require_intent(ctx)?;
        self.with_backend_service(|backend| backend.read_text())
    }

    async fn write_text_with_context(
        &self,
        ctx: &EffectRequestContext,
        text: &str,
    ) -> Result<(), ServiceError> {
        self.require_intent(ctx)?;
        self.with_backend_service(|backend| backend.write_text(text))
    }
}

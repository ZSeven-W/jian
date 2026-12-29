use super::ServiceError;
use crate::action::context::EffectRequestContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenUrlOutcome {
    Accepted,
    Rejected,
    Cancelled,
    Failed,
    Unavailable,
}

pub trait PlatformService {
    fn open_url(&self, url: &str) -> Result<(), ServiceError>;

    /// Host-aware open request used by the `open_url` action. Defaults to
    /// preserving the legacy `open_url` behavior for embedded hosts; the
    /// desktop host overrides this to enforce trusted user intent and report
    /// rejection/cancellation distinctly.
    fn request_open_url(&self, _ctx: &EffectRequestContext, url: &str) -> OpenUrlOutcome {
        match self.open_url(url) {
            Ok(()) => OpenUrlOutcome::Accepted,
            Err(_) => OpenUrlOutcome::Failed,
        }
    }

    /// True when this is the no-op placeholder, allowing a host composition
    /// root to install a default adapter without overwriting caller services.
    fn is_placeholder(&self) -> bool {
        false
    }
}

pub struct NullPlatform;

impl PlatformService for NullPlatform {
    fn open_url(&self, _url: &str) -> Result<(), ServiceError> {
        Err(ServiceError("open_url is unavailable".into()))
    }

    fn request_open_url(&self, _ctx: &EffectRequestContext, _url: &str) -> OpenUrlOutcome {
        OpenUrlOutcome::Unavailable
    }

    fn is_placeholder(&self) -> bool {
        true
    }
}

//! Desktop host adapter for opening approved external HTTP(S) links.

use crate::trusted_input::{TrustedEffect, TrustedInputManager};
use jian_core::action::context::EffectRequestContext;
use jian_core::action::services::{
    validate_open_url, OpenUrlOutcome, PlatformService, ServiceError,
};
use std::process::Command;

type Opener = Box<dyn Fn(&str) -> Result<(), ServiceError>>;

pub struct DesktopOpenUrl {
    opener: Opener,
    trusted: TrustedInputManager,
}

impl DesktopOpenUrl {
    pub fn new(opener: impl Fn(&str) -> Result<(), ServiceError> + 'static) -> Self {
        Self::with_trusted_input(opener, TrustedInputManager::default())
    }

    pub fn with_trusted_input(
        opener: impl Fn(&str) -> Result<(), ServiceError> + 'static,
        trusted: TrustedInputManager,
    ) -> Self {
        Self {
            opener: Box::new(opener),
            trusted,
        }
    }

    pub fn system() -> Self {
        Self::new(platform_open_url)
    }

    pub fn system_with_trusted_input(trusted: TrustedInputManager) -> Self {
        Self::with_trusted_input(platform_open_url, trusted)
    }

    pub fn trusted_input(&self) -> TrustedInputManager {
        self.trusted.clone()
    }
}

impl Default for DesktopOpenUrl {
    fn default() -> Self {
        Self::system()
    }
}

impl PlatformService for DesktopOpenUrl {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        validate_open_url(url)
            .map_err(|error| ServiceError(format!("open_url rejected: {}", error.code())))?;
        (self.opener)(url)
    }

    fn request_open_url(&self, ctx: &EffectRequestContext, url: &str) -> OpenUrlOutcome {
        if validate_open_url(url).is_err() {
            return OpenUrlOutcome::Rejected;
        }
        if self
            .trusted
            .verify_and_consume(TrustedEffect::OpenUrl, ctx)
            .is_err()
        {
            return OpenUrlOutcome::Rejected;
        }
        match (self.opener)(url) {
            Ok(()) => OpenUrlOutcome::Accepted,
            Err(_) => OpenUrlOutcome::Failed,
        }
    }
}

fn platform_open_url(url: &str) -> Result<(), ServiceError> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("/usr/bin/open");
        command.arg("--").arg(url);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler").arg(url);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    #[cfg(not(any(unix, target_os = "windows")))]
    return Err(ServiceError(
        "open_url is unsupported on this platform".into(),
    ));

    #[cfg(any(unix, target_os = "windows"))]
    {
        let status = command
            .status()
            .map_err(|error| ServiceError(format!("system opener failed: {}", error.kind())))?;
        if status.success() {
            Ok(())
        } else {
            Err(ServiceError("system opener returned failure".into()))
        }
    }
}

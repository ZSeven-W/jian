use crate::trust::HostTrustPolicy;
use futures::future::Either;
use jian_core::capability::{Capability, CapabilityTrust};
use jian_core::render::image_store::ImageResolver;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::network::{
    build_blocking_client, CancelGuard, Deadline, MAX_CONCURRENT_REQUESTS, MAX_IMAGE_BYTES,
    MAX_QUEUED_REQUESTS, REQUEST_TIMEOUT,
};

struct ImageJob {
    url: String,
    reply: futures_channel::oneshot::Sender<Result<Vec<u8>, String>>,
    cancel: Arc<AtomicBool>,
    deadline: Instant,
}

pub struct DesktopImageResolver {
    sender: SyncSender<ImageJob>,
    _workers: Vec<JoinHandle<()>>,
}

impl DesktopImageResolver {
    pub fn new() -> Self {
        Self::with_client_and_trust(build_blocking_client(), None)
    }

    /// Image resolver whose workers re-check the host trust policy before a
    /// queued image request is sent.
    pub fn with_trust_policy(policy: &HostTrustPolicy) -> Self {
        Self::with_client_and_trust(build_blocking_client(), Some(policy.clone()))
    }

    pub fn with_client(client: reqwest::blocking::Client) -> Self {
        Self::with_client_and_trust(client, None)
    }

    fn with_client_and_trust(
        client: reqwest::blocking::Client,
        trust: Option<HostTrustPolicy>,
    ) -> Self {
        let (sender, receiver): (SyncSender<ImageJob>, Receiver<ImageJob>) =
            sync_channel(MAX_QUEUED_REQUESTS);
        let receiver = Arc::new(Mutex::new(receiver));
        let mut workers = Vec::with_capacity(MAX_CONCURRENT_REQUESTS);
        for index in 0..MAX_CONCURRENT_REQUESTS {
            let receiver = receiver.clone();
            let client = client.clone();
            let trust = trust.clone();
            let handle = std::thread::Builder::new()
                .name(format!("jian-image-{index}"))
                .spawn(move || loop {
                    let job = {
                        let Ok(guard) = receiver.lock() else { break };
                        guard.recv()
                    };
                    let Ok(job) = job else { break };
                    if job.cancel.load(Ordering::SeqCst) || job.reply.is_canceled() {
                        continue;
                    }
                    if let Some(policy) = &trust {
                        if !policy.is_capability_authorized(Capability::Network) {
                            let _ = job.reply.send(Err("network capability denied".into()));
                            continue;
                        }
                    }
                    let remaining = job.deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        let _ = job
                            .reply
                            .send(Err("image request timed out while queued".into()));
                        continue;
                    }
                    let result = fetch_image(&client, &job.url, remaining, &job.cancel);
                    let _ = job.reply.send(result);
                })
                .expect("spawn desktop image worker");
            workers.push(handle);
        }
        Self {
            sender,
            _workers: workers,
        }
    }
}

impl Default for DesktopImageResolver {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait(?Send)]
impl ImageResolver for DesktopImageResolver {
    async fn resolve(&self, url: &str) -> Result<Vec<u8>, String> {
        let authority = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("https://"))
            .ok_or_else(|| "desktop image resolver only accepts HTTP(S) URLs".to_owned())?;
        let authority_end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
        let authority = &authority[..authority_end];
        if authority.is_empty() || authority.contains('@') {
            return Err("invalid image URL".into());
        }
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let cancel = Arc::new(AtomicBool::new(false));
        let _cancel_guard = CancelGuard::new(cancel.clone());
        let (tx, rx) = futures_channel::oneshot::channel();
        match self.sender.try_send(ImageJob {
            url: url.to_owned(),
            reply: tx,
            cancel,
            deadline,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                return Err("image request queue full".into());
            }
            Err(TrySendError::Disconnected(_)) => {
                return Err("image worker pool stopped".into());
            }
        }
        let timer = Deadline::new(deadline);
        futures::pin_mut!(rx, timer);
        match futures::future::select(rx, timer).await {
            Either::Left((Ok(result), _)) => result,
            Either::Left((Err(_canceled), _)) => Err("image worker dropped before response".into()),
            Either::Right(((), _)) => Err("image request timed out".into()),
        }
    }
}

fn fetch_image(
    client: &reqwest::blocking::Client,
    url: &str,
    timeout: Duration,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("image request cancelled before sending".into());
    }
    if timeout.is_zero() {
        return Err("image request timed out before sending".into());
    }
    let mut response = client
        .get(url)
        .timeout(timeout)
        .send()
        .map_err(|error| format!("image request failed: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "image request failed with status {}",
            status.as_u16()
        ));
    }
    if let Some(length) = response.content_length() {
        if length > MAX_IMAGE_BYTES as u64 {
            return Err("image response exceeds 64 MiB".into());
        }
    }
    let mut bytes = Vec::new();
    response
        .by_ref()
        .take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("read image response failed: {error}"))?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("image response exceeds 64 MiB".into());
    }
    Ok(bytes)
}

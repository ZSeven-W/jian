//! Bounded blocking `reqwest` HTTP client for the desktop host.
//!
//! Requests run on a fixed-size worker pool with a bounded queue so a
//! misbehaving document cannot create unbounded threads. Total request
//! timeout, redirect policy, concurrency, queue depth, and decompressed body
//! size are all bounded by the shared limits below. The total timeout starts
//! when a request is enqueued; queued requests that are cancelled or expire
//! before a worker picks them up are never sent. A request that has already
//! been handed to reqwest may still reach the peer; dropping its result does
//! not undo remote effects.

use crate::trust::HostTrustPolicy;
use async_trait::async_trait;
use futures::future::Either;
use jian_core::action::services::network::{HttpRequest, HttpResponse, NetworkClient};
use jian_core::capability::{Capability, CapabilityTrust};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::io::Read;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const MAX_CONCURRENT_REQUESTS: usize = 4;
pub const MAX_QUEUED_REQUESTS: usize = 16;
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_REDIRECTS: usize = 3;
pub const MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

pub(crate) fn build_blocking_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(Duration::from_secs(10))
        .redirect(redirect_policy())
        .build()
        .expect("reqwest blocking Client::builder().build() failed")
}

pub(crate) fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        let scheme = attempt.url().scheme();
        if scheme == "http" || scheme == "https" {
            attempt.follow()
        } else {
            attempt.error("unsupported redirect scheme")
        }
    })
}

/// Marks a queued network/image job as cancelled as soon as the caller's
/// future is dropped (task cancellation, capability revocation, document
/// switch, or explicit timeout).
pub(crate) struct CancelGuard(Arc<AtomicBool>);

impl CancelGuard {
    pub(crate) fn new(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct TimerState {
    entries: Vec<(Instant, u64)>,
    wakers: HashMap<u64, Waker>,
    next_id: u64,
}

struct TimerService {
    state: Mutex<TimerState>,
    condvar: Condvar,
}

fn timer_service() -> &'static TimerService {
    static SERVICE: OnceLock<TimerService> = OnceLock::new();
    let service = SERVICE.get_or_init(|| TimerService {
        state: Mutex::new(TimerState {
            entries: Vec::new(),
            wakers: HashMap::new(),
            next_id: 1,
        }),
        condvar: Condvar::new(),
    });
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let service: &'static TimerService = service;
        std::thread::Builder::new()
            .name("jian-deadline-timer".to_owned())
            .spawn(move || timer_loop(service))
            .expect("spawn deadline timer");
    });
    service
}

fn timer_loop(service: &TimerService) {
    loop {
        let mut state = service.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut due_wakers = Vec::new();
        let mut retained = Vec::with_capacity(state.entries.len());
        {
            let TimerState {
                entries, wakers, ..
            } = &mut *state;
            for (deadline, id) in entries.drain(..) {
                if deadline <= now {
                    if let Some(waker) = wakers.remove(&id) {
                        due_wakers.push(waker);
                    }
                } else {
                    retained.push((deadline, id));
                }
            }
            entries.extend(retained);
        }
        if !due_wakers.is_empty() {
            drop(state);
            for waker in due_wakers {
                waker.wake();
            }
            continue;
        }
        let next = state.entries.iter().map(|(deadline, _)| *deadline).min();
        match next {
            Some(deadline) => {
                let wait = deadline.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    continue;
                }
                let (guard, _) = service
                    .condvar
                    .wait_timeout(state, wait)
                    .unwrap_or_else(|e| e.into_inner());
                state = guard;
            }
            None => {
                state = service
                    .condvar
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

fn register_deadline(deadline: Instant, waker: Waker) -> u64 {
    let service = timer_service();
    let mut state = service.state.lock().unwrap_or_else(|e| e.into_inner());
    let id = state.next_id;
    state.next_id = state.next_id.wrapping_add(1).max(1);
    state.entries.push((deadline, id));
    state.wakers.insert(id, waker);
    service.condvar.notify_one();
    id
}

fn update_deadline_waker(id: u64, waker: &Waker) {
    let service = timer_service();
    let mut state = service.state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = state.wakers.get_mut(&id) {
        if !existing.will_wake(waker) {
            *existing = waker.clone();
        }
    }
}

fn cancel_deadline(id: u64) {
    let service = timer_service();
    let mut state = service.state.lock().unwrap_or_else(|e| e.into_inner());
    state.wakers.remove(&id);
}

/// One-shot future that resolves when `deadline` passes.
pub(crate) struct Deadline {
    deadline: Instant,
    id: Option<u64>,
}

impl Deadline {
    pub(crate) fn new(deadline: Instant) -> Self {
        Self { deadline, id: None }
    }
}

impl Future for Deadline {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if Instant::now() >= self.deadline {
            return Poll::Ready(());
        }
        match self.id {
            Some(id) => update_deadline_waker(id, cx.waker()),
            None => {
                self.id = Some(register_deadline(self.deadline, cx.waker().clone()));
            }
        }
        if Instant::now() >= self.deadline {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

impl Drop for Deadline {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            cancel_deadline(id);
        }
    }
}

pub(crate) fn total_timeout(timeout_ms: Option<u64>) -> Duration {
    timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(REQUEST_TIMEOUT)
        .min(REQUEST_TIMEOUT)
}

struct NetworkJob {
    req: HttpRequest,
    reply: futures_channel::oneshot::Sender<Result<HttpResponse, String>>,
    cancel: Arc<AtomicBool>,
    deadline: Instant,
}

pub struct DesktopNetworkClient {
    sender: SyncSender<NetworkJob>,
    _workers: Vec<JoinHandle<()>>,
}

impl DesktopNetworkClient {
    pub fn new() -> Self {
        Self::with_client_and_trust(build_blocking_client(), None)
    }

    /// Network client whose workers re-check the host trust policy before
    /// sending a queued request, so revoking the capability drops queued work
    /// without requiring the caller to drop its future.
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
        let (sender, receiver) = sync_channel(MAX_QUEUED_REQUESTS);
        let receiver = Arc::new(Mutex::new(receiver));
        let mut workers = Vec::with_capacity(MAX_CONCURRENT_REQUESTS);
        for index in 0..MAX_CONCURRENT_REQUESTS {
            let receiver = receiver.clone();
            let client = client.clone();
            let trust = trust.clone();
            let handle = std::thread::Builder::new()
                .name(format!("jian-http-{index}"))
                .spawn(move || loop {
                    let job = next_job(&receiver);
                    let Some(job) = job else { break };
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
                            .send(Err("network request timed out while queued".into()));
                        continue;
                    }
                    let result = request_blocking(&client, job.req, remaining, &job.cancel);
                    let _ = job.reply.send(result);
                })
                .expect("spawn desktop HTTP worker");
            workers.push(handle);
        }
        Self {
            sender,
            _workers: workers,
        }
    }
}

fn next_job(receiver: &Arc<Mutex<Receiver<NetworkJob>>>) -> Option<NetworkJob> {
    let guard = receiver.lock().ok()?;
    guard.recv().ok()
}

impl Default for DesktopNetworkClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait(?Send)]
impl NetworkClient for DesktopNetworkClient {
    async fn request(&self, req: HttpRequest) -> Result<HttpResponse, String> {
        let timeout = total_timeout(req.timeout_ms);
        if timeout.is_zero() {
            return Err("network request timed out".into());
        }
        let deadline = Instant::now() + timeout;
        let cancel = Arc::new(AtomicBool::new(false));
        let _cancel_guard = CancelGuard::new(cancel.clone());
        let (tx, rx) = futures_channel::oneshot::channel();
        match self.sender.try_send(NetworkJob {
            req,
            reply: tx,
            cancel,
            deadline,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                return Err("network busy: request queue full".into());
            }
            Err(TrySendError::Disconnected(_)) => {
                return Err("network unavailable: worker pool stopped".into());
            }
        }
        let timer = Deadline::new(deadline);
        futures::pin_mut!(rx, timer);
        match futures::future::select(rx, timer).await {
            Either::Left((Ok(result), _)) => result,
            Either::Left((Err(_canceled), _)) => {
                Err("network worker dropped before sending a response".into())
            }
            Either::Right(((), _)) => Err("network request timed out".into()),
        }
    }
}

fn request_blocking(
    client: &reqwest::blocking::Client,
    req: HttpRequest,
    timeout: Duration,
    cancel: &Arc<AtomicBool>,
) -> Result<HttpResponse, String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("network request cancelled before sending".into());
    }
    if timeout.is_zero() {
        return Err("network request timed out before sending".into());
    }
    let method = parse_method(&req.method)?;
    let mut builder = client.request(method, &req.url).timeout(timeout);
    for (k, v) in &req.headers {
        builder = builder.header(k.as_str(), v.as_str());
    }
    if let Some(body) = req.body {
        builder = builder.json(&body);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("network request cancelled before sending".into());
    }
    let mut resp = builder
        .send()
        .map_err(|error| format!("network request failed: {error}"))?;

    let status = resp.status().as_u16();
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in resp.headers().iter() {
        if let Ok(s) = v.to_str() {
            headers.insert(k.as_str().to_owned(), s.to_owned());
        }
    }
    if let Some(length) = resp.content_length() {
        if length > MAX_HTTP_BODY_BYTES as u64 {
            return Err("response body exceeds 4 MiB limit".into());
        }
    }
    let mut bytes = Vec::new();
    resp.by_ref()
        .take(MAX_HTTP_BODY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("read response failed: {error}"))?;
    if bytes.len() > MAX_HTTP_BODY_BYTES {
        return Err("response body exceeds 4 MiB limit".into());
    }
    let body = serde_json::from_slice::<Value>(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));

    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

fn parse_method(s: &str) -> Result<reqwest::Method, String> {
    s.parse::<reqwest::Method>()
        .map_err(|_| format!("invalid HTTP method `{}`", s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_method_accepts_standard_verbs() {
        assert_eq!(parse_method("GET").unwrap(), reqwest::Method::GET);
        assert_eq!(parse_method("POST").unwrap(), reqwest::Method::POST);
        assert_eq!(parse_method("DELETE").unwrap(), reqwest::Method::DELETE);
        assert_eq!(parse_method("PATCH").unwrap(), reqwest::Method::PATCH);
    }

    #[test]
    fn parse_method_rejects_garbage() {
        assert!(parse_method("not-a-method!@#").is_err());
    }
}

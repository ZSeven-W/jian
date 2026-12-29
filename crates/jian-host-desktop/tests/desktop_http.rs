#![cfg(feature = "network")]
//! Bounded desktop HTTP and image loading over controlled local servers.

use jian_core::action::services::{HttpRequest, NetworkClient};
use jian_core::geometry::point;
use jian_core::gesture::PointerPhase;
use jian_core::render::image_store::{ImageResolver, ImageState};
use jian_core::Runtime;
use jian_host_desktop::services::network::{MAX_CONCURRENT_REQUESTS, MAX_HTTP_BODY_BYTES};
use jian_host_desktop::services::{DesktopImageResolver, DesktopNetworkClient};
use jian_ops_schema::document::PenDocument;
use serde_json::{json, Value};
use std::future::Future;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo.png");

#[derive(Clone)]
struct SeenRequest {
    method: String,
    path: String,
    headers: Vec<String>,
}

struct TestServer {
    addr: SocketAddr,
    hits: Arc<AtomicUsize>,
    seen: Arc<Mutex<Vec<SeenRequest>>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl TestServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_hits = hits.clone();
        let thread_seen = seen.clone();
        let thread_shutdown = shutdown.clone();
        let handle = thread::spawn(move || loop {
            if thread_shutdown.load(Ordering::Acquire) {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    thread_hits.fetch_add(1, Ordering::AcqRel);
                    handle_connection(stream, &thread_seen);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock
                            | ErrorKind::Interrupted
                            | ErrorKind::ConnectionAborted
                    ) =>
                {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => {
                    // Keep the local fixture alive across transient accept
                    // errors; shutdown is observed at the top of the loop.
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });
        Self {
            addr,
            hits,
            seen,
            shutdown,
            handle: Some(handle),
        }
    }
    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }
    fn hits(&self) -> usize {
        self.hits.load(Ordering::Acquire)
    }
    fn last(&self) -> SeenRequest {
        self.seen
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("request seen")
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn handle_connection(mut stream: TcpStream, seen: &Arc<Mutex<Vec<SeenRequest>>>) {
    // On macOS/BSD, accepted sockets can inherit O_NONBLOCK from the
    // nonblocking listener. Clear it before the blocking header read.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
    }
    let text = String::from_utf8_lossy(&buffer);
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or_default();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let headers: Vec<String> = lines.map(str::to_owned).collect();
    seen.lock().unwrap().push(SeenRequest {
        method,
        path: path.clone(),
        headers,
    });
    let response: Vec<u8> = match path.as_str() {
        "/json" => respond(200, "OK", "application/json", br#"{"ok":true}"#),
        "/text" => respond(200, "OK", "text/plain", b"hello"),
        "/empty" => respond(200, "OK", "text/plain", b""),
        "/status404" => respond(
            404,
            "Not Found",
            "application/json",
            br#"{"error":"missing"}"#,
        ),
        "/slow" => {
            thread::sleep(Duration::from_millis(400));
            respond(200, "OK", "text/plain", b"slow")
        }
        "/big" => {
            let mut response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                MAX_HTTP_BODY_BYTES + 16
            )
            .into_bytes();
            response.extend(std::iter::repeat_n(b'x', 1024));
            response
        }
        "/logo.png" => respond(200, "OK", "image/png", LOGO_PNG),
        "/missing.png" => respond(404, "Not Found", "text/plain", b"missing"),
        _ => respond(404, "Not Found", "text/plain", b"not found"),
    };
    let _ = stream.write_all(&response);
    let _ = stream.flush();
}

fn respond(status: u16, reason: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

fn tap(runtime: &mut Runtime) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        runtime.dispatch_pointer(jian_core::gesture::PointerEvent::simple(
            1,
            phase,
            point(10.0, 10.0),
        ));
    }
}

fn pump_until(runtime: &mut Runtime, mut done: impl FnMut(&Runtime) -> bool) {
    let started = Instant::now();
    let mut now = 0u64;
    while started.elapsed() < Duration::from_secs(10) {
        now += 10;
        runtime.pump(now);
        if done(runtime) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("runtime did not reach expected state before timeout");
}

fn fetch_doc(capabilities: &str, action: Value) -> Runtime {
    let schema: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"http.demo",
        "app":{"id":"http.demo","name":"HTTP","version":"1","capabilities":json!(capabilities_value(capabilities))},
        "state":{"result":{"type":"string","default":""},"failed":{"type":"bool","default":false},"continued":{"type":"bool","default":false}},
        "children":[
            {"type":"rectangle","id":"button","x":0,"y":0,"width":100,"height":40,
             "events":{"onTap":[action]}}
        ]
    }))
    .unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    rt.network = std::rc::Rc::new(DesktopNetworkClient::new());
    rt.enable_action_reporting();
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    rt
}

fn capabilities_value(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        vec![]
    } else {
        raw.split(',').map(str::to_owned).collect()
    }
}

#[test]
fn h01_requests_method_headers_json_text_empty_and_status_protocol() {
    let server = TestServer::start();
    let mut rt = fetch_doc(
        "network",
        json!({"fetch":{"url": format!("'{}'", server.url("/json")), "method":"POST", "headers":{"X-Test":"'yes'"}, "body":{"x":1}, "into":"$app.result"}}),
    );
    tap(&mut rt);
    pump_until(&mut rt, |rt| {
        rt.state
            .app_get("result")
            .is_some_and(|v| v.0 == json!({"ok":true}))
    });
    let seen = server.last();
    assert_eq!(seen.method, "POST");
    assert_eq!(seen.path, "/json");
    assert!(
        seen.headers.iter().any(|header| {
            let lower = header.to_ascii_lowercase();
            lower.starts_with("x-test:") && lower.contains("yes")
        }),
        "{:?}",
        seen.headers
    );

    let mut text = fetch_doc(
        "network",
        json!({"fetch":{"url": format!("'{}'", server.url("/text")), "into":"$app.result"}}),
    );
    tap(&mut text);
    pump_until(&mut text, |rt| {
        rt.state
            .app_get("result")
            .is_some_and(|v| v.0 == json!("hello"))
    });

    let mut empty = fetch_doc(
        "network",
        json!({"fetch":{"url": format!("'{}'", server.url("/empty")), "into":"$app.result"}}),
    );
    tap(&mut empty);
    pump_until(&mut empty, |rt| rt.state.app_get("result").is_some());

    let mut status = fetch_doc(
        "network",
        json!({"fetch":{"url": format!("'{}'", server.url("/status404")), "into":"$app.result"}}),
    );
    tap(&mut status);
    pump_until(&mut status, |rt| {
        rt.state
            .app_get("result")
            .is_some_and(|v| v.0 == json!({"error":"missing"}))
    });
    // Existing protocol: HTTP 4xx is delivered as an Ok response with status.
    let request = HttpRequest {
        url: server.url("/status404"),
        method: "GET".into(),
        headers: Default::default(),
        body: None,
        timeout_ms: Some(1000),
    };
    let client = DesktopNetworkClient::new();
    let response = futures::executor::block_on(client.request(request)).unwrap();
    assert_eq!(response.status, 404);
    assert_eq!(response.body, json!({"error":"missing"}));
}

#[test]
fn h02_permission_denied_makes_zero_requests_and_websocket_reports_missing() {
    let server = TestServer::start();
    let mut rt = fetch_doc(
        "",
        json!({"fetch":{"url": format!("'{}'", server.url("/json")), "into":"$app.result"}}),
    );
    tap(&mut rt);
    for now in 0..20 {
        rt.pump(now * 10);
    }
    thread::sleep(Duration::from_millis(100));
    assert_eq!(server.hits(), 0);
    let mut ws = fetch_doc(
        "network",
        json!({"ws_connect":{"id":"'s'","url":format!("'{}'", server.url("/ws"))}}),
    );
    tap(&mut ws);
    ws.pump(1);
    let outcomes = ws.take_action_outcomes();
    assert!(
        outcomes
            .iter()
            .any(|outcome| match &outcome.outcome.result {
                Err(error) => error.to_string().contains("WebSocket"),
                Ok(()) => false,
            }),
        "expected an explicit WebSocket unavailable diagnostic"
    );
}

#[test]
fn h03_timeout_and_oversize_fail_through_existing_error_path() {
    let server = TestServer::start();
    let mut timeout = fetch_doc(
        "network",
        json!({"fetch":{
            "url": format!("'{}'", server.url("/slow")),
            "timeout_ms": 80,
            "on_error": [{"set":{"$app.failed":"true"}}],
            "into":"$app.result"
        }}),
    );
    tap(&mut timeout);
    pump_until(&mut timeout, |rt| {
        rt.state.app_get("failed").and_then(|v| v.as_bool()) == Some(true)
    });
    assert_eq!(server.hits(), 1);

    let mut big = fetch_doc(
        "network",
        json!({"fetch":{
            "url": format!("'{}'", server.url("/big")),
            "on_error": [{"set":{"$app.failed":"true"}}],
            "into":"$app.result"
        }}),
    );
    tap(&mut big);
    pump_until(&mut big, |rt| {
        rt.state.app_get("failed").and_then(|v| v.as_bool()) == Some(true)
    });
}

#[test]
fn h04_stale_request_after_page_switch_cannot_overwrite_new_state() {
    let server = TestServer::start();
    let mut rt = fetch_doc(
        "network",
        json!({"fetch":{"url": format!("'{}'", server.url("/slow")), "into":"$app.result"}}),
    );
    tap(&mut rt);
    rt.pump(10);
    let replacement: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"http.demo",
        "app":{"id":"http.demo","name":"HTTP","version":"1","capabilities":["network"]},
        "state":{"result":{"type":"string","default":""}},
        "children":[
            {"type":"rectangle","id":"button","x":0,"y":0,"width":100,"height":40,
             "events":{"onTap":[{"fetch":{"url": format!("'{}'", server.url("/json")), "into":"$app.result"}}]}}
        ]
    }))
    .unwrap();
    rt.replace_document(replacement).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    tap(&mut rt);
    pump_until(&mut rt, |rt| {
        rt.state
            .app_get("result")
            .is_some_and(|v| v.0 == json!({"ok":true}))
    });
    thread::sleep(Duration::from_millis(600));
    rt.pump(999);
    assert_eq!(rt.state.app_get("result").unwrap().0, json!({"ok":true}));
}

struct GatedServer {
    addr: SocketAddr,
    hits: Arc<AtomicUsize>,
    paths: Arc<Mutex<Vec<String>>>,
    release: Arc<(Mutex<bool>, Condvar)>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl GatedServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let paths = Arc::new(Mutex::new(Vec::new()));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_hits = hits.clone();
        let thread_paths = paths.clone();
        let thread_release = release.clone();
        let thread_shutdown = shutdown.clone();
        let handle = thread::spawn(move || loop {
            if thread_shutdown.load(Ordering::Acquire) {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let hits = thread_hits.clone();
                    let paths = thread_paths.clone();
                    let release = thread_release.clone();
                    thread::spawn(move || {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut buffer = Vec::new();
                        let mut chunk = [0u8; 1024];
                        while !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
                            match stream.read(&mut chunk) {
                                Ok(0) => return,
                                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                                Err(_) => return,
                                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                            }
                        }
                        let text = String::from_utf8_lossy(&buffer);
                        let first = text.lines().next().unwrap_or_default();
                        let path = first
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or_default()
                            .to_owned();
                        paths.lock().unwrap().push(path);
                        hits.fetch_add(1, Ordering::AcqRel);
                        let (lock, condvar) = &*release;
                        let mut released = lock.lock().unwrap();
                        while !*released {
                            released = condvar.wait(released).unwrap();
                        }
                        drop(released);
                        let response = respond(200, "OK", "application/json", br#"{"ok":true}"#);
                        let _ = stream.write_all(&response);
                        let _ = stream.flush();
                    });
                }
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        });
        Self {
            addr,
            hits,
            paths,
            release,
            shutdown,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::Acquire)
    }

    fn paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }

    fn release(&self) {
        let (lock, condvar) = &*self.release;
        *lock.lock().unwrap() = true;
        condvar.notify_all();
    }
}

impl Drop for GatedServer {
    fn drop(&mut self) {
        self.release();
        self.shutdown.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn poll_once<F: Future>(future: &mut Pin<Box<F>>) -> Option<F::Output> {
    let waker = futures::task::noop_waker_ref();
    let mut cx = Context::from_waker(waker);
    match future.as_mut().poll(&mut cx) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "condition was not reached before timeout"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn drain_futures<F: Future>(futures: &mut [Pin<Box<F>>]) {
    let started = Instant::now();
    for future in futures {
        loop {
            if poll_once(future).is_some() {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "held request did not complete"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn request(path_url: String, timeout_ms: Option<u64>) -> HttpRequest {
    HttpRequest {
        url: path_url,
        method: "GET".into(),
        headers: Default::default(),
        body: None,
        timeout_ms,
    }
}

#[test]
fn h06_queued_http_request_canceled_before_send_never_reaches_server() {
    let server = GatedServer::start();
    let client = DesktopNetworkClient::new();
    let mut held: Vec<_> = (0..MAX_CONCURRENT_REQUESTS)
        .map(|index| {
            Box::pin(client.request(request(server.url(&format!("/hold/{index}")), Some(5_000))))
        })
        .collect();
    for future in &mut held {
        assert!(poll_once(future).is_none());
    }
    wait_until(|| server.hits() == MAX_CONCURRENT_REQUESTS);

    let mut queued = Box::pin(client.request(request(server.url("/hold/queued"), Some(5_000))));
    assert!(
        poll_once(&mut queued).is_none(),
        "fifth request waits in queue"
    );
    drop(queued);
    thread::sleep(Duration::from_millis(30));
    server.release();

    drain_futures(&mut held);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);
    assert!(!server.paths().iter().any(|path| path == "/hold/queued"));
}

#[test]
fn h07_http_timeout_counts_queue_wait_and_blocks_send() {
    let server = GatedServer::start();
    let client = DesktopNetworkClient::new();
    let mut held: Vec<_> = (0..MAX_CONCURRENT_REQUESTS)
        .map(|index| {
            Box::pin(client.request(request(server.url(&format!("/hold/{index}")), Some(5_000))))
        })
        .collect();
    for future in &mut held {
        assert!(poll_once(future).is_none());
    }
    wait_until(|| server.hits() == MAX_CONCURRENT_REQUESTS);

    let mut queued = Box::pin(client.request(request(server.url("/hold/timeout"), Some(120))));
    assert!(poll_once(&mut queued).is_none());
    let started = Instant::now();
    let timed_out = loop {
        if let Some(result) = poll_once(&mut queued) {
            break result;
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "queued request must time out within its total timeout"
        );
        thread::sleep(Duration::from_millis(10));
    };
    assert!(
        timed_out
            .as_ref()
            .is_err_and(|error| error.contains("timed out")),
        "{timed_out:?}"
    );
    server.release();
    drain_futures(&mut held);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);
    assert!(!server.paths().iter().any(|path| path == "/hold/timeout"));
}

#[test]
fn h08_document_switch_drops_queued_runtime_fetch_before_send() {
    let server = GatedServer::start();
    let children: Vec<Value> = (0..=MAX_CONCURRENT_REQUESTS)
        .map(|index| {
            json!({
                "type":"rectangle","id":format!("button-{index}"),
                "x":(index as f32) * 40.0,"y":0.0,"width":40.0,"height":40.0,
                "events":{"onTap":[{
                    "fetch":{
                        "url":format!("'{}'", server.url(&format!("/hold/{index}"))),
                        "into":"$app.result"
                    }
                }]}
            })
        })
        .collect();
    let schema: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"http.demo",
        "app":{"id":"http.demo","name":"HTTP","version":"1","capabilities":["network"]},
        "state":{"result":{"type":"string","default":""}},
        "children": children
    }))
    .unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    rt.network = std::rc::Rc::new(DesktopNetworkClient::new());
    rt.build_layout((400.0, 100.0)).unwrap();
    rt.rebuild_spatial();

    for index in 0..MAX_CONCURRENT_REQUESTS {
        let x = (index as f32) * 40.0 + 20.0;
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            rt.dispatch_pointer(jian_core::gesture::PointerEvent::simple(
                1,
                phase,
                point(x, 20.0),
            ));
        }
        rt.pump((index as u64 + 1) * 10);
    }
    wait_until(|| server.hits() == MAX_CONCURRENT_REQUESTS);

    let queued_x = (MAX_CONCURRENT_REQUESTS as f32) * 40.0 + 20.0;
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        rt.dispatch_pointer(jian_core::gesture::PointerEvent::simple(
            1,
            phase,
            point(queued_x, 20.0),
        ));
    }
    rt.pump(100);
    thread::sleep(Duration::from_millis(30));
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);

    let replacement: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"http.demo",
        "app":{"id":"http.demo","name":"HTTP","version":"1","capabilities":["network"]},
        "state":{"result":{"type":"string","default":""}},
        "children":[{"type":"rectangle","id":"button","x":0,"y":0,"width":100,"height":40}]
    }))
    .unwrap();
    rt.replace_document(replacement).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();

    server.release();
    thread::sleep(Duration::from_millis(150));
    rt.pump(200);
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);
    let queued_path = format!("/hold/{MAX_CONCURRENT_REQUESTS}");
    assert!(!server.paths().iter().any(|path| path == &queued_path));
}

#[test]
fn h09_queued_image_request_canceled_before_send_never_reaches_server() {
    let server = GatedServer::start();
    let resolver = DesktopImageResolver::new();
    let urls: Vec<String> = (0..MAX_CONCURRENT_REQUESTS)
        .map(|index| server.url(&format!("/img/{index}")))
        .collect();
    let mut held: Vec<_> = urls
        .iter()
        .map(|url| Box::pin(resolver.resolve(url)))
        .collect();
    for future in &mut held {
        assert!(poll_once(future).is_none());
    }
    wait_until(|| server.hits() == MAX_CONCURRENT_REQUESTS);

    let queued_url = server.url("/img/queued");
    let mut queued = Box::pin(resolver.resolve(&queued_url));
    assert!(poll_once(&mut queued).is_none());
    drop(queued);
    thread::sleep(Duration::from_millis(30));
    server.release();

    drain_futures(&mut held);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);
    assert!(!server.paths().iter().any(|path| path == "/img/queued"));
}

#[test]
fn h10_host_trust_policy_denies_fetch_and_images_until_authorized() {
    use jian_core::capability::Capability;
    use jian_host_desktop::trust::HostTrustPolicy;

    let server = TestServer::start();
    let mut rt = fetch_doc(
        "network",
        json!({"fetch":{"url": format!("'{}'", server.url("/json")), "into":"$app.result"}}),
    );
    let policy = std::rc::Rc::new(HostTrustPolicy::untrusted());
    let trust: std::rc::Rc<dyn jian_core::capability::CapabilityTrust> = policy.clone();
    rt.set_capability_trust(trust);
    tap(&mut rt);
    for now in 0..20 {
        rt.pump(now * 10);
    }
    thread::sleep(Duration::from_millis(80));
    assert_eq!(server.hits(), 0, "untrusted fetch must make zero requests");
    assert_eq!(rt.state.app_get("result").map(|v| v.0), Some(json!("")));

    assert!(!rt.capabilities.check(Capability::Network, "fetch", 100));
    policy.authorize([Capability::Network]);
    assert!(rt.capabilities.check(Capability::Network, "fetch", 100));
    let mut allowed = fetch_doc(
        "network",
        json!({"fetch":{"url": format!("'{}'", server.url("/json")), "into":"$app.result"}}),
    );
    let trust: std::rc::Rc<dyn jian_core::capability::CapabilityTrust> = policy.clone();
    allowed.set_capability_trust(trust);
    tap(&mut allowed);
    pump_until(&mut allowed, |rt| {
        rt.state
            .app_get("result")
            .is_some_and(|value| value.0 == json!({"ok":true}))
    });
    assert_eq!(server.hits(), 1);

    let image_server = TestServer::start();
    let image_url = image_server.url("/logo.png");
    let (mut denied, denied_key) = image_runtime("network", &image_url);
    let image_policy = std::rc::Rc::new(HostTrustPolicy::untrusted());
    let trust: std::rc::Rc<dyn jian_core::capability::CapabilityTrust> = image_policy.clone();
    denied.set_capability_trust(trust);
    pump_until(&mut denied, |rt| {
        matches!(rt.image_store.state(&denied_key), Some(ImageState::Failed))
    });
    thread::sleep(Duration::from_millis(80));
    denied.pump(999);
    assert_eq!(
        image_server.hits(),
        0,
        "untrusted remote image must make zero requests"
    );
    assert!(denied
        .load_warnings()
        .iter()
        .any(|warning| warning.contains("network capability denied")));

    image_policy.authorize([Capability::Network]);
    let (mut allowed, allowed_key) = image_runtime("network", &image_url);
    let trust: std::rc::Rc<dyn jian_core::capability::CapabilityTrust> = image_policy.clone();
    allowed.set_capability_trust(trust);
    pump_until(&mut allowed, |rt| {
        matches!(
            rt.image_store.state(&allowed_key),
            Some(ImageState::Bytes | ImageState::Registered)
        )
    });
    assert_eq!(image_server.hits(), 1);
}

#[test]
fn h11_hot_reload_added_network_capability_stays_denied_until_authorized() {
    use jian_core::capability::Capability;
    use jian_host_desktop::trust::HostTrustPolicy;

    let server = TestServer::start();
    let action = json!({"fetch":{
        "url": format!("'{}'", server.url("/json")),
        "into":"$app.result"
    }});
    let mut rt = fetch_doc("", action.clone());
    let policy = std::rc::Rc::new(HostTrustPolicy::trusted_local_source([]));
    let trust: std::rc::Rc<dyn jian_core::capability::CapabilityTrust> = policy.clone();
    rt.set_capability_trust(trust);

    // Hot reload adds the network capability declaration in the new document.
    let updated: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"http.demo",
        "app":{"id":"http.demo","name":"HTTP","version":"1","capabilities":["network"]},
        "state":{"result":{"type":"string","default":""},"failed":{"type":"bool","default":false},"continued":{"type":"bool","default":false}},
        "children":[{
            "type":"rectangle","id":"button","x":0,"y":0,"width":100,"height":40,
            "events":{"onTap":[action]}
        }]
    }))
    .unwrap();
    assert_eq!(
        HostTrustPolicy::denied_for_schema(&policy, &updated),
        vec![Capability::Network]
    );
    rt.replace_document(updated).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    tap(&mut rt);
    for now in 0..20 {
        rt.pump(now * 10);
    }
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        server.hits(),
        0,
        "reload-added capability must stay denied until explicit authorization"
    );
    assert_eq!(rt.state.app_get("result").map(|v| v.0), Some(json!("")));

    policy.authorize([Capability::Network]);
    tap(&mut rt);
    pump_until(&mut rt, |rt| {
        rt.state
            .app_get("result")
            .is_some_and(|value| value.0 == json!({"ok":true}))
    });
    assert_eq!(server.hits(), 1);
}

#[test]
fn h12_revoked_fetch_capability_blocks_queued_request_without_future_drop() {
    use jian_core::capability::Capability;
    use jian_host_desktop::trust::HostTrustPolicy;
    use std::rc::Rc;

    let server = GatedServer::start();
    let children: Vec<Value> = (0..=MAX_CONCURRENT_REQUESTS)
        .map(|index| {
            json!({
                "type":"rectangle","id":format!("button-{index}"),
                "x":(index as f32) * 40.0,"y":0.0,"width":40.0,"height":40.0,
                "events":{"onTap":[{
                    "fetch":{
                        "url":format!("'{}'", server.url(&format!("/revoked/{index}"))),
                        "into":"$app.result"
                    }
                }]}
            })
        })
        .collect();
    let schema: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"http.demo",
        "app":{"id":"http.demo","name":"HTTP","version":"1","capabilities":["network"]},
        "state":{"result":{"type":"string","default":""}},
        "children": children
    }))
    .unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    let policy = Rc::new(HostTrustPolicy::trusted_local_source([Capability::Network]));
    rt.network = Rc::new(DesktopNetworkClient::with_trust_policy(&policy));
    let trust: Rc<dyn jian_core::capability::CapabilityTrust> = policy.clone();
    rt.set_capability_trust(trust);
    rt.build_layout((400.0, 100.0)).unwrap();
    rt.rebuild_spatial();

    for index in 0..MAX_CONCURRENT_REQUESTS {
        let x = (index as f32) * 40.0 + 20.0;
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            rt.dispatch_pointer(jian_core::gesture::PointerEvent::simple(
                1,
                phase,
                point(x, 20.0),
            ));
        }
        rt.pump((index as u64 + 1) * 10);
    }
    wait_until(|| server.hits() == MAX_CONCURRENT_REQUESTS);

    let queued_x = (MAX_CONCURRENT_REQUESTS as f32) * 40.0 + 20.0;
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        rt.dispatch_pointer(jian_core::gesture::PointerEvent::simple(
            1,
            phase,
            point(queued_x, 20.0),
        ));
    }
    rt.pump(100);
    thread::sleep(Duration::from_millis(30));
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);

    // Revoke while the queued request's future is still alive.
    policy.revoke(Capability::Network);
    assert!(!rt.capabilities.check(Capability::Network, "fetch", 100));
    server.release();
    thread::sleep(Duration::from_millis(150));
    rt.pump(200);
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);
    let queued_path = format!("/revoked/{MAX_CONCURRENT_REQUESTS}");
    assert!(!server.paths().iter().any(|path| path == &queued_path));
}

#[test]
fn h13_revoked_image_capability_blocks_queued_image_without_future_drop() {
    use jian_core::capability::Capability;
    use jian_host_desktop::trust::HostTrustPolicy;
    use std::rc::Rc;

    let server = GatedServer::start();
    let policy = Rc::new(HostTrustPolicy::trusted_local_source([Capability::Network]));
    let resolver = DesktopImageResolver::with_trust_policy(&policy);
    let held_urls: Vec<String> = (0..MAX_CONCURRENT_REQUESTS)
        .map(|index| server.url(&format!("/img-revoked/{index}")))
        .collect();
    let mut held: Vec<_> = held_urls
        .iter()
        .map(|url| Box::pin(resolver.resolve(url)))
        .collect();
    for future in &mut held {
        assert!(poll_once(future).is_none());
    }
    wait_until(|| server.hits() == MAX_CONCURRENT_REQUESTS);

    let queued_url = server.url("/img-revoked/queued");
    let mut queued = Box::pin(resolver.resolve(&queued_url));
    assert!(poll_once(&mut queued).is_none());
    thread::sleep(Duration::from_millis(30));
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);

    // Revoke while the queued future is still alive; release held workers so
    // one dequeues the queued job and re-checks the trust policy before send.
    policy.revoke(Capability::Network);
    server.release();
    drain_futures(&mut held);
    let started = Instant::now();
    let result = loop {
        if let Some(result) = poll_once(&mut queued) {
            break result;
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "queued image must complete with a rejection after release"
        );
        thread::sleep(Duration::from_millis(10));
    };
    assert!(
        result
            .as_ref()
            .is_err_and(|error| error.contains("network capability denied")),
        "queued image should be denied: {result:?}"
    );
    thread::sleep(Duration::from_millis(100));
    assert_eq!(server.hits(), MAX_CONCURRENT_REQUESTS);
    assert!(!server
        .paths()
        .iter()
        .any(|path| path == "/img-revoked/queued"));
}

fn image_runtime(capabilities: &str, path: &str) -> (Runtime, String) {
    let server_url_holder = path.to_owned();
    let schema: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"image.demo",
        "app":{"id":"image.demo","name":"Image","version":"1","capabilities":json!(capabilities_value(capabilities))},
        "children":[
            {"type":"image","id":"hero","src": server_url_holder, "width":40,"height":40}
        ]
    }))
    .unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    rt.image_resolver = std::rc::Rc::new(DesktopImageResolver::new());
    rt.build_layout((200.0, 100.0)).unwrap();
    (rt, path.to_owned())
}

#[test]
fn h05_remote_image_loads_under_same_policy_and_permission_gate() {
    let server = TestServer::start();
    let url = server.url("/logo.png");
    let (mut rt, key) = image_runtime("network", &url);
    pump_until(&mut rt, |rt| {
        matches!(
            rt.image_store.state(&key),
            Some(ImageState::Bytes | ImageState::Registered)
        )
    });
    assert!(server.hits() >= 1);

    let (mut denied, denied_key) = image_runtime("", &url);
    pump_until(&mut denied, |rt| {
        matches!(rt.image_store.state(&denied_key), Some(ImageState::Failed))
    });
    thread::sleep(Duration::from_millis(100));
    denied.pump(999);
    assert_eq!(
        server.hits(),
        1,
        "permission denial must happen before first image request"
    );
    assert!(denied
        .load_warnings()
        .iter()
        .any(|warning| warning.contains("network capability denied")));

    let missing_url = server.url("/missing.png");
    let (mut missing, missing_key) = image_runtime("network", &missing_url);
    pump_until(&mut missing, |rt| {
        matches!(rt.image_store.state(&missing_key), Some(ImageState::Failed))
    });
}

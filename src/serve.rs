use std::collections::HashMap;
use std::fmt::Write as _;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Result};
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{watch, Mutex};

use crate::adb::Adb;
use crate::cli::{parse_model_slug, validate_audio_sources, MicSource, ServeArgs, SpeedTier};
use crate::reconnect::{ConnectionKind, ReconnectPolicy, StreamTier};
use crate::scrcpy::ScrcpyConfig;
use crate::session::{ActiveSession, SessionLease, SessionRegistry};
use crate::skydive::{run_session, ActionLogEntry, SessionOptions, SessionSummary};

#[derive(Clone)]
struct AppState {
    adb: Adb,
    default_serial: Option<String>,
    scrcpy: ScrcpyConfig,
    reasoning: String,
    speed: SpeedTier,
    model: Option<String>,
    sd_url: String,
    auth_file: PathBuf,
    secure_hint: bool,
    restore_clipboard: bool,
    uiautomator: bool,
    phone_audio: bool,
    mic: MicSource,
    registry: SessionRegistry,
    device_locks: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
}

#[derive(Debug, Deserialize)]
struct TaskRequest {
    text: String,
    #[serde(default)]
    serial: Option<String>,
    #[serde(default = "default_wait_ms")]
    wait_ms: u64,
    #[serde(default)]
    speed: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    mic: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StopRequest {
    #[serde(default)]
    serial: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NotificationsQuery {
    #[serde(default)]
    serial: Option<String>,
    #[serde(default = "default_include_ongoing")]
    include_ongoing: bool,
    #[serde(default)]
    package: Option<String>,
}

fn default_wait_ms() -> u64 {
    30_000
}

fn default_include_ongoing() -> bool {
    true
}

#[derive(Debug, Serialize)]
struct TaskResponse {
    serial: String,
    summary: Option<SessionSummary>,
    actions: Vec<ActionLogEntry>,
    /// `true` when the outer `wait_ms` deadline elapsed (HTTP 504). A session that hits
    /// its own in-session budget completes with HTTP 200 and `stop_reason="max_duration"`.
    timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

const TIMEOUT_TEARDOWN_GRACE: Duration = Duration::from_secs(3);

#[derive(Debug)]
enum TaskEnd {
    Completed(SessionSummary),
    Failed(anyhow::Error),
    TimedOut(Option<SessionSummary>),
}

/// Bounds `session` by `wait`. If the deadline elapses, signals `stop_tx` so scrcpy and
/// the peer unwind cleanly, and waits at most `grace` for the final summary before
/// dropping the session future.
async fn run_bounded_session<F>(
    session: F,
    wait: Duration,
    grace: Duration,
    stop_tx: &watch::Sender<bool>,
) -> TaskEnd
where
    F: Future<Output = Result<SessionSummary>>,
{
    tokio::pin!(session);
    match tokio::time::timeout(wait, &mut session).await {
        Ok(Ok(sum)) => TaskEnd::Completed(sum),
        Ok(Err(err)) => TaskEnd::Failed(err),
        Err(_) => {
            stop_tx.send_replace(true);
            match tokio::time::timeout(grace, &mut session).await {
                Ok(Ok(mut sum)) => {
                    sum.stop_reason = "timeout".to_owned();
                    TaskEnd::TimedOut(Some(sum))
                }
                Ok(Err(_)) | Err(_) => TaskEnd::TimedOut(None),
            }
        }
    }
}

fn terminal_summary(stop_reason: &str) -> SessionSummary {
    SessionSummary {
        stop_reason: stop_reason.to_owned(),
        ..Default::default()
    }
}

/// Tokens must round-trip unambiguously inside an `Authorization: Bearer <token>` header:
/// non-empty visible ASCII (`0x21..=0x7E`), no whitespace, control bytes, or non-ASCII.
pub fn is_valid_serve_token(raw: &str) -> bool {
    !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_graphic())
}

fn generate_ephemeral_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(64);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn token_digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn constant_time_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= std::hint::black_box(*x ^ *y);
    }
    std::hint::black_box(diff) == 0
}

/// Parses an RFC 7235 `Authorization` header value carrying a Bearer credential.
/// The scheme is case-insensitive and separated by `1*SP`; the credential must be a
/// valid token with no leading tab, embedded space, or trailing whitespace.
fn bearer_credential(raw: &str) -> Option<&str> {
    let (scheme, rest) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let credential = rest.trim_start_matches(' ');
    is_valid_serve_token(credential).then_some(credential)
}

fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

/// Which IP-literal `Host` / `Origin` authorities are accepted for this listener.
/// Domain names (other than literal `localhost`) are never accepted, defeating DNS
/// rebinding regardless of bind address; Bearer auth still gates every stateful route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostPolicy {
    /// Bound to loopback: only `localhost` and loopback IP literals (`127.0.0.0/8`, `::1`,
    /// IPv4-mapped loopback).
    LoopbackOnly,
    /// Bound to a non-loopback or unspecified address (`0.0.0.0`, `[::]`, LAN IP): also
    /// allow syntactically valid non-loopback IP literals so LAN clients can connect by IP.
    AnyIpLiteral,
}

impl HostPolicy {
    fn for_bind_addr(addr: SocketAddr) -> Self {
        if is_loopback_ip(addr.ip()) {
            Self::LoopbackOnly
        } else {
            Self::AnyIpLiteral
        }
    }

    fn allows_ip(self, ip: IpAddr) -> bool {
        match self {
            Self::LoopbackOnly => is_loopback_ip(ip),
            Self::AnyIpLiteral => true,
        }
    }
}

fn valid_port(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 5
        && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u16>().is_ok()
}

/// Validates a `Host`-style authority (`host [ ":" port ]`). Accepts only `localhost`
/// (case-insensitive, with an optional single trailing DNS root dot) and strict IP
/// literals permitted by `policy`. Rejects domain names, userinfo (`@`), whitespace,
/// IPv6 zone IDs, unbracketed IPv6, malformed brackets, non-decimal/short IPv4 forms
/// (integer, hex, octal, `127.1`), and invalid ports.
fn host_authority_allowed(raw: &str, policy: HostPolicy) -> bool {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_graphic()) || raw.contains('@') {
        return false;
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let Some((inside, after)) = rest.split_once(']') else {
            return false;
        };
        if inside.is_empty() || inside.contains(['%', '[']) {
            return false;
        }
        let Ok(v6) = inside.parse::<Ipv6Addr>() else {
            return false;
        };
        let port_ok = after.is_empty() || after.strip_prefix(':').is_some_and(valid_port);
        return port_ok && policy.allows_ip(IpAddr::V6(v6));
    }
    if raw.contains(['[', ']']) {
        return false;
    }
    let (host, port_ok) = match raw.split_once(':') {
        Some((h, p)) => (h, valid_port(p)),
        None => (raw, true),
    };
    if !port_ok || host.is_empty() {
        return false;
    }
    let normalized = host.strip_suffix('.').unwrap_or(host);
    if normalized.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<Ipv4Addr>() {
        Ok(v4) => policy.allows_ip(IpAddr::V4(v4)),
        Err(_) => false,
    }
}

/// Validates a browser `Origin` header (`http://` or `https://` plus an allowed authority).
/// `Origin: null`, opaque schemes, paths, queries, and multi-origin lists are rejected.
fn origin_allowed(raw: &str, policy: HostPolicy) -> bool {
    let Some((scheme, authority)) = raw.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    host_authority_allowed(authority, policy)
}

enum SingleHeader<'a> {
    Missing,
    Value(&'a str),
    Invalid,
}

fn single_header(headers: &HeaderMap, name: HeaderName) -> SingleHeader<'_> {
    let mut values = headers.get_all(name).iter();
    let Some(first) = values.next() else {
        return SingleHeader::Missing;
    };
    if values.next().is_some() {
        return SingleHeader::Invalid;
    }
    match first.to_str() {
        Ok(s) => SingleHeader::Value(s),
        Err(_) => SingleHeader::Invalid,
    }
}

#[derive(Clone)]
struct ServeGuard {
    token_sha256: [u8; 32],
    host_policy: HostPolicy,
}

impl ServeGuard {
    fn new(token: &str, bind_addr: SocketAddr) -> Self {
        Self {
            token_sha256: token_digest(token),
            host_policy: HostPolicy::for_bind_addr(bind_addr),
        }
    }
}

/// Applied to every route (including `/healthz` and unknown paths) so DNS-rebound or
/// cross-site browser requests are refused before routing.
async fn guard_host_and_origin(
    State(guard): State<ServeGuard>,
    req: Request,
    next: Next,
) -> Response {
    let headers = req.headers();
    let host_ok = match single_header(headers, header::HOST) {
        SingleHeader::Value(host) => host_authority_allowed(host, guard.host_policy),
        SingleHeader::Missing | SingleHeader::Invalid => false,
    };
    if !host_ok {
        return (StatusCode::FORBIDDEN, "Host header not allowed").into_response();
    }
    let origin_ok = match single_header(headers, header::ORIGIN) {
        SingleHeader::Missing => true,
        SingleHeader::Value(origin) => origin_allowed(origin, guard.host_policy),
        SingleHeader::Invalid => false,
    };
    if !origin_ok {
        return (StatusCode::FORBIDDEN, "Origin not allowed").into_response();
    }
    next.run(req).await
}

async fn require_bearer_token(
    State(guard): State<ServeGuard>,
    req: Request,
    next: Next,
) -> Response {
    let authorized = match single_header(req.headers(), header::AUTHORIZATION) {
        SingleHeader::Value(value) => bearer_credential(value)
            .is_some_and(|given| constant_time_eq_32(&token_digest(given), &guard.token_sha256)),
        SingleHeader::Missing | SingleHeader::Invalid => false,
    };
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer realm=\"skyphone\"")],
            "valid Bearer token required",
        )
            .into_response();
    }
    next.run(req).await
}

fn build_router(state: AppState, guard: ServeGuard) -> Router {
    let protected = Router::new()
        .route("/v1/sessions", get(list_sessions))
        .route("/v1/notifications", get(handle_notifications))
        .route("/v1/tasks", post(handle_task))
        .route("/stop", post(handle_stop))
        .route_layer(middleware::from_fn_with_state(
            guard.clone(),
            require_bearer_token,
        ));
    Router::new()
        .route(
            "/healthz",
            get(|| async { Json(serde_json::json!({"ok": true})) }),
        )
        .merge(protected)
        .layer(middleware::from_fn_with_state(guard, guard_host_and_origin))
        .with_state(state)
}

pub async fn serve(adb: Adb, args: ServeArgs, auth_file: PathBuf, sd_url: String) -> Result<()> {
    let (token, token_generated) = match args.token.as_deref() {
        Some(t) => {
            if !is_valid_serve_token(t) {
                bail!(
                    "invalid serve API token: must be non-empty printable ASCII without whitespace"
                );
            }
            (t.to_owned(), false)
        }
        None => (generate_ephemeral_token(), true),
    };
    let tier = StreamTier::default_for(
        args.device
            .as_deref()
            .map(ConnectionKind::from_serial)
            .unwrap_or(ConnectionKind::Usb),
    );
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = AppState {
        adb,
        default_serial: args.device,
        scrcpy: ScrcpyConfig {
            max_long_edge: args.max_long_edge,
            fps: args.fps.unwrap_or(tier.fps),
            bitrate: args.bitrate.unwrap_or(tier.bitrate),
            display_id: args.display,
            video_codec: args.video_codec,
            video_encoder: args.video_encoder,
            phone_audio: args.phone_audio,
            phone_mic: args.mic == MicSource::Phone,
            keep_active: false,
        },
        reasoning: args.reasoning.as_str().to_owned(),
        speed: args.speed,
        model: args.model,
        sd_url,
        auth_file,
        secure_hint: args.secure_hint,
        restore_clipboard: !args.no_clipboard_restore,
        uiautomator: args.uiautomator,
        phone_audio: args.phone_audio,
        mic: args.mic,
        registry: SessionRegistry::new(),
        device_locks: Arc::new(Mutex::new(HashMap::new())),
        shutdown_rx,
    };
    let listener = tokio::net::TcpListener::bind(args.addr).await?;
    let local_addr = listener.local_addr()?;
    let app = build_router(state.clone(), ServeGuard::new(&token, local_addr));
    if !is_loopback_ip(local_addr.ip()) {
        eprintln!(
            "warning: skyphone serve is bound to non-loopback address {local_addr}; \
             keep the Bearer token secret and restrict network access with a firewall"
        );
    }
    println!("skyphone serve listening on http://{local_addr}");
    if token_generated {
        println!(
            "skyphone serve API token for this run (send as 'Authorization: Bearer <token>'): {token}"
        );
    }
    let shutdown = crate::signal::shutdown_future().await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let kind = shutdown.await;
            tracing::info!("received {kind:?}; shutting down HTTP server");
            shutdown_tx.send_replace(true);
            state.registry.stop(None).await;
        })
        .await?;
    Ok(())
}

async fn list_sessions(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({"sessions": state.registry.list().await}))
}

async fn handle_notifications(
    State(state): State<AppState>,
    Query(query): Query<NotificationsQuery>,
) -> std::result::Result<Json<serde_json::Value>, (StatusCode, String)> {
    let serial = state
        .adb
        .select_serial(query.serial.as_deref().or(state.default_serial.as_deref()))
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let notifications = crate::notifications::read_notifications(
        &state.adb,
        &serial,
        query.include_ongoing,
        query.package.as_deref(),
    )
    .await
    .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::json!({
        "serial": serial,
        "notifications": notifications,
    })))
}

async fn handle_stop(
    State(state): State<AppState>,
    body: Option<Json<StopRequest>>,
) -> Json<serde_json::Value> {
    let serial = body.and_then(|b| b.0.serial);
    let stopped = state.registry.stop(serial.as_deref()).await;
    Json(serde_json::json!({"stopped": stopped}))
}

async fn handle_task(
    State(state): State<AppState>,
    Json(req): Json<TaskRequest>,
) -> std::result::Result<(StatusCode, Json<TaskResponse>), (StatusCode, String)> {
    if req.text.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "`text` must not be empty".to_owned(),
        ));
    }
    let speed = match req.speed.as_deref() {
        Some(raw) => SpeedTier::parse_opt(raw).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                format!("invalid speed '{raw}' (expected 'default' or 'ultrafast')"),
            )
        })?,
        None => state.speed,
    };
    let model = match req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(parse_model_slug(raw).map_err(|e| (StatusCode::BAD_REQUEST, e))?),
        None => state.model.clone(),
    };
    let mic = resolve_task_mic(req.mic.as_deref(), state.mic, state.phone_audio)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    crate::auth::ensure_valid_credentials(&state.auth_file, crate::auth::DEFAULT_TOKEN_URL)
        .await
        .map_err(|e| (StatusCode::UNAUTHORIZED, format!("{e:#}")))?;
    let serial = state
        .adb
        .select_serial(req.serial.as_deref().or(state.default_serial.as_deref()))
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    // Per-serial mutex allows concurrent sessions across different devices while serializing per device.
    let dev_lock = {
        let mut locks = state.device_locks.lock().await;
        locks
            .entry(serial.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    };
    let mut shutdown_rx = state.shutdown_rx.clone();
    let _guard = tokio::select! {
        _ = shutdown_rx.wait_for(|stop| *stop) => {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "server is shutting down".to_owned(),
            ));
        }
        guard = dev_lock.lock() => guard,
    };

    let mut scrcpy = state.scrcpy;
    let tier = StreamTier::default_for(ConnectionKind::from_serial(&serial));
    scrcpy.fps = tier.fps;
    scrcpy.bitrate = tier.bitrate;
    scrcpy.phone_mic = mic == MicSource::Phone;
    let log = Arc::new(Mutex::new(Vec::new()));
    let (stx, srx) = tokio::sync::watch::channel(false);
    let (ctx, crx) = tokio::sync::watch::channel(None);
    let (itx, _irx) = tokio::sync::mpsc::unbounded_channel();
    let summary_slot = Arc::new(Mutex::new(SessionSummary::default()));
    if *state.shutdown_rx.borrow() {
        stx.send_replace(true);
    }
    let active = Arc::new(ActiveSession::new(
        serial.clone(),
        itx,
        crx,
        crate::geometry::GeometryTracker::new(crate::geometry::GeometrySnapshot::passthrough(
            480, 1056,
        )),
        stx.clone(),
        summary_slot,
    ));
    state.registry.insert(&serial, Arc::clone(&active)).await;
    let lease = SessionLease::new(state.registry.clone(), active);

    let opts = SessionOptions {
        adb: state.adb.clone(),
        serial: serial.clone(),
        scrcpy,
        platform: "macos".to_owned(),
        reasoning: state.reasoning.clone(),
        speed,
        model,
        text: Some(req.text),
        voice: false,
        mic,
        interactive_stdin: false,
        sd_url: state.sd_url.clone(),
        auth_file: state.auth_file.clone(),
        action_log: Some(Arc::clone(&log)),
        secure_hint: state.secure_hint,
        restore_clipboard: state.restore_clipboard,
        once: true,
        max_duration: Some(req.wait_ms as f64 / 1000.0),
        reconnect_policy: ReconnectPolicy::ScrcpyOnly,
        max_retries: 3,
        adaptive_bitrate: true,
        codec_fallback: true,
        uiautomator: state.uiautomator,
        phone_audio: state.phone_audio,
        instruction_rx: None,
        stop_rx: Some(srx),
        voice_rx: None,
        shared_control: Some(ctx),
        shared_geometry: None,
        restore_display_sleep: true,
        observer: None,
    };
    let wait = Duration::from_millis(req.wait_ms.clamp(1_000, 300_000));
    let end = run_bounded_session(run_session(opts), wait, TIMEOUT_TEARDOWN_GRACE, &stx).await;
    let (status, summary, timed_out, error, recorded) = match end {
        TaskEnd::Completed(sum) => (StatusCode::OK, Some(sum.clone()), false, None, sum),
        TaskEnd::Failed(err) => (
            StatusCode::OK,
            None,
            false,
            Some(format!("{err:#}")),
            terminal_summary("error"),
        ),
        TaskEnd::TimedOut(sum) => (
            StatusCode::GATEWAY_TIMEOUT,
            sum.clone(),
            true,
            Some(format!(
                "task did not finish within wait_ms={}",
                req.wait_ms
            )),
            sum.unwrap_or_else(|| terminal_summary("timeout")),
        ),
    };
    lease.finish(recorded).await;
    let actions = log.lock().await.clone();
    Ok((
        status,
        Json(TaskResponse {
            serial,
            summary,
            actions,
            timed_out,
            error,
        }),
    ))
}

pub fn resolve_task_mic(
    raw: Option<&str>,
    default: MicSource,
    phone_audio: bool,
) -> std::result::Result<MicSource, String> {
    let mic = match raw {
        Some(value) => MicSource::parse_opt(value)
            .ok_or_else(|| format!("invalid mic '{value}' (expected 'computer' or 'phone')"))?,
        None => default,
    };
    validate_audio_sources(mic, phone_audio)?;
    Ok(mic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_mic_uses_server_default_and_validates_override() {
        assert_eq!(
            resolve_task_mic(None, MicSource::Phone, false).unwrap(),
            MicSource::Phone
        );
        assert_eq!(
            resolve_task_mic(Some("computer"), MicSource::Phone, true).unwrap(),
            MicSource::Computer
        );
        assert_eq!(
            resolve_task_mic(Some("phone"), MicSource::Computer, false).unwrap(),
            MicSource::Phone
        );
        let bad = resolve_task_mic(Some("usb"), MicSource::Computer, false).unwrap_err();
        assert!(bad.contains("invalid mic 'usb'"));
        let conflict = resolve_task_mic(Some("phone"), MicSource::Computer, true).unwrap_err();
        assert!(conflict.contains("cannot be used together"));

        let req: TaskRequest =
            serde_json::from_str(r#"{"text":"open settings","mic":"phone","wait_ms":1000}"#)
                .unwrap();
        assert_eq!(req.mic.as_deref(), Some("phone"));
    }

    #[tokio::test]
    async fn bounded_session_distinguishes_completion_failure_and_timeout() {
        let (stx, _srx) = watch::channel(false);

        let ok_sum = SessionSummary {
            stop_reason: "computer_stop".to_owned(),
            actions_executed: 2,
            ..Default::default()
        };
        let expected = ok_sum.clone();
        let end = run_bounded_session(
            async move { Ok(ok_sum) },
            Duration::from_secs(1),
            Duration::from_millis(50),
            &stx,
        )
        .await;
        match end {
            TaskEnd::Completed(sum) => assert_eq!(sum.stop_reason, expected.stop_reason),
            other => panic!("expected Completed, got {other:?}"),
        }
        assert!(!*stx.borrow());

        let end = run_bounded_session(
            async { Err(anyhow::anyhow!("handshake forbidden")) },
            Duration::from_secs(1),
            Duration::from_millis(50),
            &stx,
        )
        .await;
        match end {
            TaskEnd::Failed(err) => assert!(err.to_string().contains("handshake forbidden")),
            other => panic!("expected Failed, got {other:?}"),
        }
        assert!(!*stx.borrow());
    }

    #[tokio::test]
    async fn bounded_session_timeout_signals_stop_and_keeps_unwound_stats() {
        let (stx, mut srx) = watch::channel(false);
        let end = run_bounded_session(
            async move {
                srx.wait_for(|stop| *stop).await.unwrap();
                Ok(SessionSummary {
                    frames_received: 42,
                    actions_executed: 5,
                    stop_reason: "stopped".to_owned(),
                    ..Default::default()
                })
            },
            Duration::from_millis(30),
            Duration::from_secs(1),
            &stx,
        )
        .await;
        assert!(*stx.borrow());
        match end {
            TaskEnd::TimedOut(Some(sum)) => {
                assert_eq!(sum.stop_reason, "timeout");
                assert_eq!(sum.frames_received, 42);
                assert_eq!(sum.actions_executed, 5);
            }
            other => panic!("expected TimedOut(Some), got {other:?}"),
        }
    }

    #[tokio::test]
    async fn bounded_session_timeout_gives_up_after_grace_when_session_hangs() {
        let (stx, _srx) = watch::channel(false);
        let started = std::time::Instant::now();
        let end = run_bounded_session(
            std::future::pending::<Result<SessionSummary>>(),
            Duration::from_millis(20),
            Duration::from_millis(40),
            &stx,
        )
        .await;
        assert!(*stx.borrow());
        assert!(matches!(end, TaskEnd::TimedOut(None)), "got {end:?}");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn notifications_query_defaults_to_include_ongoing() {
        let empty: NotificationsQuery = serde_json::from_str("{}").unwrap();
        assert!(empty.include_ongoing);
        assert_eq!(empty.serial, None);
        assert_eq!(empty.package, None);

        let custom: NotificationsQuery = serde_json::from_str(
            r#"{"serial":"<device-serial>","include_ongoing":false,"package":"wechat"}"#,
        )
        .unwrap();
        assert_eq!(custom.serial.as_deref(), Some("<device-serial>"));
        assert!(!custom.include_ongoing);
        assert_eq!(custom.package.as_deref(), Some("wechat"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn handle_notifications_returns_parsed_active_items() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let fake_adb = tmp.path().join("adb");
        std::fs::write(
            &fake_adb,
            r#"#!/bin/sh
if [ "$1" = "devices" ]; then
  printf 'List of devices attached\n<device-serial> device\n'
  exit 0
fi
if [ "$4" = "dumpsys notification --noredact" ]; then
  cat <<'EOF'
Current Notification Manager state:
  Notification List:
    NotificationRecord(0x01: pkg=com.sankuai.meituan user=UserHandle{0} id=7 tag=null key=0|com.sankuai.meituan|7|null|10007: Notification(channel=delivery flags=0x10))
      when=1735000300000
      extras={
        android.title=String (外卖已送达)
        android.text=String (请凭取餐码 42 取餐)
      }
EOF
  exit 0
fi
exit 1
"#,
        )
        .unwrap();
        std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();

        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = AppState {
            adb: Adb::new(fake_adb),
            default_serial: Some("<device-serial>".to_owned()),
            scrcpy: ScrcpyConfig::default(),
            reasoning: "low".to_owned(),
            speed: SpeedTier::Default,
            model: None,
            sd_url: "http://127.0.0.1:1".to_owned(),
            auth_file: tmp.path().join("auth.json"),
            secure_hint: true,
            restore_clipboard: true,
            uiautomator: false,
            phone_audio: false,
            mic: MicSource::Computer,
            registry: SessionRegistry::new(),
            device_locks: Arc::new(Mutex::new(HashMap::new())),
            shutdown_rx,
        };

        let Json(body) = handle_notifications(
            State(state),
            Query(NotificationsQuery {
                serial: None,
                include_ongoing: true,
                package: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(body["serial"], "<device-serial>");
        let arr = body["notifications"].as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["package"], "com.sankuai.meituan");
        assert_eq!(arr[0]["app_name"], "美团 (Meituan)");
        assert_eq!(arr[0]["title"], "外卖已送达");
        assert_eq!(arr[0]["text"], "请凭取餐码 42 取餐");
    }

    fn test_state() -> AppState {
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        AppState {
            adb: Adb::new(PathBuf::from("adb")),
            default_serial: None,
            scrcpy: ScrcpyConfig::default(),
            reasoning: "low".to_owned(),
            speed: SpeedTier::Default,
            model: None,
            sd_url: "http://127.0.0.1:1".to_owned(),
            auth_file: PathBuf::from("auth.json"),
            secure_hint: false,
            restore_clipboard: true,
            uiautomator: false,
            phone_audio: false,
            mic: MicSource::Computer,
            registry: SessionRegistry::new(),
            device_locks: Arc::new(Mutex::new(HashMap::new())),
            shutdown_rx,
        }
    }

    #[test]
    fn host_policy_tracks_bind_address() {
        let cases = [
            ("127.0.0.1:8787", HostPolicy::LoopbackOnly),
            ("127.42.0.9:8787", HostPolicy::LoopbackOnly),
            ("[::1]:8787", HostPolicy::LoopbackOnly),
            ("[::ffff:127.0.0.1]:8787", HostPolicy::LoopbackOnly),
            ("0.0.0.0:8787", HostPolicy::AnyIpLiteral),
            ("[::]:8787", HostPolicy::AnyIpLiteral),
            ("192.168.1.50:8787", HostPolicy::AnyIpLiteral),
        ];
        for (raw, expected) in cases {
            let addr: SocketAddr = raw.parse().unwrap();
            assert_eq!(HostPolicy::for_bind_addr(addr), expected, "{raw}");
        }
    }

    #[test]
    fn host_authority_accepts_localhost_and_permitted_ip_literals() {
        let loopback = HostPolicy::LoopbackOnly;
        for host in [
            "localhost",
            "LOCALHOST",
            "LocalHost:8787",
            "localhost.",
            "LOCALHOST.:8787",
            "127.0.0.1",
            "127.0.0.1:8787",
            "127.1.2.3:8787",
            "127.0.0.1:0",
            "127.0.0.1:65535",
            "[::1]",
            "[::1]:8787",
            "[0:0:0:0:0:0:0:1]:8787",
            "[::ffff:127.0.0.1]:8787",
        ] {
            assert!(
                host_authority_allowed(host, loopback),
                "expected {host:?} to be allowed on loopback bind"
            );
        }

        let any_ip = HostPolicy::AnyIpLiteral;
        for host in [
            "localhost:8787",
            "127.0.0.1:8787",
            "[::1]:8787",
            "192.168.1.10:8787",
            "10.0.0.5",
            "[2001:db8::1]:8787",
            "[fe80::1]:8787",
        ] {
            assert!(
                host_authority_allowed(host, any_ip),
                "expected {host:?} to be allowed on non-loopback bind"
            );
        }
    }

    #[test]
    fn host_authority_rejects_rebinding_domains_and_malformed_inputs() {
        let loopback = HostPolicy::LoopbackOnly;
        for host in [
            "",
            ":8787",
            "127.0.0.1:",
            "[::1]:",
            "evil.example",
            "evil.example:8787",
            "localhost.evil.example",
            "localhost.evil.example:8787",
            "localhost.localdomain",
            "127.0.0.1.nip.io",
            "127.0.0.1.nip.io:8787",
            "localhost..",
            "127.0.0.1.",
            "2130706433",
            "2130706433:8787",
            "0x7f000001",
            "0x7f.0.0.1",
            "0177.0.0.1",
            "127.1",
            "127.0.1",
            "127.0.0.1:65536",
            "127.0.0.1:+8787",
            "::1",
            "::1:8787",
            "[::1",
            "[::1:8787",
            "[::1]extra",
            "[::1]:abc",
            "[::1]:+80",
            "[::1]:99999",
            "[::1]:8787:90",
            "[[::1]]",
            "[::1]]",
            "[]",
            "[localhost]",
            "[127.0.0.1]",
            "[fe80::1%25lo0]",
            "[fe80::1%lo0]:8787",
            "user@127.0.0.1",
            "127.0.0.1@evil.example",
            "evil.example@127.0.0.1:8787",
            " 127.0.0.1",
            "127.0.0.1 ",
            "127.0.0.1 :8787",
            "127.0.0.1:8787\t",
            "127.0.0.1]",
            "0.0.0.0:8787",
            "[::]:8787",
            "192.168.1.10:8787",
            "10.0.0.1",
            "[2001:db8::1]:8787",
            "[::ffff:192.168.1.10]:8787",
        ] {
            assert!(
                !host_authority_allowed(host, loopback),
                "expected {host:?} to be rejected on loopback bind"
            );
        }

        let any_ip = HostPolicy::AnyIpLiteral;
        for host in [
            "evil.example:8787",
            "localhost.evil.example",
            "192.168.1.10.nip.io:8787",
            "[fe80::1%25eth0]:8787",
            "user@192.168.1.10",
            "3232235522:8787",
            "192.168.1",
        ] {
            assert!(
                !host_authority_allowed(host, any_ip),
                "expected {host:?} to be rejected even on non-loopback bind"
            );
        }
    }

    #[test]
    fn origin_validation_blocks_cross_site_opaque_and_malformed_origins() {
        let loopback = HostPolicy::LoopbackOnly;
        for origin in [
            "http://localhost",
            "https://localhost:3000",
            "HTTP://LOCALHOST.:5173",
            "http://127.0.0.1:5173",
            "https://[::1]:8443",
            "http://[::ffff:127.0.0.1]:3000",
        ] {
            assert!(
                origin_allowed(origin, loopback),
                "expected origin {origin:?} to be allowed"
            );
        }

        for origin in [
            "",
            "null",
            "https://evil.example",
            "http://localhost.evil.example:3000",
            "http://127.0.0.1.nip.io:3000",
            "http://192.168.1.10:3000",
            "http://2130706433:3000",
            "http://127.0.0.1:3000/",
            "http://127.0.0.1:3000/path",
            "http://127.0.0.1?a=b",
            "http://user@127.0.0.1:3000",
            "ftp://127.0.0.1:3000",
            "chrome-extension://abcdef",
            "http://localhost:3000 https://evil.example",
            "http://127.0.0.1:3000 ",
        ] {
            assert!(
                !origin_allowed(origin, loopback),
                "expected origin {origin:?} to be rejected"
            );
        }

        assert!(origin_allowed(
            "http://192.168.1.10:3000",
            HostPolicy::AnyIpLiteral
        ));
        assert!(!origin_allowed(
            "https://evil.example",
            HostPolicy::AnyIpLiteral
        ));
    }

    #[test]
    fn bearer_token_parsing_and_constant_time_digest_match() {
        for valid in ["abc123", "tok_-.~+/=", "A"] {
            assert!(is_valid_serve_token(valid), "{valid:?}");
        }
        for invalid in ["", " ", " a", "a ", "a b", "a\tb", "a\r\nb", "café"] {
            assert!(!is_valid_serve_token(invalid), "{invalid:?}");
        }

        assert_eq!(
            bearer_credential("Bearer secret-token"),
            Some("secret-token")
        );
        assert_eq!(
            bearer_credential("bearer secret-token"),
            Some("secret-token")
        );
        assert_eq!(
            bearer_credential("BEARER secret-token"),
            Some("secret-token")
        );
        assert_eq!(
            bearer_credential("BeArEr   secret-token"),
            Some("secret-token")
        );
        for bad in [
            "",
            "Bearer",
            "Bearer ",
            "Bearer   ",
            "Bearer secret-token ",
            "Bearer\tsecret-token",
            "Bearer \tsecret-token",
            "Bearer secret-token extra",
            "Basic secret-token",
            "secret-token",
        ] {
            assert_eq!(bearer_credential(bad), None, "expected {bad:?} rejected");
        }

        let expected = token_digest("correct-token-value");
        assert!(constant_time_eq_32(
            &token_digest("correct-token-value"),
            &expected
        ));
        for wrong in [
            "",
            "correct-token-valu",
            "correct-token-value-extra",
            "Correct-token-value",
            "wrong-token",
        ] {
            assert!(!constant_time_eq_32(&token_digest(wrong), &expected));
        }
    }

    #[test]
    fn ephemeral_token_has_expected_length_charset_and_uniqueness() {
        let a = generate_ephemeral_token();
        let b = generate_ephemeral_token();
        assert_eq!(a.len(), 64);
        assert!(a
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert!(is_valid_serve_token(&a));
        assert_ne!(a, b);
    }

    #[test]
    fn single_header_rejects_duplicates_and_non_utf8() {
        let mut headers = HeaderMap::new();
        assert!(matches!(
            single_header(&headers, header::HOST),
            SingleHeader::Missing
        ));
        headers.append(header::HOST, "127.0.0.1:8787".parse().unwrap());
        assert!(matches!(
            single_header(&headers, header::HOST),
            SingleHeader::Value("127.0.0.1:8787")
        ));
        headers.append(header::HOST, "evil.example:8787".parse().unwrap());
        assert!(matches!(
            single_header(&headers, header::HOST),
            SingleHeader::Invalid
        ));

        let mut non_utf8 = HeaderMap::new();
        non_utf8.insert(
            header::HOST,
            axum::http::HeaderValue::from_bytes(b"127.0.0.1\xff").unwrap(),
        );
        assert!(matches!(
            single_header(&non_utf8, header::HOST),
            SingleHeader::Invalid
        ));
    }

    async fn spawn_guarded_test_server(token: &str) -> (SocketAddr, watch::Sender<bool>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(test_state(), ServeGuard::new(token, addr));
        let (stop_tx, mut stop_rx) = watch::channel(false);
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = stop_rx.wait_for(|stop| *stop).await;
                })
                .await
                .unwrap();
        });
        (addr, stop_tx)
    }

    async fn raw_http_request(addr: SocketAddr, request: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).into_owned()
    }

    #[tokio::test]
    async fn router_healthz_allows_local_probe_without_token_but_guards_host_and_origin() {
        let (addr, stop) = spawn_guarded_test_server("test-secret-token").await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("http://{addr}/healthz");

        let resp = client.get(&url).send().await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["ok"], true);

        let resp = client
            .get(&url)
            .header(header::HOST, "evil.example:8787")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        let resp = client
            .get(&url)
            .header(header::ORIGIN, "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        let _ = stop.send(true);
    }

    #[tokio::test]
    async fn router_protected_routes_reject_missing_or_invalid_bearer_token() {
        let (addr, stop) = spawn_guarded_test_server("test-secret-token").await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{addr}");

        let requests = [
            client.get(format!("{base}/v1/sessions")),
            client.get(format!("{base}/v1/notifications")),
            client
                .post(format!("{base}/v1/tasks"))
                .json(&serde_json::json!({"text": "hi"})),
            client
                .post(format!("{base}/stop"))
                .json(&serde_json::json!({})),
        ];
        for req in requests {
            let resp = req.send().await.unwrap();
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(
                resp.headers()
                    .get(header::WWW_AUTHENTICATE)
                    .and_then(|v| v.to_str().ok()),
                Some("Bearer realm=\"skyphone\"")
            );
        }

        for bad_auth in [
            "Bearer wrong-token",
            "Bearer test-secret-token-extra",
            "bearer test-secret-toke",
            "Basic test-secret-token",
            "Bearer ",
        ] {
            let resp = client
                .get(format!("{base}/v1/sessions"))
                .header(header::AUTHORIZATION, bad_auth)
                .send()
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "expected 401 for {bad_auth:?}"
            );
        }

        let _ = stop.send(true);
    }

    #[tokio::test]
    async fn router_rejects_malicious_or_malformed_host_even_with_valid_token() {
        let (addr, stop) = spawn_guarded_test_server("test-secret-token").await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("http://{addr}/v1/sessions");

        for bad_host in [
            "evil.example:8787",
            "localhost.evil.example:8787",
            "127.0.0.1.nip.io:8787",
            "[::1:8787",
            "[::1]extra",
            "2130706433:8787",
            "0x7f000001:8787",
            "0177.0.0.1:8787",
            "127.1:8787",
            "user@127.0.0.1:8787",
            "192.168.1.10:8787",
            "[fe80::1%25lo0]:8787",
        ] {
            let resp = client
                .get(&url)
                .bearer_auth("test-secret-token")
                .header(header::HOST, bad_host)
                .send()
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::FORBIDDEN,
                "expected 403 for Host {bad_host:?}"
            );
        }

        // HTTP/1.0 request with no Host header reaches the middleware and is refused.
        let raw = raw_http_request(
            addr,
            "GET /v1/sessions HTTP/1.0\r\nAuthorization: Bearer test-secret-token\r\n\r\n",
        )
        .await;
        assert!(raw.starts_with("HTTP/1.0 403 Forbidden"), "{raw}");

        // Duplicate Host headers are rejected (either by hyper's HTTP/1.1 parser with 400
        // or by the middleware with 403); the handler is never reached.
        let raw = raw_http_request(
            addr,
            &format!(
                "GET /v1/sessions HTTP/1.1\r\nHost: {addr}\r\nHost: evil.example:8787\r\n\
                 Authorization: Bearer test-secret-token\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(
            raw.starts_with("HTTP/1.1 400 Bad Request")
                || raw.starts_with("HTTP/1.1 403 Forbidden"),
            "{raw}"
        );

        let _ = stop.send(true);
    }

    #[tokio::test]
    async fn router_rejects_cross_site_origin_and_preflight_even_with_valid_token() {
        let (addr, stop) = spawn_guarded_test_server("test-secret-token").await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{addr}");

        for bad_origin in [
            "https://evil.example",
            "http://127.0.0.1.nip.io:3000",
            "null",
            "http://192.168.1.10:3000",
        ] {
            let resp = client
                .post(format!("{base}/stop"))
                .bearer_auth("test-secret-token")
                .header(header::ORIGIN, bad_origin)
                .json(&serde_json::json!({}))
                .send()
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::FORBIDDEN,
                "expected 403 for Origin {bad_origin:?}"
            );
        }

        let preflight = client
            .request(reqwest::Method::OPTIONS, format!("{base}/v1/tasks"))
            .header(header::ORIGIN, "https://evil.example")
            .header("access-control-request-method", "POST")
            .header(
                "access-control-request-headers",
                "authorization,content-type",
            )
            .send()
            .await
            .unwrap();
        assert_eq!(preflight.status(), StatusCode::FORBIDDEN);
        assert!(preflight
            .headers()
            .get("access-control-allow-origin")
            .is_none());

        let _ = stop.send(true);
    }

    #[tokio::test]
    async fn router_allows_valid_host_and_token_to_reach_handlers() {
        let (addr, stop) = spawn_guarded_test_server("test-secret-token").await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{addr}");

        let resp = client
            .get(format!("{base}/v1/sessions"))
            .bearer_auth("test-secret-token")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["sessions"], serde_json::json!([]));

        // Case-insensitive Bearer scheme (RFC 7235) and allowed local Origin both pass.
        let resp = client
            .get(format!("{base}/v1/sessions"))
            .header(header::AUTHORIZATION, "bearer test-secret-token")
            .header(header::ORIGIN, "http://localhost:3000")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let resp = client
            .post(format!("{base}/stop"))
            .header(header::AUTHORIZATION, "BEARER test-secret-token")
            .json(&serde_json::json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["stopped"], 0);

        // Reaching `handle_task` input validation (400) proves auth middleware passed.
        let resp = client
            .post(format!("{base}/v1/tasks"))
            .bearer_auth("test-secret-token")
            .json(&serde_json::json!({"text": "   "}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let _ = stop.send(true);
    }
}

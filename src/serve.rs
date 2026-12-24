use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::adb::Adb;
use crate::cli::{parse_model_slug, validate_audio_sources, MicSource, ServeArgs, SpeedTier};
use crate::reconnect::{ConnectionKind, ReconnectPolicy, StreamTier};
use crate::scrcpy::ScrcpyConfig;
use crate::session::SessionRegistry;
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
}

pub async fn serve(adb: Adb, args: ServeArgs, auth_file: PathBuf, sd_url: String) -> Result<()> {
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
            phone_audio: args.phone_audio,
            phone_mic: args.mic == MicSource::Phone,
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
    let app = Router::new()
        .route(
            "/healthz",
            get(|| async { Json(serde_json::json!({"ok": true})) }),
        )
        .route("/v1/sessions", get(list_sessions))
        .route("/v1/notifications", get(handle_notifications))
        .route("/v1/tasks", post(handle_task))
        .route("/stop", post(handle_stop))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind(args.addr).await?;
    println!(
        "skyphone serve listening on http://{}",
        listener.local_addr()?
    );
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
) -> std::result::Result<Json<TaskResponse>, (StatusCode, String)> {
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
    state
        .registry
        .insert(
            &serial,
            Arc::new(crate::session::ActiveSession {
                serial: serial.clone(),
                instruction_tx: itx,
                control_rx: crx,
                geometry: crate::geometry::GeometryTracker::new(
                    crate::geometry::GeometrySnapshot::passthrough(480, 1056),
                ),
                stop_tx: stx,
                summary: Arc::clone(&summary_slot),
            }),
        )
        .await;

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
    let summary = tokio::time::timeout(wait, run_session(opts))
        .await
        .ok()
        .and_then(|r| r.ok());
    let actions = log.lock().await.clone();
    Ok(Json(TaskResponse {
        serial,
        summary,
        actions,
    }))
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
}

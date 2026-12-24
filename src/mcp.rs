use std::sync::Arc;
use std::time::Duration;

mod idle;
use idle::IdleSlot;

use anyhow::{Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::adb::Adb;
use crate::session::SessionRegistry;

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    #[serde(default)]
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_devices",
            "description": "List connected Android devices with model, Android version, resolution, and displays.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "screenshot",
            "description": "Capture the current device screen as a PNG image.",
            "inputSchema": {"type": "object", "properties": {"serial": {"type": "string"}}}
        },
        {
            "name": "tap",
            "description": "Tap at screen coordinates (x, y) in the device's current stream coordinate space.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "x": {"type": "number"},
                    "y": {"type": "number"}
                },
                "required": ["x", "y"]
            }
        },
        {
            "name": "swipe",
            "description": "Swipe from (x0, y0) to (x1, y1) over duration_ms.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "x0": {"type": "number"},
                    "y0": {"type": "number"},
                    "x1": {"type": "number"},
                    "y1": {"type": "number"},
                    "duration_ms": {"type": "number", "default": 240}
                },
                "required": ["x0", "y0", "x1", "y1"]
            }
        },
        {
            "name": "tap_text",
            "description": "Find an on-screen UI element via UIAutomator by text or content-desc and tap its center.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "text": {"type": "string"}
                },
                "required": ["text"]
            }
        },
        {
            "name": "launch_app",
            "description": "Launch an app by package name or common alias (e.g. 微信/wechat, 相机/camera, 支付宝/alipay, 设置/settings).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "app": {"type": "string"}
                },
                "required": ["app"]
            }
        },
        {
            "name": "list_notifications",
            "description": "Read current active phone notifications (e.g. WeChat messages, SMS verification codes, delivery updates). Returns package, app_name, title, text, big_text, sub_text, post_time_ms, ongoing, clearable, key, id, tag, channel, and category.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "include_ongoing": {
                        "type": "boolean",
                        "default": true,
                        "description": "Include ongoing/persistent notifications (default true; set false to hide them)."
                    },
                    "package": {
                        "type": "string",
                        "description": "Optional package name or common app alias to filter by (e.g. wechat, 微信, com.tencent.mm)."
                    }
                }
            }
        },
        {
            "name": "nav",
            "description": "Perform a system navigation action: back, home, recents, or notifications.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "action": {"type": "string", "enum": ["back", "home", "recents", "notifications"]}
                },
                "required": ["action"]
            }
        },
        {
            "name": "start_session",
            "description": "Start a background real-time Skydive voice/text session for a device.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "text": {"type": "string"},
                    "voice": {"type": "boolean", "default": false},
                    "uiautomator": {"type": "boolean", "default": false},
                    "phone_audio": {"type": "boolean", "default": false},
                    "mic": {
                        "type": "string",
                        "enum": ["computer", "phone"],
                        "default": "computer",
                        "description": "Voice microphone source: computer (local mic) or phone (Android 11+ device mic via scrcpy; mutually exclusive with phone_audio=true)."
                    },
                    "max_duration": {"type": "number"},
                    "speed": {
                        "type": "string",
                        "enum": ["default", "ultrafast"],
                        "default": "default",
                        "description": "Skydive speed tier: default=sd-fast, ultrafast=sd-ultrafast (lower latency, up to 10x quota usage)."
                    },
                    "model": {
                        "type": "string",
                        "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$",
                        "description": "Explicit Skydive session.model slug (overrides speed; must match ^[a-z0-9][a-z0-9_-]{0,63}$)."
                    }
                }
            }
        },
        {
            "name": "send_instruction",
            "description": "Send a follow-up text instruction to an active Skydive session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"},
                    "text": {"type": "string"}
                },
                "required": ["text"]
            }
        },
        {
            "name": "stop_session",
            "description": "Stop an active session for a serial, or all active sessions if omitted.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": {"type": "string"}
                }
            }
        }
    ])
}

#[derive(Clone)]
pub struct McpContext {
    pub adb: Adb,
    pub registry: SessionRegistry,
    pub auth_file: std::path::PathBuf,
    pub sd_url: String,
    pub default_scrcpy: crate::scrcpy::ScrcpyConfig,
    pub default_uiautomator: bool,
    pub default_mic: crate::cli::MicSource,
}

impl McpContext {
    pub async fn dispatch(&self, req: JsonRpcRequest) -> Option<JsonRpcResponse> {
        self.dispatch_with_controls(req, &mut IdleSlot::default())
            .await
    }

    async fn dispatch_with_controls(
        &self,
        req: JsonRpcRequest,
        controls: &mut IdleSlot<LocalStream>,
    ) -> Option<JsonRpcResponse> {
        // JSON-RPC notifications have no id and must not be answered.
        let id = req.id.clone()?;
        let result = match req.method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "skyphone", "version": env!("CARGO_PKG_VERSION")}
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tool_definitions()})),
            "tools/call" => self.handle_tool_call(&req.params, controls).await,
            other => Err(JsonRpcError {
                code: -32601,
                message: format!("Method not found: {other}"),
            }),
        };
        Some(match result {
            Ok(value) => JsonRpcResponse {
                jsonrpc: "2.0".to_owned(),
                id: Some(id),
                result: Some(value),
                error: None,
            },
            Err(error) => JsonRpcResponse {
                jsonrpc: "2.0".to_owned(),
                id: Some(id),
                result: None,
                error: Some(error),
            },
        })
    }

    async fn resolve_serial(&self, args: &Value) -> std::result::Result<String, String> {
        let requested = args.get("serial").and_then(|v| v.as_str());
        self.adb
            .select_serial(requested)
            .await
            .map_err(|e| e.to_string())
    }

    async fn handle_tool_call(
        &self,
        params: &Value,
        controls: &mut IdleSlot<LocalStream>,
    ) -> std::result::Result<Value, JsonRpcError> {
        let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let empty = json!({});
        let args = params.get("arguments").unwrap_or(&empty);
        match self.execute_tool(name, args, controls).await {
            Ok(content) => Ok(json!({"content": content, "isError": false})),
            Err(msg) => Ok(json!({
                "content": [{"type": "text", "text": msg}],
                "isError": true
            })),
        }
    }

    async fn execute_tool(
        &self,
        name: &str,
        args: &Value,
        controls: &mut IdleSlot<LocalStream>,
    ) -> std::result::Result<Vec<Value>, String> {
        match name {
            "list_devices" => {
                let devices = self
                    .adb
                    .list_devices(1056)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "text", "text": serde_json::to_string_pretty(&devices).unwrap_or_default()}),
                ])
            }
            "screenshot" => {
                let serial = self.resolve_serial(args).await?;
                let png = self
                    .adb
                    .screenshot_png(&serial)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(png), "mimeType": "image/png"}),
                    json!({"type": "text", "text": format!("Screenshot captured on {serial}")}),
                ])
            }
            "tap" => {
                let serial = self.resolve_serial(args).await?;
                let x = args.get("x").and_then(|v| v.as_f64()).ok_or("missing x")?;
                let y = args.get("y").and_then(|v| v.as_f64()).ok_or("missing y")?;
                let scoped = self.control_for(&serial, controls).await?;
                let snap = scoped.snap;
                let (vx, vy) = snap.map_point(x, y);
                let res = scoped
                    .control
                    .tap_pixel(vx, vy, snap.video_w, snap.video_h)
                    .await;
                scoped.finish(controls, &serial, res.is_ok()).await;
                res.map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "text", "text": format!("Tapped ({x},{y}) -> video ({vx},{vy}) on {serial}")}),
                ])
            }
            "swipe" => {
                let serial = self.resolve_serial(args).await?;
                let get = |k: &str| {
                    args.get(k)
                        .and_then(|v| v.as_f64())
                        .ok_or_else(|| format!("missing {k}"))
                };
                let (x0, y0, x1, y1) = (get("x0")?, get("y0")?, get("x1")?, get("y1")?);
                let dur = args
                    .get("duration_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(240)
                    .clamp(80, 2000);
                let scoped = self.control_for(&serial, controls).await?;
                let snap = scoped.snap;
                let (sx, sy) = snap.map_point(x0, y0);
                let (ex, ey) = snap.map_point(x1, y1);
                let steps = (dur / 16).max(2) as usize;
                let mut seq = Vec::with_capacity(steps + 2);
                seq.push(crate::gestures::GestureStep {
                    pointer_id: crate::gestures::POINTER_FINGER_0,
                    phase: crate::gestures::TouchPhase::Down,
                    x: sx,
                    y: sy,
                    delay_after_ms: 16,
                });
                for i in 1..=steps {
                    let t = i as f64 / steps as f64;
                    seq.push(crate::gestures::GestureStep {
                        pointer_id: crate::gestures::POINTER_FINGER_0,
                        phase: crate::gestures::TouchPhase::Move,
                        x: (sx as f64 + (ex as f64 - sx as f64) * t).round() as u32,
                        y: (sy as f64 + (ey as f64 - sy as f64) * t).round() as u32,
                        delay_after_ms: dur / steps as u64,
                    });
                }
                seq.push(crate::gestures::GestureStep {
                    pointer_id: crate::gestures::POINTER_FINGER_0,
                    phase: crate::gestures::TouchPhase::Up,
                    x: ex,
                    y: ey,
                    delay_after_ms: 0,
                });
                let res = scoped
                    .control
                    .run_gesture_sequence(seq, snap.video_w, snap.video_h)
                    .await;
                scoped.finish(controls, &serial, res.is_ok()).await;
                res.map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "text", "text": format!("Swiped ({x0},{y0}) -> ({x1},{y1}) on {serial}")}),
                ])
            }
            "tap_text" => {
                let serial = self.resolve_serial(args).await?;
                let query = args
                    .get("text")
                    .and_then(|v| v.as_str())
                    .ok_or("missing text")?;
                let info = self
                    .adb
                    .device_info(&serial, 1056)
                    .await
                    .map_err(|e| e.to_string())?;
                let (pw, ph) = info.size.effective().ok_or("unknown screen size")?;
                let elements = crate::uiautomator::dump_elements(&self.adb, &serial, pw, ph)
                    .await
                    .map_err(|e| e.to_string())?;
                let el = crate::uiautomator::find_element(&elements, query)
                    .ok_or_else(|| format!("no visible UI element matching '{query}'"))?;
                let scoped = self.control_for(&serial, controls).await?;
                let snap = scoped.snap;
                let (wx, wy) = el.center_wire(pw, ph, &snap);
                let (vx, vy) = snap.map_point(wx as f64, wy as f64);
                let res = scoped
                    .control
                    .tap_pixel(vx, vy, snap.video_w, snap.video_h)
                    .await;
                scoped.finish(controls, &serial, res.is_ok()).await;
                res.map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "text", "text": format!("Tapped '{}' at wire ({wx},{wy}) on {serial}", el.label())}),
                ])
            }
            "launch_app" => {
                let serial = self.resolve_serial(args).await?;
                let app = args
                    .get("app")
                    .and_then(|v| v.as_str())
                    .ok_or("missing app")?;
                let msg = crate::apps::launch_app(&self.adb, &serial, app)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(vec![json!({"type": "text", "text": msg})])
            }
            "list_notifications" | "get_notifications" => {
                let serial = self.resolve_serial(args).await?;
                let include_ongoing = args
                    .get("include_ongoing")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let package = args.get("package").and_then(|v| v.as_str());
                let items = crate::notifications::read_notifications(
                    &self.adb,
                    &serial,
                    include_ongoing,
                    package,
                )
                .await
                .map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "text", "text": serde_json::to_string_pretty(&items).unwrap_or_default()}),
                ])
            }
            "nav" => {
                let serial = self.resolve_serial(args).await?;
                let action = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .ok_or("missing action")?;
                let g = crate::scrcpy::control::parse_system_gesture(action)
                    .ok_or_else(|| format!("unknown nav action '{action}'"))?;
                let scoped = self.control_for(&serial, controls).await?;
                let snap = scoped.snap;
                let steps = crate::gestures::system_gesture(g, &snap);
                let res = scoped
                    .control
                    .run_gesture_sequence(steps, snap.video_w, snap.video_h)
                    .await;
                scoped.finish(controls, &serial, res.is_ok()).await;
                res.map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "text", "text": format!("Executed nav {action} on {serial}")}),
                ])
            }
            "start_session" => {
                let speed = match args.get("speed").and_then(|v| v.as_str()) {
                    None => crate::cli::SpeedTier::Default,
                    Some(raw) => crate::cli::SpeedTier::parse_opt(raw).ok_or_else(|| {
                        format!("invalid speed '{raw}' (expected 'default' or 'ultrafast')")
                    })?,
                };
                let model = match args.get("model").and_then(|v| v.as_str()) {
                    Some(raw) if !raw.trim().is_empty() => {
                        Some(crate::cli::parse_model_slug(raw.trim())?)
                    }
                    _ => None,
                };
                let phone_audio = args
                    .get("phone_audio")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(self.default_scrcpy.phone_audio);
                let mic = parse_start_session_mic(args, self.default_mic, phone_audio)?;
                crate::auth::ensure_valid_credentials(
                    &self.auth_file,
                    crate::auth::DEFAULT_TOKEN_URL,
                )
                .await
                .map_err(|e| format!("{e:#}"))?;
                let serial = self.resolve_serial(args).await?;
                if self
                    .registry
                    .get(&serial)
                    .await
                    .is_some_and(|s| !*s.stop_tx.borrow())
                {
                    return Ok(vec![
                        json!({"type": "text", "text": format!("Session already running on {serial}")}),
                    ]);
                }
                let text = args.get("text").and_then(|v| v.as_str()).map(str::to_owned);
                let voice = args.get("voice").and_then(|v| v.as_bool()).unwrap_or(false);
                let uia = args
                    .get("uiautomator")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(self.default_uiautomator);
                let max_duration = args.get("max_duration").and_then(|v| v.as_f64());
                let (itx, irx) = tokio::sync::mpsc::unbounded_channel();
                let (stx, srx) = tokio::sync::watch::channel(false);
                let (ctx, crx) = tokio::sync::watch::channel(None);
                let geometry = crate::geometry::GeometryTracker::new(
                    crate::geometry::GeometrySnapshot::passthrough(480, 1056),
                );
                let summary = Arc::new(tokio::sync::Mutex::new(
                    crate::skydive::SessionSummary::default(),
                ));
                let handle = Arc::new(crate::session::ActiveSession {
                    serial: serial.clone(),
                    instruction_tx: itx,
                    control_rx: crx,
                    geometry: Arc::clone(&geometry),
                    stop_tx: stx,
                    summary: Arc::clone(&summary),
                });
                controls.clear(Some(&serial)).await;
                self.registry.insert(&serial, handle).await;
                let mut cfg = self.default_scrcpy;
                cfg.phone_audio = phone_audio;
                cfg.phone_mic = mic == crate::cli::MicSource::Phone;
                let opts = crate::skydive::SessionOptions {
                    adb: self.adb.clone(),
                    serial: serial.clone(),
                    scrcpy: cfg,
                    platform: "macos".to_owned(),
                    reasoning: "low".to_owned(),
                    speed,
                    model,
                    text,
                    voice,
                    mic,
                    interactive_stdin: false,
                    sd_url: self.sd_url.clone(),
                    auth_file: self.auth_file.clone(),
                    action_log: None,
                    secure_hint: true,
                    restore_clipboard: true,
                    once: false,
                    max_duration,
                    reconnect_policy: crate::reconnect::ReconnectPolicy::ScrcpyOnly,
                    max_retries: 4,
                    adaptive_bitrate: true,
                    codec_fallback: true,
                    uiautomator: uia,
                    phone_audio,
                    instruction_rx: Some(irx),
                    stop_rx: Some(srx),
                    voice_rx: None,
                    shared_control: Some(ctx),
                    shared_geometry: Some(geometry),
                    restore_display_sleep: true,
                    observer: None,
                };
                tokio::spawn(async move {
                    match crate::skydive::run_session(opts).await {
                        Ok(sum) => *summary.lock().await = sum,
                        Err(err) => tracing::warn!("MCP session ended with error: {err:#}"),
                    }
                });
                Ok(vec![
                    json!({"type": "text", "text": format!("Started session on {serial} (mic={mic})")}),
                ])
            }
            "send_instruction" => {
                let serial = self.resolve_serial(args).await?;
                let text = args
                    .get("text")
                    .and_then(|v| v.as_str())
                    .ok_or("missing text")?;
                let session = self
                    .registry
                    .get(&serial)
                    .await
                    .ok_or_else(|| format!("no active session on {serial}"))?;
                session
                    .instruction_tx
                    .send(text.to_owned())
                    .map_err(|e| e.to_string())?;
                Ok(vec![
                    json!({"type": "text", "text": format!("Instruction queued for {serial}")}),
                ])
            }
            "stop_session" => {
                let serial = args.get("serial").and_then(|v| v.as_str());
                let count =
                    self.registry.stop(serial).await + usize::from(controls.clear(serial).await);
                Ok(vec![
                    json!({"type": "text", "text": format!("Stopped {count} session(s)")}),
                ])
            }
            other => Err(format!("Unknown tool: {other}")),
        }
    }

    async fn control_for(
        &self,
        serial: &str,
        controls: &mut IdleSlot<LocalStream>,
    ) -> std::result::Result<ScopedControl, String> {
        if let Some(active) = self.registry.get(serial).await {
            let ctrl = active.control_rx.borrow().clone();
            if let Some(control) = ctrl {
                controls.clear(Some(serial)).await;
                return Ok(ScopedControl {
                    control,
                    snap: active.geometry.load(),
                    local: None,
                });
            }
        }
        if let Some(mut stream) = controls.take(serial).await {
            if stream.healthy() {
                return Ok(stream.scope());
            }
            stream.guard.cleanup().await;
        }
        let cfg = crate::scrcpy::ScrcpyConfig::default();
        let info = self
            .adb
            .device_info(serial, cfg.max_long_edge)
            .await
            .map_err(|e| e.to_string())?;
        let (pw, ph) = info.size.effective().unwrap_or((1440, 3168));
        let (ew, eh) = crate::geometry::compute_stream_size(pw, ph, cfg.max_long_edge);
        let geometry = crate::geometry::GeometryTracker::new(
            crate::geometry::GeometrySnapshot::passthrough(ew, eh),
        );
        let session = crate::scrcpy::start_scrcpy(&self.adb, serial, cfg)
            .await
            .map_err(|e| e.to_string())?;
        let mut guard = session.guard;
        let ctrl = session.control.clone();
        let _ = crate::skydive::preflight_wake_and_lock(&self.adb, serial, &ctrl, &mut guard).await;
        let shared = crate::skydive::SharedVideo::new();
        shared
            .attach(session.video, Arc::clone(&geometry), cfg, false, &ctrl)
            .await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
        while geometry.load().rotation_epoch == 0 && tokio::time::Instant::now() < deadline {
            if shared.is_eof() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
        Ok(LocalStream {
            control: ctrl,
            geometry,
            video: shared,
            guard,
        }
        .scope())
    }
}

struct LocalStream {
    control: crate::scrcpy::control::ControlHandle,
    geometry: Arc<crate::geometry::GeometryTracker>,
    video: Arc<crate::skydive::SharedVideo>,
    guard: crate::scrcpy::ScrcpyGuard,
}

impl LocalStream {
    fn healthy(&self) -> bool {
        !self.video.is_eof() && !self.control.is_closed()
    }

    fn scope(self) -> ScopedControl {
        ScopedControl {
            control: self.control.clone(),
            snap: self.geometry.load(),
            local: Some(self),
        }
    }

    async fn cleanup(mut self) {
        tokio::time::sleep(Duration::from_millis(80)).await;
        self.guard.cleanup().await;
    }
}

struct ScopedControl {
    control: crate::scrcpy::control::ControlHandle,
    snap: crate::geometry::GeometrySnapshot,
    local: Option<LocalStream>,
}

impl ScopedControl {
    async fn finish(self, controls: &mut IdleSlot<LocalStream>, serial: &str, success: bool) {
        if let Some(stream) = self.local {
            // Never cache a failed operation or defer restoring a display we woke.
            if success && stream.healthy() && !stream.guard.woke_display {
                controls.put(serial, stream, LocalStream::cleanup).await;
            } else {
                stream.cleanup().await;
            }
        }
    }
}

/// Runs the stdio MCP JSON-RPC 2.0 loop with one-shot standalone controls.
pub async fn serve_stdio(ctx: McpContext) -> Result<()> {
    serve_stdio_with_idle_timeout(ctx, 0).await
}

/// Keep at most one local stream between sequential calls on this stdio connection.
pub async fn serve_stdio_with_idle_timeout(ctx: McpContext, seconds: u64) -> Result<()> {
    anyhow::ensure!(seconds <= 60, "control idle timeout exceeds 60 seconds");
    let mut controls = IdleSlot::new(Duration::from_secs(seconds));
    let result = serve_loop(ctx, &mut controls).await;
    controls.clear(None).await;
    result
}

async fn serve_loop(ctx: McpContext, controls: &mut IdleSlot<LocalStream>) -> Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();
    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed = serde_json::from_str::<JsonRpcRequest>(trimmed);
        match parsed {
            Ok(req) => {
                if let Some(resp) = ctx.dispatch_with_controls(req, controls).await {
                    let mut s = serde_json::to_string(&resp)?;
                    s.push('\n');
                    stdout.write_all(s.as_bytes()).await?;
                    stdout.flush().await?;
                }
            }
            Err(e) => {
                let resp = JsonRpcResponse {
                    jsonrpc: "2.0".to_owned(),
                    id: None,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32700,
                        message: format!("Parse error: {e}"),
                    }),
                };
                let mut s = serde_json::to_string(&resp)?;
                s.push('\n');
                stdout.write_all(s.as_bytes()).await?;
                stdout.flush().await?;
            }
        }
    }
    Ok(())
}

pub fn parse_request_line(line: &str) -> Result<JsonRpcRequest> {
    serde_json::from_str(line).context("invalid JSON-RPC request")
}

pub fn parse_start_session_mic(
    args: &Value,
    default: crate::cli::MicSource,
    phone_audio: bool,
) -> std::result::Result<crate::cli::MicSource, String> {
    let mic = match args.get("mic") {
        None | Some(Value::Null) => default,
        Some(v) => {
            let raw = v
                .as_str()
                .ok_or_else(|| "invalid mic: expected 'computer' or 'phone'".to_owned())?;
            crate::cli::MicSource::parse_opt(raw)
                .ok_or_else(|| format!("invalid mic '{raw}' (expected 'computer' or 'phone')"))?
        }
    };
    crate::cli::validate_audio_sources(mic, phone_audio)?;
    Ok(mic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_protocol_handshake_and_tool_schema_roundtrip() {
        let init = parse_request_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
        )
        .unwrap();
        assert_eq!(init.method, "initialize");
        assert_eq!(init.id, Some(json!(1)));

        let tools = tool_definitions();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for expected in [
            "list_devices",
            "start_session",
            "send_instruction",
            "screenshot",
            "tap",
            "swipe",
            "tap_text",
            "launch_app",
            "list_notifications",
            "stop_session",
        ] {
            assert!(names.contains(&expected), "missing MCP tool {expected}");
        }

        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(2)),
            result: Some(json!({"tools": tools})),
            error: None,
        };
        let encoded = serde_json::to_string(&resp).unwrap();
        let decoded: JsonRpcResponse = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.id, Some(json!(2)));
        assert!(decoded.error.is_none());
    }

    #[tokio::test]
    async fn dispatch_initialize_and_ignore_notifications() {
        let ctx = McpContext {
            adb: Adb::new(std::path::PathBuf::from("/bin/true")),
            registry: SessionRegistry::new(),
            auth_file: std::path::PathBuf::from("/tmp/unused"),
            sd_url: "http://127.0.0.1:1".to_owned(),
            default_scrcpy: crate::scrcpy::ScrcpyConfig::default(),
            default_uiautomator: false,
            default_mic: crate::cli::MicSource::Computer,
        };
        let note = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: None,
            method: "notifications/initialized".to_owned(),
            params: json!({}),
        };
        assert!(ctx.dispatch(note).await.is_none());

        let list = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(7)),
            method: "tools/list".to_owned(),
            params: json!({}),
        };
        let resp = ctx.dispatch(list).await.unwrap();
        let tools = resp.result.unwrap();
        let arr = tools["tools"].as_array().unwrap();
        let notif = arr
            .iter()
            .find(|t| t["name"] == "list_notifications")
            .unwrap();
        assert_eq!(
            notif["inputSchema"]["properties"]["include_ongoing"]["default"],
            json!(true)
        );
        assert_eq!(
            notif["inputSchema"]["properties"]["package"]["type"],
            "string"
        );
        let start = arr.iter().find(|t| t["name"] == "start_session").unwrap();
        assert_eq!(
            start["inputSchema"]["properties"]["speed"]["enum"],
            json!(["default", "ultrafast"])
        );
        assert_eq!(
            start["inputSchema"]["properties"]["model"]["type"],
            "string"
        );
        assert_eq!(
            start["inputSchema"]["properties"]["mic"]["enum"],
            json!(["computer", "phone"])
        );
        assert_eq!(
            start["inputSchema"]["properties"]["mic"]["default"],
            "computer"
        );
    }

    #[tokio::test]
    async fn start_session_validates_mic_enum_and_phone_audio_conflict() {
        use crate::cli::MicSource;

        assert_eq!(
            parse_start_session_mic(&json!({}), MicSource::Computer, false).unwrap(),
            MicSource::Computer
        );
        assert_eq!(
            parse_start_session_mic(&json!({"mic": "phone"}), MicSource::Computer, false).unwrap(),
            MicSource::Phone
        );
        assert!(
            parse_start_session_mic(&json!({"mic": "usb"}), MicSource::Computer, false)
                .unwrap_err()
                .contains("invalid mic 'usb' (expected 'computer' or 'phone')")
        );
        assert!(
            parse_start_session_mic(&json!({"mic": 7}), MicSource::Computer, false)
                .unwrap_err()
                .contains("invalid mic")
        );
        assert!(parse_start_session_mic(
            &json!({"mic": "phone", "phone_audio": true}),
            MicSource::Computer,
            true
        )
        .unwrap_err()
        .contains("cannot be used together"));

        let dir = tempfile::tempdir().unwrap();
        let ctx = McpContext {
            adb: Adb::new(std::path::PathBuf::from("/bin/true")),
            registry: SessionRegistry::new(),
            auth_file: dir.path().join("missing-auth.json"),
            sd_url: "http://127.0.0.1:1".to_owned(),
            default_scrcpy: crate::scrcpy::ScrcpyConfig::default(),
            default_uiautomator: false,
            default_mic: MicSource::Computer,
        };
        for bad_args in [
            json!({"serial": "emu-1", "voice": true, "mic": "laptop"}),
            json!({"serial": "emu-1", "voice": true, "mic": "phone", "phone_audio": true}),
        ] {
            let resp = ctx
                .dispatch(JsonRpcRequest {
                    jsonrpc: "2.0".to_owned(),
                    id: Some(json!(11)),
                    method: "tools/call".to_owned(),
                    params: json!({"name": "start_session", "arguments": bad_args}),
                })
                .await
                .unwrap();
            let result = resp.result.unwrap();
            assert_eq!(result["isError"], json!(true));
            let text = result["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("mic"), "{text}");
        }
    }

    #[tokio::test]
    async fn start_session_rejects_invalid_speed_and_model() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_adb = tmp.path().join("adb");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(
                &fake_adb,
                "#!/bin/sh\nif [ \"$1\" = \"devices\" ]; then printf 'List of devices attached\\nemu-1 device\\n'; fi\n",
            )
            .unwrap();
            std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ctx = McpContext {
            adb: Adb::new(fake_adb),
            registry: SessionRegistry::new(),
            auth_file: tmp.path().join("auth.json"),
            sd_url: "http://127.0.0.1:1".to_owned(),
            default_scrcpy: crate::scrcpy::ScrcpyConfig::default(),
            default_uiautomator: false,
            default_mic: crate::cli::MicSource::Computer,
        };
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(9)),
            method: "tools/call".to_owned(),
            params: json!({
                "name": "start_session",
                "arguments": {"serial": "emu-1", "speed": "warp"}
            }),
        };
        let resp = ctx.dispatch(req).await.unwrap();
        assert_eq!(resp.result.as_ref().unwrap()["isError"], true);
        assert!(resp.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("invalid speed"));

        let bad_model = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(10)),
            method: "tools/call".to_owned(),
            params: json!({
                "name": "start_session",
                "arguments": {"serial": "emu-1", "model": "SD.Bad"}
            }),
        };
        let resp = ctx.dispatch(bad_model).await.unwrap();
        assert_eq!(resp.result.as_ref().unwrap()["isError"], true);
        assert!(resp.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("invalid model slug"));
    }

    #[tokio::test]
    async fn start_session_without_credentials_returns_login_guidance() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = McpContext {
            adb: Adb::new(std::path::PathBuf::from("/bin/true")),
            registry: SessionRegistry::new(),
            auth_file: dir.path().join("missing-auth.json"),
            sd_url: "http://127.0.0.1:1".to_owned(),
            default_scrcpy: crate::scrcpy::ScrcpyConfig::default(),
            default_uiautomator: false,
            default_mic: crate::cli::MicSource::Computer,
        };
        let call = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(9)),
            method: "tools/call".to_owned(),
            params: json!({
                "name": "start_session",
                "arguments": {"serial": "test-serial", "text": "hi"}
            }),
        };
        let resp = ctx.dispatch(call).await.unwrap();
        let result = resp.result.unwrap();
        assert_eq!(result["isError"], json!(true));
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("skyphone login"));
        assert!(text.contains("skyphone login --manual"));
        assert!(text.contains("skyphone login --import-codex"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn list_notifications_reads_and_filters_device_dump() {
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
if [ "$4" = "getprop ro.product.brand" ]; then
  echo "OPPO"
  exit 0
fi
if [ "$4" = "dumpsys notification --noredact" ]; then
  cat <<'EOF'
Current Notification Manager state:
  Notification List:
    NotificationRecord(0x01: pkg=com.tencent.mm user=UserHandle{0} id=10 tag=null key=0|com.tencent.mm|10|null|10001: Notification(channel=msg flags=0x10))
      when=1735000200000
      extras={
        android.title=String (测试联系人)
        android.text=String (验证码 112233)
      }
    NotificationRecord(0x02: pkg=android user=UserHandle{0} id=20 tag=null key=0|android|20|null|1000: Notification(channel=sys flags=0x02))
      when=1735000100000
      extras={
        android.title=String (系统常驻)
        android.text=String (正在运行)
      }
EOF
  exit 0
fi
exit 1
"#,
        )
        .unwrap();
        std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ctx = McpContext {
            adb: Adb::new(fake_adb),
            registry: SessionRegistry::new(),
            auth_file: tmp.path().join("auth.json"),
            sd_url: "http://127.0.0.1:1".to_owned(),
            default_scrcpy: crate::scrcpy::ScrcpyConfig::default(),
            default_uiautomator: false,
            default_mic: crate::cli::MicSource::Computer,
        };

        let resp = ctx
            .dispatch(JsonRpcRequest {
                jsonrpc: "2.0".to_owned(),
                id: Some(json!(21)),
                method: "tools/call".to_owned(),
                params: json!({
                    "name": "list_notifications",
                    "arguments": {"serial": "<device-serial>", "include_ongoing": false}
                }),
            })
            .await
            .unwrap();
        let result = resp.result.unwrap();
        assert_eq!(result["isError"], json!(false));
        let text = result["content"][0]["text"].as_str().unwrap();
        let items: Vec<crate::notifications::NotificationItem> =
            serde_json::from_str(text).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].package, "com.tencent.mm");
        assert_eq!(items[0].title, "测试联系人");
        assert_eq!(items[0].text, "验证码 112233");

        let alias_resp = ctx
            .dispatch(JsonRpcRequest {
                jsonrpc: "2.0".to_owned(),
                id: Some(json!(22)),
                method: "tools/call".to_owned(),
                params: json!({
                    "name": "get_notifications",
                    "arguments": {"serial": "<device-serial>", "package": "wechat"}
                }),
            })
            .await
            .unwrap();
        let alias_result = alias_resp.result.unwrap();
        assert_eq!(alias_result["isError"], json!(false));
        let alias_items: Vec<crate::notifications::NotificationItem> =
            serde_json::from_str(alias_result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(alias_items.len(), 1);
        assert_eq!(alias_items[0].app_name.as_deref(), Some("微信 (WeChat)"));
    }
}

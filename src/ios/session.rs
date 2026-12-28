use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bytes::Bytes;
use serde::Serialize;
use tokio::sync::{mpsc, Mutex, Notify};
use webrtc::media::Sample;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::rtp_transceiver::rtp_codec::RTPCodecType;

use crate::adapter::AdapterFrame;
use crate::auth::{ensure_valid_credentials, DEFAULT_TOKEN_URL};
use crate::geometry::{GeometrySnapshot, GeometryTracker};
use crate::media::audio::{MicSlot, MicrophoneCapture, OpusVoipEncoder};
use crate::media::webrtc::{create_peer_and_offer_with_codec, RtcpStats};
use crate::scrcpy::VideoCodec;
use crate::session::AbortOnDrop;
use crate::skydive::events::{
    build_command_results, build_input_text_append, unix_millis_f64, CommandResult, ServerEvent,
};
use crate::skydive::handshake::{create_session_with_config, SessionConfig, TargetDevice};
use crate::skydive::{ActionLogEntry, SessionSummary};

use super::actions::IosActionExecutor;
use super::discovery::{infer_scale, png_dimensions, simulator_screenshot_bytes};
use super::geometry::IosScreenGeometry;
use super::video::{IosFrameSource, IosH264Encoder, IosStreamMetrics};
use super::wda::WdaClient;

pub struct IosSessionOptions {
    pub udid: String,
    pub is_simulator: bool,
    pub device_name: String,
    pub wda_url: String,
    pub mjpeg_url: Option<String>,
    pub max_long_edge: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub platform: String,
    pub reasoning: String,
    pub speed: crate::cli::SpeedTier,
    pub model: Option<String>,
    pub text: Option<String>,
    pub voice: bool,
    pub interactive_stdin: bool,
    pub sd_url: String,
    pub auth_file: PathBuf,
    pub action_log: Option<Arc<Mutex<Vec<ActionLogEntry>>>>,
    pub once: bool,
    pub max_duration: Option<f64>,
    pub instruction_rx: Option<mpsc::UnboundedReceiver<String>>,
    pub stop_rx: Option<tokio::sync::watch::Receiver<bool>>,
    pub voice_rx: Option<tokio::sync::watch::Receiver<bool>>,
    pub observer: Option<Arc<dyn crate::skydive::SessionObserver>>,
}

impl IosSessionOptions {
    pub fn for_device(
        udid: impl Into<String>,
        is_simulator: bool,
        auth_file: PathBuf,
        sd_url: impl Into<String>,
    ) -> Self {
        Self {
            udid: udid.into(),
            is_simulator,
            device_name: "iPhone".to_owned(),
            // An empty WDA URL selects the native Windows USB transport.
            wda_url: if cfg!(windows) {
                String::new()
            } else {
                super::discovery::default_wda_url()
            },
            mjpeg_url: None,
            max_long_edge: 1056,
            fps: if cfg!(windows) { 60 } else { 15 },
            bitrate: if cfg!(windows) { 4_000_000 } else { 2_000_000 },
            platform: "macos".to_owned(),
            reasoning: "low".to_owned(),
            speed: crate::cli::SpeedTier::Default,
            model: None,
            text: None,
            voice: false,
            interactive_stdin: false,
            sd_url: sd_url.into(),
            auth_file,
            action_log: None,
            once: true,
            max_duration: Some(15.0),
            instruction_rx: None,
            stop_rx: None,
            voice_rx: None,
            observer: None,
        }
    }
}

impl Clone for IosSessionOptions {
    fn clone(&self) -> Self {
        Self {
            udid: self.udid.clone(),
            is_simulator: self.is_simulator,
            device_name: self.device_name.clone(),
            wda_url: self.wda_url.clone(),
            mjpeg_url: self.mjpeg_url.clone(),
            max_long_edge: self.max_long_edge,
            fps: self.fps,
            bitrate: self.bitrate,
            platform: self.platform.clone(),
            reasoning: self.reasoning.clone(),
            speed: self.speed,
            model: self.model.clone(),
            text: self.text.clone(),
            voice: self.voice,
            interactive_stdin: self.interactive_stdin,
            sd_url: self.sd_url.clone(),
            auth_file: self.auth_file.clone(),
            action_log: self.action_log.clone(),
            once: self.once,
            max_duration: self.max_duration,
            instruction_rx: None,
            stop_rx: self.stop_rx.clone(),
            voice_rx: self.voice_rx.clone(),
            observer: self.observer.clone(),
        }
    }
}

impl std::fmt::Debug for IosSessionOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IosSessionOptions")
            .field("udid", &self.udid)
            .field("is_simulator", &self.is_simulator)
            .field("device_name", &self.device_name)
            .field("wda_url", &self.wda_url)
            .field("max_long_edge", &self.max_long_edge)
            .field("fps", &self.fps)
            .field("bitrate", &self.bitrate)
            .field("speed", &self.speed)
            .field("once", &self.once)
            .field("max_duration", &self.max_duration)
            .field("has_observer", &self.observer.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct IosSessionSummary {
    #[serde(flatten)]
    pub base: SessionSummary,
    pub metrics: IosStreamMetrics,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct IosDryRunReport {
    pub udid: String,
    pub device_name: String,
    pub video_width: u32,
    pub video_height: u32,
    pub points_width: f64,
    pub points_height: f64,
    pub scale: f64,
    pub frames: u64,
    pub elapsed_secs: f64,
    pub fps: f64,
    pub avg_capture_ms: f64,
    pub avg_encode_ms: f64,
    pub source: String,
}

struct IosVideoFeed {
    latest: Option<(Bytes, Duration)>,
    last_idr: Option<Bytes>,
    seq: u64,
    frames: u64,
}

struct IosSharedVideo {
    feed: Mutex<IosVideoFeed>,
    notify: Notify,
    encode_active: AtomicBool,
    encode_notify: Notify,
    force_seq: AtomicU64,
    keyframe_requested: AtomicBool,
    stop: AtomicBool,
    capture_ended: AtomicBool,
    encoder_error: tokio::sync::watch::Sender<Option<String>>,
}

impl IosSharedVideo {
    fn new(encode_active: bool) -> Arc<Self> {
        Arc::new(Self {
            feed: Mutex::new(IosVideoFeed {
                latest: None,
                last_idr: None,
                seq: 0,
                frames: 0,
            }),
            notify: Notify::new(),
            encode_active: AtomicBool::new(encode_active),
            encode_notify: Notify::new(),
            force_seq: AtomicU64::new(0),
            keyframe_requested: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            capture_ended: AtomicBool::new(false),
            encoder_error: tokio::sync::watch::Sender::new(None),
        })
    }

    fn fail_encoder(&self, message: String) {
        tracing::warn!("{message}");
        self.encoder_error.send_replace(Some(message));
        self.capture_ended.store(true, Ordering::SeqCst);
    }

    async fn init_encoder(
        &self,
        init: impl FnOnce() -> Result<IosH264Encoder> + Send + 'static,
    ) -> Option<IosH264Encoder> {
        match tokio::task::spawn_blocking(init).await {
            Ok(Ok(enc)) => return Some(enc),
            Ok(Err(e)) => self.fail_encoder(format!("iOS H.264 encoder init failed: {e:#}")),
            Err(e) => self.fail_encoder(format!("iOS H.264 encoder task failed: {e}")),
        }
        None
    }

    fn check_encoder(&self) -> Result<()> {
        if let Some(message) = self.encoder_error.borrow().as_ref() {
            anyhow::bail!("{message}");
        }
        Ok(())
    }

    fn enable_encoding(&self) {
        self.encode_active.store(true, Ordering::SeqCst);
        self.keyframe_requested.store(true, Ordering::SeqCst);
        self.encode_notify.notify_waiters();
    }
}

/// Resolves current screen geometry from WDA when reachable, otherwise from `simctl` PNG headers.
pub async fn probe_screen_geometry(
    wda: &WdaClient,
    udid: &str,
    is_simulator: bool,
) -> Result<IosScreenGeometry> {
    let wda_err = match wda.screen_metrics().await {
        Ok(geo) => return Ok(geo),
        Err(e) => e,
    };
    if is_simulator {
        let png = simulator_screenshot_bytes(udid).await?;
        if let Some((w, h)) = png_dimensions(&png) {
            let (pw, ph) = if w > h { (h, w) } else { (w, h) };
            let scale = infer_scale(pw, ph, "");
            return Ok(IosScreenGeometry::portrait(pw, ph, scale));
        }
    }
    anyhow::bail!(
        "unable to determine iOS screen geometry for {udid}: WebDriverAgent at {} failed ({wda_err:#}) and simctl fallback failed",
        wda.base_url
    )
}

#[async_trait::async_trait]
trait SessionTransport: super::IosTransport {
    async fn metrics(&self) -> Result<IosScreenGeometry>;
}

#[cfg(windows)]
#[async_trait::async_trait]
impl SessionTransport for super::windows::UsbTransport {
    async fn metrics(&self) -> Result<IosScreenGeometry> {
        Ok(self.geometry())
    }
}

async fn prepare_device(
    opts: &IosSessionOptions,
) -> Result<(Arc<dyn SessionTransport>, IosScreenGeometry, IosFrameSource)> {
    #[cfg(windows)]
    if !opts.is_simulator && opts.wda_url.is_empty() {
        let transport =
            super::windows::UsbTransport::connect(&opts.udid, opts.max_long_edge).await?;
        let frames = transport.subscribe_frames();
        let source = IosFrameSource::Usb {
            transport: transport.clone(),
            frames,
        };
        let screen = transport.geometry();
        return Ok((transport, screen, source));
    }
    let wda = WdaClient::new(&opts.wda_url, opts.mjpeg_url.clone()).with_video_tuning(opts.fps, 40);
    let metrics = probe_screen_geometry(&wda, &opts.udid, opts.is_simulator).await?;
    let source = IosFrameSource::new(&opts.udid, opts.is_simulator, wda.clone(), opts.fps);
    let transport = Arc::new(WdaSessionTransport {
        udid: opts.udid.clone(),
        is_simulator: opts.is_simulator,
        wda,
    });
    Ok((transport, metrics, source))
}

#[allow(clippy::too_many_arguments)]
fn spawn_ios_video_pipeline(
    shared: Arc<IosSharedVideo>,
    geometry: Arc<GeometryTracker>,
    screen: Arc<Mutex<IosScreenGeometry>>,
    mut source: IosFrameSource,
    transport: Arc<dyn SessionTransport>,
    max_long_edge: u32,
    fps: u32,
    bitrate: u32,
    metrics: Arc<Mutex<IosStreamMetrics>>,
    observer: Option<Arc<dyn crate::skydive::SessionObserver>>,
    mut stop_rx: Option<tokio::sync::watch::Receiver<bool>>,
) -> tokio::task::JoinHandle<Result<()>> {
    tokio::spawn(async move {
        struct PipelineGuard {
            shared: Arc<IosSharedVideo>,
            encoder_task: Option<tokio::task::JoinHandle<()>>,
        }
        impl Drop for PipelineGuard {
            fn drop(&mut self) {
                self.shared.capture_ended.store(true, Ordering::SeqCst);
                self.shared.encode_notify.notify_waiters();
                if let Some(task) = self.encoder_task.take() {
                    task.abort();
                }
            }
        }

        let (encode_tx, mut encode_rx) =
            tokio::sync::watch::channel::<Option<(u64, Arc<Vec<u8>>)>>(None);

        let mut encoder_error = shared.encoder_error.subscribe();
        let enc_shared = Arc::clone(&shared);
        let enc_geometry = Arc::clone(&geometry);
        let enc_screen = Arc::clone(&screen);
        let enc_transport = Arc::clone(&transport);
        let enc_metrics = Arc::clone(&metrics);
        let encoder_task = tokio::spawn(async move {
            let mut encoder: Option<IosH264Encoder> = None;
            let mut last_seq = 0u64;
            let frame_dur = Duration::from_secs_f64(1.0 / fps.max(1) as f64);

            while !enc_shared.stop.load(Ordering::SeqCst) {
                if !enc_shared.encode_active.load(Ordering::SeqCst) {
                    let notified = enc_shared.encode_notify.notified();
                    if !enc_shared.encode_active.load(Ordering::SeqCst)
                        && !enc_shared.stop.load(Ordering::SeqCst)
                    {
                        notified.await;
                    }
                    continue;
                }

                let next_frame = {
                    let current = encode_rx.borrow_and_update().clone();
                    match current {
                        Some((seq, bytes)) if seq > last_seq => Some((seq, bytes)),
                        _ => None,
                    }
                };
                let (seq, img_bytes) = match next_frame {
                    Some(pair) => pair,
                    None => {
                        if encode_rx.changed().await.is_err() {
                            break;
                        }
                        continue;
                    }
                };
                last_seq = seq;

                let mut enc = match encoder.take() {
                    Some(e) => e,
                    None => {
                        let Some(enc) = enc_shared
                            .init_encoder(move || IosH264Encoder::new(max_long_edge, fps, bitrate))
                            .await
                        else {
                            break;
                        };
                        enc
                    }
                };

                let force_idr = enc_shared.keyframe_requested.swap(false, Ordering::SeqCst);
                let t_enc = Instant::now();
                let encoded = tokio::task::spawn_blocking(move || {
                    if force_idr {
                        enc.request_keyframe();
                    }
                    let res = enc.encode_image(&img_bytes);
                    (enc, res)
                })
                .await;
                let (returned_encoder, encode_res) = match encoded {
                    Ok(output) => output,
                    Err(e) => {
                        enc_shared.fail_encoder(format!("iOS H.264 encode task failed: {e}"));
                        break;
                    }
                };
                encoder = Some(returned_encoder);
                let events = match encode_res {
                    Ok(events) => events,
                    Err(e) => {
                        tracing::warn!("iOS frame encode failed: {e}");
                        continue;
                    }
                };
                let encode_dur = t_enc.elapsed();

                for ev in events {
                    match ev {
                        AdapterFrame::StreamMeta { width, height } => {
                            enc_geometry.update_video_size(width, height);
                            if let Ok(next_geo) = enc_transport.metrics().await {
                                *enc_screen.lock().await = next_geo;
                            }
                        }
                        AdapterFrame::VideoConfig { .. } => {}
                        AdapterFrame::VideoFrame { keyframe, data, .. } => {
                            let mut feed = enc_shared.feed.lock().await;
                            if keyframe {
                                feed.last_idr = Some(data.clone());
                            }
                            feed.latest = Some((data, frame_dur));
                            feed.seq += 1;
                            feed.frames += 1;
                        }
                        _ => {}
                    }
                }
                {
                    let mut m = enc_metrics.lock().await;
                    m.frames_encoded += 1;
                    m.total_encode_ms += encode_dur.as_secs_f64() * 1000.0;
                    m.last_encode_ms = encode_dur.as_secs_f64() * 1000.0;
                }
                enc_shared.notify.notify_waiters();
            }
        });

        let _guard = PipelineGuard {
            shared: Arc::clone(&shared),
            encoder_task: Some(encoder_task),
        };
        let mut frame_seq = 0u64;

        while !shared.stop.load(Ordering::SeqCst) {
            if stop_rx.as_mut().is_some_and(|rx| *rx.borrow_and_update()) {
                break;
            }
            let next = source.next_image();
            tokio::pin!(next);
            let stopped = stop_rx.as_mut().is_some_and(|rx| *rx.borrow_and_update());
            let image = async {
                if stopped {
                    return Ok(None);
                }
                match stop_rx.as_mut() {
                    Some(rx) => {
                        tokio::select! {
                            res = &mut next => res,
                            _ = rx.changed() => Ok(None),
                        }
                    }
                    None => next.await,
                }
            };
            let captured = tokio::select! {
                result = image => result?,
                _ = encoder_error.changed() => return shared.check_encoder(),
            };
            let Some((img_bytes, capture_dur, source_name)) = captured else {
                break;
            };
            if let Some(obs) = &observer {
                obs.on_preview_image(&img_bytes, img_bytes.starts_with(&[0xFF, 0xD8]));
            }
            frame_seq = frame_seq.saturating_add(1);
            let _ = encode_tx.send_replace(Some((frame_seq, Arc::new(img_bytes))));
            {
                let mut m = metrics.lock().await;
                m.frames_captured += 1;
                m.total_capture_ms += capture_dur.as_secs_f64() * 1000.0;
                m.last_capture_ms = capture_dur.as_secs_f64() * 1000.0;
                m.source = source_name.to_owned();
            }
        }
        Ok(())
    })
}

/// Measures live iOS capture + H.264 encode FPS and latency without contacting Skydive.
pub async fn dry_run_ios(opts: &IosSessionOptions, duration_secs: f64) -> Result<IosDryRunReport> {
    let (transport, screen, source) = prepare_device(opts).await?;
    let (vw, vh) = screen.stream_size(opts.max_long_edge);
    let geometry = GeometryTracker::new(GeometrySnapshot::passthrough(vw, vh));
    let shared = IosSharedVideo::new(true);
    let metrics = Arc::new(Mutex::new(IosStreamMetrics::default()));
    let mut pipeline = spawn_ios_video_pipeline(
        Arc::clone(&shared),
        geometry,
        Arc::new(Mutex::new(screen)),
        source,
        transport,
        opts.max_long_edge,
        opts.fps,
        opts.bitrate,
        Arc::clone(&metrics),
        None,
        None,
    );
    let secs = duration_secs.clamp(1.0, 30.0);
    let t0 = Instant::now();
    tokio::select! {
        _ = tokio::time::sleep(Duration::from_secs_f64(secs)) => (),
        result = &mut pipeline => {
            result??;
            anyhow::bail!("iOS capture ended early");
        }
    }
    shared.stop.store(true, Ordering::SeqCst);
    pipeline.abort();
    shared.check_encoder()?;
    let elapsed = t0.elapsed().as_secs_f64();
    let m = metrics.lock().await.clone();
    anyhow::ensure!(m.frames_encoded > 0, "No iOS frames encoded during dry run");
    let (pt_w, pt_h) = screen.oriented_points();
    Ok(IosDryRunReport {
        udid: opts.udid.clone(),
        device_name: opts.device_name.clone(),
        video_width: vw,
        video_height: vh,
        points_width: pt_w,
        points_height: pt_h,
        scale: screen.scale,
        frames: m.frames_encoded,
        elapsed_secs: elapsed,
        fps: m.frames_encoded as f64 / elapsed.max(0.001),
        avg_capture_ms: m.avg_capture_ms(),
        avg_encode_ms: m.avg_encode_ms(),
        source: m.source,
    })
}

enum IosPreviewOutcome {
    Stopped,
    Upgrade,
}

/// Streams local iOS preview frames to the observer without credentials or Skydive.
/// Upgrades in place to `run_ios_bridge` only after the observer signals retry.
pub async fn run_local_ios_preview(opts: IosSessionOptions) -> Result<IosSessionSummary> {
    preview_with_transport(opts, None, |_| {}).await
}

/// Register a weak handle so the Windows preview can share the current USB tunnel.
#[cfg(windows)]
pub async fn run_usb_preview(
    opts: IosSessionOptions,
    speed: tokio::sync::watch::Receiver<crate::cli::SpeedTier>,
    ready: impl FnOnce(std::sync::Weak<super::windows::UsbTransport>),
) -> Result<IosSessionSummary> {
    preview_with_transport(opts, Some(speed), |source| {
        if let IosFrameSource::Usb { transport, .. } = source {
            ready(Arc::downgrade(transport));
        }
    })
    .await
}

async fn preview_with_transport(
    mut opts: IosSessionOptions,
    speed: Option<tokio::sync::watch::Receiver<crate::cli::SpeedTier>>,
    ready: impl FnOnce(&IosFrameSource),
) -> Result<IosSessionSummary> {
    if let Some(obs) = &opts.observer {
        obs.on_phase(crate::skydive::SessionPhase::Connecting);
    }
    let (transport, screen_geo, source) = prepare_device(&opts).await?;
    ready(&source);
    let (vw, vh) = screen_geo.stream_size(opts.max_long_edge);
    let geometry = GeometryTracker::new(GeometrySnapshot::passthrough(vw, vh));
    let shared = IosSharedVideo::new(false);
    let metrics = Arc::new(Mutex::new(IosStreamMetrics::default()));
    let screen = Arc::new(Mutex::new(screen_geo));
    let mut pipeline = spawn_ios_video_pipeline(
        Arc::clone(&shared),
        Arc::clone(&geometry),
        Arc::clone(&screen),
        source,
        transport.clone(),
        opts.max_long_edge,
        opts.fps,
        opts.bitrate,
        Arc::clone(&metrics),
        opts.observer.clone(),
        opts.stop_rx.clone(),
    );

    let creds = loop {
        let Some(retry) = opts
            .observer
            .as_ref()
            .and_then(|obs| obs.on_local_preview())
        else {
            shared.stop.store(true, Ordering::SeqCst);
            pipeline.abort();
            anyhow::bail!("local preview requires an observer");
        };
        let outcome = tokio::select! {
            result = &mut pipeline => {
                result??;
                Ok(IosPreviewOutcome::Stopped)
            }
            outcome = wait_for_ios_local_preview(&opts, &metrics, vw, vh, retry) => outcome,
        };
        match outcome {
            Ok(IosPreviewOutcome::Stopped) => {
                shared.stop.store(true, Ordering::SeqCst);
                pipeline.abort();
                let m = metrics.lock().await.clone();
                return Ok(IosSessionSummary {
                    base: SessionSummary {
                        session_id: None,
                        video_width: vw,
                        video_height: vh,
                        frames_received: m.frames_captured,
                        actions_executed: 0,
                        stop_reason: "stopped".to_owned(),
                    },
                    metrics: m,
                });
            }
            Ok(IosPreviewOutcome::Upgrade) => {
                if let Some(obs) = &opts.observer {
                    obs.on_phase(crate::skydive::SessionPhase::Connecting);
                }
                match ensure_valid_credentials(&opts.auth_file, DEFAULT_TOKEN_URL).await {
                    Ok(creds) => break creds,
                    Err(_) => {
                        if let Some(obs) = &opts.observer {
                            let _ = obs.on_handshake_failed(
                                &crate::skydive::handshake::SkydiveError::Unauthorized,
                            );
                        }
                    }
                }
            }
            Err(e) => {
                shared.stop.store(true, Ordering::SeqCst);
                pipeline.abort();
                return Err(e);
            }
        }
    };

    if let Some(speed) = speed {
        opts.speed = *speed.borrow();
    }
    shared.enable_encoding();
    let result = run_ios_bridge(
        &mut opts, &creds, &transport, &geometry, &screen, &shared, &metrics,
    )
    .await;
    shared.stop.store(true, Ordering::SeqCst);
    pipeline.abort();

    let mut summary = result?;
    summary.metrics = metrics.lock().await.clone();
    summary.base.frames_received = summary.metrics.frames_encoded;
    Ok(summary)
}

async fn wait_for_ios_local_preview(
    opts: &IosSessionOptions,
    metrics: &Arc<Mutex<IosStreamMetrics>>,
    width: u32,
    height: u32,
    retry: tokio::sync::oneshot::Receiver<()>,
) -> Result<IosPreviewOutcome> {
    let mut stop = opts.stop_rx.clone();
    let mut telemetry_tick = tokio::time::interval(Duration::from_secs(1));
    telemetry_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    telemetry_tick.tick().await;
    let mut prev_tick = Instant::now();
    let mut prev_frames = 0u64;
    tokio::pin!(retry);
    loop {
        tokio::select! {
            biased;
            _ = async {
                match stop.as_mut() {
                    Some(rx) => {
                        let _ = rx.wait_for(|s| *s).await;
                    }
                    None => std::future::pending::<()>().await,
                }
            } => {
                return Ok(IosPreviewOutcome::Stopped);
            }
            res = &mut retry => {
                return if res.is_ok() {
                    Ok(IosPreviewOutcome::Upgrade)
                } else {
                    Ok(IosPreviewOutcome::Stopped)
                };
            }
            _ = telemetry_tick.tick() => {
                if let Some(obs) = &opts.observer {
                    let frames = metrics.lock().await.frames_captured;
                    let now = Instant::now();
                    let elapsed = now.duration_since(prev_tick).as_secs_f64().max(0.001);
                    let fps = frames.saturating_sub(prev_frames) as f64 / elapsed;
                    prev_frames = frames;
                    prev_tick = now;
                    obs.on_telemetry(&crate::skydive::SessionTelemetry {
                        phase: crate::skydive::SessionPhase::Connecting,
                        device_name: opts.device_name.clone(),
                        fps,
                        bitrate_kbps: opts.bitrate / 1000,
                        rtt_ms: None,
                        width,
                        height,
                        actions_executed: 0,
                        frames_received: frames,
                    });
                }
            }
        }
    }
}

/// Runs a full Skydive WebRTC + `skydive_v1` DataChannel session against an iOS simulator or iPhone.
pub async fn run_ios_session(mut opts: IosSessionOptions) -> Result<IosSessionSummary> {
    if let Some(obs) = &opts.observer {
        obs.on_phase(crate::skydive::SessionPhase::Connecting);
    }
    let (transport, screen_geo, source) = prepare_device(&opts).await?;
    let (vw, vh) = screen_geo.stream_size(opts.max_long_edge);
    let (pt_w, pt_h) = screen_geo.oriented_points();
    let geometry = GeometryTracker::new(GeometrySnapshot::passthrough(vw, vh));
    println!(
        "Connected to iOS device {} ({}): screen {}x{} px ({}x{} pt @{}x), stream {}x{}",
        opts.udid,
        opts.device_name,
        screen_geo.oriented_physical().0,
        screen_geo.oriented_physical().1,
        pt_w,
        pt_h,
        screen_geo.scale,
        vw,
        vh
    );

    let creds = ensure_valid_credentials(&opts.auth_file, DEFAULT_TOKEN_URL).await?;
    let shared = IosSharedVideo::new(true);
    let metrics = Arc::new(Mutex::new(IosStreamMetrics::default()));
    let screen = Arc::new(Mutex::new(screen_geo));
    let pipeline = spawn_ios_video_pipeline(
        Arc::clone(&shared),
        Arc::clone(&geometry),
        Arc::clone(&screen),
        source,
        transport.clone(),
        opts.max_long_edge,
        opts.fps,
        opts.bitrate,
        Arc::clone(&metrics),
        opts.observer.clone(),
        opts.stop_rx.clone(),
    );

    shared.enable_encoding();
    let result = run_ios_bridge(
        &mut opts, &creds, &transport, &geometry, &screen, &shared, &metrics,
    )
    .await;
    shared.stop.store(true, Ordering::SeqCst);
    pipeline.abort();

    let mut summary = result?;
    summary.metrics = metrics.lock().await.clone();
    summary.base.frames_received = summary.metrics.frames_encoded;
    Ok(summary)
}

async fn run_ios_bridge(
    opts: &mut IosSessionOptions,
    creds: &crate::auth::AuthCredentials,
    transport: &Arc<dyn SessionTransport>,
    geometry: &Arc<GeometryTracker>,
    screen: &Arc<Mutex<IosScreenGeometry>>,
    shared: &Arc<IosSharedVideo>,
    metrics: &Arc<Mutex<IosStreamMetrics>>,
) -> Result<IosSessionSummary> {
    let executor = Arc::new(Mutex::new(IosActionExecutor::new(
        &opts.udid,
        Arc::clone(transport),
        Arc::clone(geometry),
        *screen.lock().await,
    )));
    let sigterm = crate::signal::sigterm_future()
        .await
        .context("failed to install SIGTERM handler")?;
    tokio::pin!(sigterm);
    let mut instruction_rx = opts.instruction_rx.take();
    let mut stop_rx = opts.stop_rx.take();
    let mut voice_rx = opts.voice_rx.take();
    let mut current_phase = crate::skydive::SessionPhase::Connecting;
    let set_phase = |phase: crate::skydive::SessionPhase,
                     current: &mut crate::skydive::SessionPhase| {
        if *current != phase {
            *current = phase;
            if let Some(obs) = &opts.observer {
                obs.on_phase(phase);
            }
        }
    };
    let http_client = crate::http::build_http_client()?;
    let actions_executed = AtomicU64::new(0);

    let (peer, offer_sdp) = create_peer_and_offer_with_codec(VideoCodec::H264).await?;
    let stop_notify = Arc::new(Notify::new());
    let (dc_msg_tx, mut dc_msg_rx) = mpsc::unbounded_channel::<String>();

    peer.data_channel.on_message(Box::new(move |msg| {
        let dc_msg_tx = dc_msg_tx.clone();
        Box::pin(async move {
            if msg.is_string {
                if let Ok(text) = String::from_utf8(msg.data.to_vec()) {
                    let _ = dc_msg_tx.send(text);
                }
            }
        })
    }));
    peer.pc.on_peer_connection_state_change(Box::new({
        let stop_notify = Arc::clone(&stop_notify);
        move |state| {
            let stop_notify = Arc::clone(&stop_notify);
            Box::pin(async move {
                tracing::info!("iOS WebRTC peer state: {state}");
                if matches!(
                    state,
                    RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
                ) {
                    stop_notify.notify_waiters();
                }
            })
        }
    }));
    peer.pc
        .on_track(Box::new(move |track, _receiver, _transceiver| {
            tokio::spawn(async move {
                let mut buf = vec![0u8; 1500];
                while track.read(&mut buf).await.is_ok() {}
            });
            Box::pin(async move {})
        }));

    let session_model = crate::cli::resolve_model(opts.speed, opts.model.as_deref());
    let session_client = if let Some(observer) = &opts.observer {
        observer
            .authorize_model(&opts.sd_url, &session_model, creds)
            .await?
    } else {
        None
    };
    let hs = match create_session_with_config(
        session_client.as_ref().unwrap_or(&http_client),
        &opts.sd_url,
        creds,
        &offer_sdp,
        &SessionConfig {
            platform: opts.platform.clone(),
            reasoning_effort: opts.reasoning.clone(),
            model: Some(session_model.clone()),
            target: TargetDevice::Ios,
        },
    )
    .await
    {
        Ok(hs) => hs,
        Err(e) => {
            let _ = peer.pc.close().await;
            return Err(anyhow::anyhow!("{e}"));
        }
    };
    let session_id = hs.session.id.clone();
    println!(
        "Connected iOS session {session_id} (model={}, reasoning={}, codec=h264, {}kbps@{}fps)",
        session_model,
        opts.reasoning,
        opts.bitrate / 1000,
        opts.fps
    );
    if let Err(e) = peer
        .apply_answer_with_codec(&hs.transport.sdp, VideoCodec::H264)
        .await
    {
        let _ = peer.pc.close().await;
        return Err(e);
    }

    let rtcp_stats = Arc::new(Mutex::new(RtcpStats::default()));
    for sender in peer.pc.get_senders().await {
        if let Some(track) = sender.track().await {
            if track.kind() == RTPCodecType::Video {
                let kf_shared = Arc::clone(shared);
                peer.spawn_rtcp_keyframe_listener(
                    sender,
                    move || {
                        kf_shared.keyframe_requested.store(true, Ordering::SeqCst);
                    },
                    Arc::clone(&rtcp_stats),
                );
            }
        }
    }

    let video_track = Arc::clone(&peer.video_track);
    let pc_for_video = Arc::clone(&peer.pc);
    let sv = Arc::clone(shared);
    let video_task = AbortOnDrop(tokio::spawn(async move {
        let mut last_sent_seq = 0u64;
        let mut last_force = 0u64;
        loop {
            if pc_for_video.connection_state() != RTCPeerConnectionState::Connected {
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
            let notified = sv.notify.notified();
            let force = sv.force_seq.load(Ordering::SeqCst);
            let next = {
                let feed = sv.feed.lock().await;
                if feed.seq != last_sent_seq {
                    feed.latest.clone().map(|(data, dur)| (data, dur, feed.seq))
                } else if last_sent_seq > 0 && force != last_force {
                    feed.latest
                        .clone()
                        .map(|(data, _)| (data, Duration::from_millis(50), last_sent_seq))
                } else if last_sent_seq > 0 {
                    feed.last_idr
                        .clone()
                        .or_else(|| feed.latest.clone().map(|(d, _)| d))
                        .map(|data| (data, Duration::from_millis(200), last_sent_seq))
                } else {
                    None
                }
            };
            if let Some((data, dur, seq)) = next {
                let sample = Sample {
                    data,
                    duration: dur,
                    ..Default::default()
                };
                if video_track.write_sample(&sample).await.is_ok() {
                    last_sent_seq = seq;
                    last_force = force;
                }
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), notified).await;
        }
    }));

    let (mic_pcm_tx, mic_pcm_rx) = mpsc::unbounded_channel::<Vec<i16>>();
    let mic_pcm_rx = Arc::new(Mutex::new(mic_pcm_rx));
    let voice_active = Arc::new(AtomicBool::new(false));
    let mut mic = MicSlot::new();
    let want_voice = opts.voice || voice_rx.as_ref().is_some_and(|rx| *rx.borrow());
    match mic.sync(want_voice, || {
        MicrophoneCapture::start_pcm(mic_pcm_tx.clone())
    }) {
        Ok(opened) => voice_active.store(opened, Ordering::SeqCst),
        Err(e) => tracing::warn!("microphone unavailable for iOS session: {e}"),
    }
    let audio_track = Arc::clone(&peer.audio_track);
    let voice_flag = Arc::clone(&voice_active);
    let mic_rx_for_task = Arc::clone(&mic_pcm_rx);
    let audio_task = AbortOnDrop(tokio::spawn(async move {
        let mut encoder = OpusVoipEncoder::new().ok();
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            let voice_enabled = voice_flag.load(Ordering::SeqCst);
            tokio::select! {
                Some(pcm) = async { mic_rx_for_task.lock().await.recv().await }, if voice_enabled => {
                    if let Some(enc) = encoder.as_mut() {
                        if let Ok(pkt) = enc.encode_frame(&pcm) {
                            let _ = audio_track.write_sample(&Sample {
                                data: pkt,
                                duration: Duration::from_millis(20),
                                ..Default::default()
                            }).await;
                        }
                    }
                }
                _ = tick.tick(), if !voice_enabled => {
                    if let Some(enc) = encoder.as_mut() {
                        if let Ok(pkt) = enc.encode_silence() {
                            let _ = audio_track.write_sample(&Sample {
                                data: pkt,
                                duration: Duration::from_millis(20),
                                ..Default::default()
                            }).await;
                        }
                    }
                }
            }
        }
    }));

    let stdin_task = if opts.interactive_stdin && !opts.once && std::io::stdin().is_terminal() {
        let dc_stdin = Arc::clone(&peer.data_channel);
        let rt_handle = tokio::runtime::Handle::current();
        Some(tokio::task::spawn_blocking(move || {
            use std::io::BufRead;
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let payload = build_input_text_append(trimmed).to_string();
                let dc = Arc::clone(&dc_stdin);
                if rt_handle.block_on(dc.send_text(payload)).is_err() {
                    break;
                }
            }
        }))
    } else {
        None
    };

    let deadline_sleep = tokio::time::sleep(
        opts.max_duration
            .map(|s| Duration::from_secs_f64(s.max(0.1)))
            .unwrap_or(Duration::from_secs(365 * 24 * 3600)),
    );
    tokio::pin!(deadline_sleep);
    let mut initial_prompt_sent = false;
    let mut telemetry_tick = tokio::time::interval(Duration::from_secs(1));
    telemetry_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    telemetry_tick.tick().await;
    let mut prev_telemetry_tick = Instant::now();
    let mut prev_encoded_frames = metrics.lock().await.frames_encoded;
    let mut encoder_error = shared.encoder_error.subscribe();
    let mut bridge_error: Option<anyhow::Error> = None;

    // Bridge errors break out to the teardown below (instead of returning early with `?`)
    // so audio/video tasks, the microphone, and the peer connection are always released.
    let stop_reason: String = 'bridge: loop {
        tokio::select! {
            _ = async { drop(encoder_error.wait_for(Option::is_some).await); } => {
                break 'bridge "encoder_failed".to_owned();
            }
            _ = tokio::signal::ctrl_c() => {
                break 'bridge "sigint".to_owned();
            }
            _ = &mut sigterm => {
                break 'bridge "sigterm".to_owned();
            }
            _ = &mut deadline_sleep => {
                break 'bridge "max_duration".to_owned();
            }
            _ = stop_notify.notified() => {
                break 'bridge "peer_closed".to_owned();
            }
            _ = async {
                match stop_rx.as_mut() {
                    Some(rx) => {
                        loop {
                            if *rx.borrow_and_update() {
                                return;
                            }
                            if rx.changed().await.is_err() {
                                std::future::pending::<()>().await;
                            }
                        }
                    }
                    None => std::future::pending::<()>().await,
                }
            } => {
                break 'bridge "stopped".to_owned();
            }
            _ = async {
                match voice_rx.as_mut() {
                    Some(rx) => {
                        if rx.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                    None => std::future::pending::<()>().await,
                }
            } => {
                let want = voice_rx.as_mut().is_some_and(|rx| *rx.borrow_and_update());
                if let Ok(opened) = mic.sync(want, || MicrophoneCapture::start_pcm(mic_pcm_tx.clone())) {
                    voice_active.store(opened, Ordering::SeqCst);
                    if !opened {
                        let mut drained = mic_pcm_rx.lock().await;
                        while drained.try_recv().is_ok() {}
                    }
                }
            }
            maybe_instruction = async {
                match instruction_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match maybe_instruction {
                    Some(text) => {
                        if let Err(e) = peer.data_channel
                            .send_text(build_input_text_append(&text).to_string())
                            .await
                        {
                            bridge_error = Some(e.into());
                            break 'bridge "error".to_owned();
                        }
                        set_phase(crate::skydive::SessionPhase::Controlling, &mut current_phase);
                    }
                    None => instruction_rx = None,
                }
            }
            _ = telemetry_tick.tick() => {
                if shared.capture_ended.load(Ordering::SeqCst) {
                    break 'bridge "capture_ended".to_owned();
                }
                if let Some(obs) = &opts.observer {
                    let m = metrics.lock().await.clone();
                    let snap = geometry.load();
                    let rtt_ms = rtcp_stats.lock().await.sample.rtt_ms;
                    let now = Instant::now();
                    let elapsed = now.duration_since(prev_telemetry_tick).as_secs_f64().max(0.001);
                    let fps = m.frames_encoded.saturating_sub(prev_encoded_frames) as f64 / elapsed;
                    prev_encoded_frames = m.frames_encoded;
                    prev_telemetry_tick = now;
                    obs.on_telemetry(&crate::skydive::SessionTelemetry {
                        phase: current_phase,
                        device_name: opts.device_name.clone(),
                        fps,
                        bitrate_kbps: opts.bitrate / 1000,
                        rtt_ms,
                        width: snap.video_w,
                        height: snap.video_h,
                        actions_executed: actions_executed.load(Ordering::SeqCst),
                        frames_received: m.frames_encoded,
                    });
                }
            }
            maybe_msg = dc_msg_rx.recv() => {
                let Some(raw) = maybe_msg else {
                    break 'bridge "channel_closed".to_owned();
                };
                if shared.capture_ended.load(Ordering::SeqCst) {
                    break 'bridge "capture_ended".to_owned();
                }
                let event = match ServerEvent::parse(&raw) {
                    Ok(event) => event,
                    Err(e) => {
                        bridge_error = Some(e.into());
                        break 'bridge "error".to_owned();
                    }
                };
                match event {
                    ServerEvent::SessionCreated(_) => {
                        set_phase(crate::skydive::SessionPhase::Streaming, &mut current_phase);
                        shared.keyframe_requested.store(true, Ordering::SeqCst);
                        shared.force_seq.fetch_add(1, Ordering::SeqCst);
                        shared.notify.notify_waiters();
                        if !initial_prompt_sent {
                            if let Some(prompt) = &opts.text {
                                if let Err(e) = peer.data_channel
                                    .send_text(build_input_text_append(prompt).to_string())
                                    .await
                                {
                                    bridge_error = Some(e.into());
                                    break 'bridge "error".to_owned();
                                }
                                initial_prompt_sent = true;
                                set_phase(crate::skydive::SessionPhase::Controlling, &mut current_phase);
                                println!("Sent instruction: {prompt}");
                            }
                        }
                    }
                    ServerEvent::ComputerCommands { updates, .. } => {
                        let had_updates = !updates.is_empty();
                        if had_updates {
                            set_phase(crate::skydive::SessionPhase::Controlling, &mut current_phase);
                        }
                        let mut results = Vec::with_capacity(updates.len());
                        let mut stop_after_batch = false;
                        let mut hangup_after_batch = false;
                        if let Ok(latest_geo) = transport.metrics().await {
                            let mut ex = executor.lock().await;
                            ex.set_screen(latest_geo);
                        }
                        for u in updates {
                            let ts = unix_millis_f64();
                            if hangup_after_batch {
                                results.push(CommandResult::failed(&u.command_id, ts, "session_hung_up"));
                                continue;
                            }
                            let outcome = {
                                let mut ex = executor.lock().await;
                                ex.execute(&u.command).await
                            };
                            let entry = match outcome {
                                Ok(()) => {
                                    actions_executed.fetch_add(1, Ordering::SeqCst);
                                    if matches!(u.command, crate::skydive::events::ComputerCommand::Hangup) {
                                        hangup_after_batch = true;
                                    } else if matches!(u.command, crate::skydive::events::ComputerCommand::Stop)
                                        && opts.once
                                    {
                                        stop_after_batch = true;
                                    }
                                    CommandResult::succeeded(&u.command_id, ts)
                                }
                                Err(code) => CommandResult::failed(&u.command_id, ts, code),
                            };
                            let log_entry = ActionLogEntry {
                                command_id: u.command_id.clone(),
                                command_type: format!("{:?}", u.command)
                                    .split(' ')
                                    .next()
                                    .unwrap_or("command")
                                    .trim_end_matches('{')
                                    .to_owned(),
                                status: entry.status.clone(),
                                timestamp_ms: ts,
                            };
                            if let Some(log) = &opts.action_log {
                                log.lock().await.push(log_entry.clone());
                            }
                            if let Some(obs) = &opts.observer {
                                obs.on_action(&log_entry);
                            }
                            results.push(entry);
                        }
                        if !results.is_empty() {
                            if let Err(e) = peer.data_channel
                                .send_text(build_command_results(results, &[]).to_string())
                                .await
                            {
                                bridge_error = Some(e.into());
                                break 'bridge "error".to_owned();
                            }
                        }
                        shared.force_seq.fetch_add(1, Ordering::SeqCst);
                        shared.notify.notify_waiters();
                        if hangup_after_batch {
                            break 'bridge "computer_hangup".to_owned();
                        }
                        if stop_after_batch {
                            tokio::time::sleep(Duration::from_millis(150)).await;
                            break 'bridge "computer_stop".to_owned();
                        }
                        if had_updates {
                            set_phase(crate::skydive::SessionPhase::Streaming, &mut current_phase);
                        }
                    }
                    ServerEvent::Closed(_) => {
                        break 'bridge "server_closed".to_owned();
                    }
                    ServerEvent::Error { code, message, .. } => {
                        if code.as_deref() == Some("rate_limit_exceeded") {
                            break 'bridge "rate_limit_exceeded".to_owned();
                        }
                        tracing::warn!("Skydive error: {code:?} {message:?}");
                    }
                    _ => {}
                }
            }
        }
    };

    video_task.abort();
    audio_task.abort();
    if let Some(t) = stdin_task {
        t.abort();
    }
    // Release the OS microphone before closing the peer so the input device is freed promptly.
    voice_active.store(false, Ordering::SeqCst);
    mic.release();
    {
        let mut drained = mic_pcm_rx.lock().await;
        while drained.try_recv().is_ok() {}
    }
    let _ = peer.pc.close().await;
    if let Some(err) = bridge_error {
        return Err(err);
    }
    shared.check_encoder()?;
    anyhow::ensure!(
        stop_reason != "capture_ended",
        "iOS capture ended; reconnect the device"
    );
    let frames = shared.feed.lock().await.frames;
    Ok(IosSessionSummary {
        base: SessionSummary {
            session_id: Some(session_id),
            video_width: geometry.load().video_w,
            video_height: geometry.load().video_h,
            frames_received: frames,
            actions_executed: actions_executed.load(Ordering::SeqCst),
            stop_reason,
        },
        metrics: IosStreamMetrics::default(),
    })
}

struct WdaSessionTransport {
    udid: String,
    is_simulator: bool,
    wda: WdaClient,
}

#[async_trait::async_trait]
impl SessionTransport for WdaSessionTransport {
    async fn metrics(&self) -> Result<IosScreenGeometry> {
        self.wda.screen_metrics().await
    }
}

#[async_trait::async_trait]
impl super::IosTransport for WdaSessionTransport {
    async fn screenshot_jpeg(&self, udid: &str) -> anyhow::Result<Vec<u8>> {
        self.screenshot_image(udid).await
    }

    async fn screenshot_image(&self, _udid: &str) -> anyhow::Result<Vec<u8>> {
        if self.is_simulator {
            if let Ok(png) = simulator_screenshot_bytes(&self.udid).await {
                return Ok(png);
            }
        }
        self.wda.screenshot_png().await
    }

    async fn wda_actions(&self, _udid: &str, actions: serde_json::Value) -> anyhow::Result<()> {
        self.wda.perform_actions(actions).await
    }

    async fn set_clipboard(&self, _udid: &str, text: &str) -> anyhow::Result<()> {
        self.wda.set_clipboard(text).await
    }

    async fn get_clipboard(&self, _udid: &str) -> anyhow::Result<Option<String>> {
        self.wda.get_clipboard().await
    }

    async fn send_keys(&self, _udid: &str, text: &str) -> anyhow::Result<()> {
        self.wda.send_keys(text).await
    }

    async fn homescreen(&self, _udid: &str) -> anyhow::Result<()> {
        self.wda.homescreen().await
    }

    async fn launch_app(&self, _udid: &str, bundle_id: &str) -> anyhow::Result<String> {
        if self.is_simulator {
            if let Ok(msg) = super::discovery::simulator_launch_app(&self.udid, bundle_id).await {
                return Ok(msg);
            }
        }
        self.wda.launch_app(bundle_id).await?;
        Ok(format!("Activated {bundle_id} on {}", self.udid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lazy_encoder_failure_wakes_capture_and_survives_late_bridge_subscription() {
        let shared = IosSharedVideo::new(false);
        let mut capture = shared.encoder_error.subscribe();
        shared.enable_encoding();
        assert!(shared
            .init_encoder(|| anyhow::bail!("test codec unavailable"))
            .await
            .is_none());
        assert!(capture.has_changed().unwrap());
        capture.changed().await.unwrap();
        assert!(shared.capture_ended.load(Ordering::SeqCst));
        let mut bridge = shared.encoder_error.subscribe();
        let reason = tokio::time::timeout(Duration::from_secs(1), bridge.wait_for(Option::is_some))
            .await
            .unwrap()
            .unwrap();
        assert!(reason
            .as_deref()
            .unwrap()
            .contains("test codec unavailable"));
        assert!(shared
            .check_encoder()
            .unwrap_err()
            .to_string()
            .contains("test codec unavailable"));
    }
}

use std::sync::{Arc, Mutex};
use std::time::Duration;

use skyphone::adb::Adb;
use skyphone::auth::{
    begin_browser_login, default_auth_file, default_codex_auth_file, import_codex,
    logout_credentials, skyphone_auth_dir, OAuthConfig,
};
use skyphone::cli::{MicSource, SpeedTier};
use skyphone::i18n::LocaleBundle;
use skyphone::reconnect::{ConnectionKind, ReconnectPolicy, StreamTier};
use skyphone::scrcpy::{ensure_server_binary, ScrcpyConfig, VideoCodec};
use skyphone::skydive::{
    run_local_preview, run_session, ActionLogEntry, EncodedVideoFrame, SessionObserver,
    SessionOptions, SessionPhase, SessionTelemetry,
};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, watch};

use crate::config::Preferences;
use crate::devices::DevicePoller;
use crate::error::AppError;
use crate::preview::{spawn_preview_worker, PreviewMailbox};
use crate::state::{AppCore, AppPhase, AppSnapshot, DeviceSummary};
use crate::tray;
use crate::view::DesktopState;

pub const STATE_EVENT: &str = "skyphone://state";

struct SessionHandle {
    stop_tx: watch::Sender<bool>,
    instruction_tx: mpsc::UnboundedSender<String>,
    voice_tx: watch::Sender<bool>,
    join: tauri::async_runtime::JoinHandle<()>,
}

struct PreviewRetry {
    signal: tokio::sync::oneshot::Sender<()>,
    speed: watch::Sender<SpeedTier>,
    url: String,
    grant: Arc<Mutex<Option<crate::fastest::Grant>>>,
}

impl PreviewRetry {
    fn reuse_stream(&self, speed: SpeedTier, usb: bool) -> bool {
        // The USB bridge reads the approved tier when it upgrades. Restarting
        // that transport would leave the first Start click in local preview.
        if !usb && speed != *self.speed.borrow() {
            return false;
        }
        self.speed.send_replace(speed);
        true
    }
}

pub struct AppController {
    core: Mutex<AppCore>,
    transition: tokio::sync::Mutex<()>,
    session: tokio::sync::Mutex<Option<SessionHandle>>,
    oauth_task: tokio::sync::Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    retry: Mutex<Option<PreviewRetry>>,
    polling: std::sync::Once,
    frame_channel: Mutex<Option<tauri::ipc::Channel>>,
    poller: tokio::sync::Mutex<DevicePoller>,
    #[cfg(all(windows, feature = "windows-iphone-usb"))]
    usb_preview: Mutex<std::sync::Weak<skyphone::ios::windows::UsbTransport>>,
    app: AppHandle,
}

impl AppController {
    pub fn new(app: AppHandle) -> anyhow::Result<Arc<Self>> {
        let auth_file = default_auth_file()?;
        let core = AppCore::new(auth_file);
        let initial = core.desktop_state();
        let controller = Arc::new(Self {
            core: Mutex::new(core),
            transition: tokio::sync::Mutex::new(()),
            session: tokio::sync::Mutex::new(None),
            oauth_task: tokio::sync::Mutex::new(None),
            retry: Mutex::new(None),
            polling: std::sync::Once::new(),
            frame_channel: Mutex::new(None),
            poller: tokio::sync::Mutex::new(DevicePoller::new()),
            #[cfg(all(windows, feature = "windows-iphone-usb"))]
            usb_preview: Mutex::default(),
            app,
        });
        controller.publish(&initial);
        controller.start_polling();
        Ok(controller)
    }

    pub fn snapshot(&self) -> AppSnapshot {
        self.core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }

    pub fn i18n(&self) -> LocaleBundle {
        self.core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .bundle()
            .clone()
    }

    pub fn desktop_state(&self) -> DesktopState {
        self.core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .desktop_state()
    }

    fn publish(&self, state: &DesktopState) {
        tray::sync_tray(&self.app, state);
        let _ = self.app.emit(STATE_EVENT, state);
    }

    fn update<F>(&self, f: F) -> DesktopState
    where
        F: FnOnce(&mut AppCore),
    {
        let state = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut core);
            core.desktop_state()
        };
        self.publish(&state);
        state
    }

    pub fn subscribe_frames(self: &Arc<Self>, channel: tauri::ipc::Channel) {
        *self.frame_channel.lock().unwrap_or_else(|e| e.into_inner()) = Some(channel);
        self.start_polling();
    }

    pub async fn refresh_devices_manual(self: &Arc<Self>) {
        self.update(|core| core.set_refreshing(true));
        self.poll_devices_now().await;
        self.update(|core| core.set_refreshing(false));
    }

    pub async fn poll_devices_now(self: &Arc<Self>) {
        let Ok(mut poller) = self.poller.try_lock() else {
            return;
        };
        let outcome = poll_core_devices(
            &self.core,
            crate::SHUTTING_DOWN.load(std::sync::atomic::Ordering::SeqCst),
            || poller.poll(),
        )
        .await;
        let Some((auto_target, devices)) = outcome else {
            return;
        };
        let _transition = self.transition.lock().await;
        if crate::SHUTTING_DOWN.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let snap = self.snapshot();
        let active_missing = snap.active_device.and_then(|active| {
            (!devices.iter().any(|d| d.id == active.id && d.is_online())).then_some(active)
        });
        self.publish(&self.desktop_state());
        if let Some(missing) = active_missing {
            self.stop_session_internal(Some(
                AppError::new("device_disconnected").with_param("name", missing.name),
            ))
            .await;
        } else if let Some(dev) = auto_target {
            let _ = self.start_device(dev).await;
        } else {
            self.check_idle_plan();
        }
    }

    fn check_idle_plan(self: &Arc<Self>) {
        let pending = self
            .core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin_plan_check();
        if let Some((generation, creds)) = pending {
            let ctrl = Arc::clone(self);
            tauri::async_runtime::spawn(async move {
                let plan = crate::fastest::lookup(&creds).await;
                ctrl.update(|core| core.finish_plan_check(generation, plan));
            });
        }
    }

    pub fn start_polling(self: &Arc<Self>) {
        self.polling.call_once(|| {
            let ctrl = Arc::clone(self);
            tauri::async_runtime::spawn(async move {
                ctrl.poll_devices_now().await;
                while !crate::SHUTTING_DOWN.load(std::sync::atomic::Ordering::SeqCst) {
                    tokio::time::sleep(crate::devices::POLL_INTERVAL).await;
                    ctrl.poll_devices_now().await;
                }
            });
        });
    }

    pub async fn start_oauth(self: &Arc<Self>) -> Result<String, AppError> {
        if self.snapshot().auth.oauth_waiting {
            return Ok("already_waiting".to_owned());
        }
        if let Some(existing) = self.oauth_task.lock().await.take() {
            existing.abort();
        }
        let pending = begin_browser_login(&OAuthConfig::default())
            .await
            .map_err(|_| AppError::new("oauth_failed"))?;
        let url = pending.url().to_owned();
        tauri_plugin_opener::open_url(&url, None::<&str>)
            .map_err(|_| AppError::new("browser_open_failed"))?;

        let auth_file = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.auth_file().to_path_buf()
        };
        self.update(|core| core.set_oauth_waiting(true));
        let ctrl = Arc::clone(self);
        let task = tauri::async_runtime::spawn(async move {
            let res = pending.complete(&auth_file, Duration::from_secs(180)).await;
            match res {
                Ok(_) => {
                    ctrl.update(|core| {
                        core.set_oauth_waiting(false);
                        core.refresh_auth();
                    });
                    ctrl.poll_devices_now().await;
                }
                Err(err) => {
                    let msg = format!("{err:#}");
                    if !msg.contains("cancelled") {
                        tracing::warn!("OAuth sign-in failed: {msg}");
                    }
                    ctrl.update(|core| {
                        core.set_oauth_waiting(false);
                        core.refresh_auth();
                    });
                }
            }
        });
        *self.oauth_task.lock().await = Some(task);
        Ok(url)
    }

    pub async fn cancel_oauth(&self) {
        if let Some(task) = self.oauth_task.lock().await.take() {
            task.abort();
        }
        self.update(|core| core.set_oauth_waiting(false));
    }

    pub async fn import_codex_credentials(self: &Arc<Self>) -> Result<(), AppError> {
        let auth_file = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.auth_file().to_path_buf()
        };
        let src = default_codex_auth_file();
        import_codex(Some(&src), &auth_file)
            .await
            .map_err(|e| AppError::from_raw(&format!("{e:#}")))?;
        self.update(|core| core.refresh_auth());
        self.poll_devices_now().await;
        Ok(())
    }

    pub async fn logout(self: &Arc<Self>) -> Result<(), AppError> {
        self.cancel_oauth().await;
        let _transition = self.transition.lock().await;
        self.stop_session_internal(None).await;
        let (auth_file, dir) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let file = core.auth_file().to_path_buf();
            let dir = skyphone_auth_dir().map_err(|e| AppError::from_raw(&format!("{e:#}")))?;
            (file, dir)
        };
        logout_credentials(&auth_file, &dir).map_err(|e| AppError::from_raw(&format!("{e:#}")))?;
        self.update(|core| core.signed_out());
        Ok(())
    }

    pub async fn connect_device(
        self: &Arc<Self>,
        device_id: Option<String>,
    ) -> Result<(), AppError> {
        let device = {
            let snap = self.snapshot();
            let want = device_id.or(snap.selected_device);
            match want {
                Some(id) => snap
                    .devices
                    .iter()
                    .find(|d| d.id == id)
                    .cloned()
                    .ok_or_else(|| AppError::new("device_not_found"))?,
                None if snap.devices.len() == 1 => snap.devices[0].clone(),
                None => return Err(AppError::new("no_device_selected")),
            }
        };
        let _transition = self.transition.lock().await;
        let current = self.snapshot();
        if current
            .active_device
            .as_ref()
            .is_some_and(|d| d.id == device.id)
        {
            if current.phase == AppPhase::PreviewOnly {
                if !current.auth.signed_in {
                    return Err(AppError::new("auth_required"));
                }
                let pending = self.retry.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(retry) = pending {
                    // Keep the local stream running until the remote upgrade is authorized.
                    let speed =
                        SpeedTier::parse_opt(&current.preferences.speed).unwrap_or_default();
                    let grant = if speed == SpeedTier::Ultrafast {
                        let path = self
                            .core
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .auth_file()
                            .to_owned();
                        match crate::fastest::preflight(&path, &retry.url).await {
                            Ok(grant) => Some(grant),
                            Err(err) => {
                                *self.retry.lock().unwrap_or_else(|e| e.into_inner()) = Some(retry);
                                self.update(|core| core.preview_only(err));
                                return Ok(());
                            }
                        }
                    } else {
                        None
                    };
                    let usb = crate::WINDOWS_IPHONE_USB && device.platform == "ios";
                    if !retry.reuse_stream(speed, usb) {
                        return self.start_with_grant(device, grant).await;
                    }
                    *retry.grant.lock().unwrap_or_else(|e| e.into_inner()) = grant;
                    retry
                        .signal
                        .send(())
                        .map_err(|_| AppError::new("preview_ended"))?;
                }
            }
            return Ok(());
        }
        self.start_device(device).await
    }

    async fn start_device(self: &Arc<Self>, device: DeviceSummary) -> Result<(), AppError> {
        self.start_with_grant(device, None).await
    }

    async fn start_with_grant(
        self: &Arc<Self>,
        device: DeviceSummary,
        grant: Option<crate::fastest::Grant>,
    ) -> Result<(), AppError> {
        if self.session.lock().await.is_some() {
            self.stop_session_internal(None).await;
        }
        let begin_result = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let res = core.begin_connect(&device);
            let state = core.desktop_state();
            (res, state)
        };
        self.publish(&begin_result.1);
        begin_result.0?;

        let (stop_tx, stop_rx) = watch::channel(false);
        let (instruction_tx, instruction_rx) = mpsc::unbounded_channel();
        let (voice_tx, voice_rx) = watch::channel(false);
        let ctrl = Arc::clone(self);
        let dev_for_task = device.clone();
        let mut session = self.session.lock().await;
        if crate::SHUTTING_DOWN.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::new("app_closing"));
        }
        let join = tauri::async_runtime::spawn(async move {
            let err = ctrl
                .run_session_task(dev_for_task, instruction_rx, stop_rx, voice_rx, grant)
                .await
                .err()
                .map(|e| {
                    e.downcast::<AppError>()
                        .unwrap_or_else(|e| clean_error(&format!("{e:#}")))
                });
            let mut slot = ctrl.session.lock().await;
            if slot.take().is_some() {
                ctrl.update(|core| core.on_session_ended(err));
            }
        });
        *session = Some(SessionHandle {
            stop_tx,
            instruction_tx,
            voice_tx,
            join,
        });
        Ok(())
    }

    async fn run_session_task(
        self: &Arc<Self>,
        device: DeviceSummary,
        instruction_rx: mpsc::UnboundedReceiver<String>,
        stop_rx: watch::Receiver<bool>,
        voice_rx: watch::Receiver<bool>,
        grant: Option<crate::fastest::Grant>,
    ) -> anyhow::Result<()> {
        let (auth_file, prefs, signed_in) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let snap = core.snapshot();
            (
                core.auth_file().to_path_buf(),
                snap.preferences,
                snap.auth.signed_in,
            )
        };
        let sd_url = std::env::var("SKYPHONE_SD_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| crate::fastest::REMOTE.to_owned());
        let platform = if cfg!(target_os = "windows") {
            "windows".to_owned()
        } else {
            "macos".to_owned()
        };
        let speed = SpeedTier::parse_opt(&prefs.speed).unwrap_or_default();
        let usb_preview = crate::WINDOWS_IPHONE_USB && device.platform == "ios";
        let grant = if !usb_preview && grant.is_none() && signed_in && speed == SpeedTier::Ultrafast
        {
            Some(crate::fastest::preflight(&auth_file, &sd_url).await?)
        } else {
            grant
        };
        let observer = Arc::new(DesktopObserver {
            controller: Arc::clone(self),
            mailbox: self.start_preview_mailbox(),
            grant: Arc::new(Mutex::new(grant)),
            speed: watch::Sender::new(speed),
            url: sd_url.clone(),
        });
        let mic = if !signed_in {
            MicSource::Computer
        } else {
            match resolve_device_mic(&prefs, &device) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!("{e}");
                    MicSource::Computer
                }
            }
        };

        if device.platform == "ios" {
            #[cfg(any(target_os = "macos", all(windows, feature = "windows-iphone-usb")))]
            {
                let devices = skyphone::ios::discover_all_devices().await;
                let ios_dev = devices
                    .into_iter()
                    .find(|d| d.udid == device.id)
                    .ok_or_else(|| anyhow::anyhow!("iOS device '{}' went offline", device.name))?;
                let mut opts = skyphone::ios::session::IosSessionOptions::for_device(
                    ios_dev.udid,
                    ios_dev.is_simulator,
                    auth_file,
                    sd_url,
                );
                opts.device_name = device.name.clone();
                opts.platform = platform;
                opts.reasoning = prefs.reasoning;
                opts.speed = speed;
                opts.once = false;
                opts.max_duration = None;
                opts.instruction_rx = Some(instruction_rx);
                opts.stop_rx = Some(stop_rx);
                opts.voice_rx = Some(voice_rx);
                opts.observer = Some(observer.clone());
                // USB hotplug may preview locally. Only an explicit Start session
                // command may upgrade a Windows phone to a remote session.
                #[cfg(all(windows, feature = "windows-iphone-usb"))]
                skyphone::ios::session::run_usb_preview(opts, observer.speed.subscribe(), |usb| {
                    *self.usb_preview.lock().unwrap_or_else(|e| e.into_inner()) = usb;
                })
                .await?;
                #[cfg(target_os = "macos")]
                if signed_in {
                    skyphone::ios::session::run_ios_session(opts).await?;
                } else {
                    skyphone::ios::session::run_local_ios_preview(opts).await?;
                }
                return Ok(());
            }
            #[cfg(not(any(target_os = "macos", all(windows, feature = "windows-iphone-usb"))))]
            {
                anyhow::bail!("This platform has no iOS transport.");
            }
        }

        let adb = Adb::discover(None)?;
        ensure_server_binary().await?;
        let tier = StreamTier::default_for(ConnectionKind::from_serial(&device.id));
        let scrcpy = ScrcpyConfig {
            max_long_edge: 1056,
            fps: tier.fps,
            bitrate: tier.bitrate,
            display_id: None,
            video_codec: VideoCodec::H264,
            video_encoder: None,
            phone_audio: false,
            phone_mic: signed_in && mic == MicSource::Phone,
            keep_active: false,
        };
        let mut opts =
            SessionOptions::for_device(adb, device.id.clone(), scrcpy, auth_file, sd_url);
        opts.platform = platform;
        opts.restore_display_sleep = false;
        // The local preview decoder only supports H.264.
        opts.codec_fallback = false;
        opts.reasoning = prefs.reasoning;
        opts.speed = speed;
        opts.voice = false;
        opts.mic = mic;
        opts.once = false;
        opts.max_duration = None;
        opts.reconnect_policy = ReconnectPolicy::ScrcpyOnly;
        opts.max_retries = 3;
        opts.instruction_rx = Some(instruction_rx);
        opts.stop_rx = Some(stop_rx);
        opts.voice_rx = Some(voice_rx);
        opts.observer = Some(observer);
        if signed_in {
            run_session(opts).await?;
        } else {
            run_local_preview(opts).await?;
        }
        Ok(())
    }

    #[cfg(all(windows, feature = "windows-iphone-usb"))]
    pub async fn preview_touch(
        &self,
        device_id: &str,
        start: [f64; 2],
        end: [f64; 2],
        duration_ms: u64,
    ) -> Result<(), AppError> {
        use skyphone::ios::{build_wda_swipe_actions, build_wda_tap_actions, IosTransport};
        let _guard = self.transition.lock().await;
        let snap = self.snapshot();
        if snap.phase != AppPhase::PreviewOnly
            || !snap
                .active_device
                .is_some_and(|d| d.id == device_id && d.platform == "ios")
            || !start.iter().chain(&end).all(|v| (0.0..=1.0).contains(v))
        {
            return Err(AppError::new("not_connected"));
        }
        let usb = self
            .usb_preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upgrade()
            .ok_or_else(|| AppError::new("preview_ended"))?;
        let (w, h) = usb.geometry().oriented_physical();
        let pixel = |[x, y]: [f64; 2]| {
            (
                (x * (w - 1) as f64).round() as u32,
                (y * (h - 1) as f64).round() as u32,
            )
        };
        let (x, y) = pixel(start);
        let (u, v) = pixel(end);
        let action = if start == end {
            build_wda_tap_actions(x, y)
        } else {
            build_wda_swipe_actions(x, y, u, v, duration_ms.clamp(80, 1500))
        };
        usb.wda_actions(device_id, action)
            .await
            .map_err(|e| clean_error(&format!("{e:#}")))
    }

    fn start_preview_mailbox(self: &Arc<Self>) -> PreviewMailbox {
        let controller = Arc::downgrade(self);
        let mut last_dims = (0u32, 0u32);
        spawn_preview_worker(move |preview| {
            let dims = (preview.width, preview.height);
            if dims != last_dims {
                tracing::debug!("preview stream size: {}x{}", preview.width, preview.height);
                last_dims = dims;
            }
            let channel = controller.upgrade().and_then(|ctrl| {
                ctrl.frame_channel
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            });
            if let Some(ch) = channel {
                let _ = ch.send(tauri::ipc::InvokeResponseBody::Raw(preview.jpeg));
            }
        })
    }

    pub async fn send_instruction(&self, text: String) -> Result<(), AppError> {
        let snap = self.snapshot();
        if !snap.auth.signed_in {
            return Err(AppError::new("auth_required"));
        }
        if snap.phase == AppPhase::PreviewOnly {
            return Err(AppError::new("remote_unavailable"));
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(AppError::new("instruction_empty"));
        }
        let guard = self.session.lock().await;
        let handle = guard
            .as_ref()
            .ok_or_else(|| AppError::new("not_connected"))?;
        handle
            .instruction_tx
            .send(trimmed.to_owned())
            .map_err(|_| AppError::new("session_closing"))?;
        drop(guard);
        self.update(|core| core.set_instruction(Some(trimmed.to_owned())));
        Ok(())
    }

    pub async fn set_voice(&self, enabled: bool) -> Result<(), AppError> {
        let snap = self.snapshot();
        if enabled && !snap.auth.signed_in {
            return Err(AppError::new("auth_required"));
        }
        if enabled && snap.phase == AppPhase::PreviewOnly {
            return Err(AppError::new("remote_unavailable"));
        }
        let guard = self.session.lock().await;
        if let Some(handle) = guard.as_ref() {
            handle.voice_tx.send_replace(enabled);
        }
        drop(guard);
        self.update(|core| core.set_voice(enabled));
        Ok(())
    }

    pub async fn select_device(self: &Arc<Self>, id: Option<String>) {
        let target = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.select_device(id.clone());
            explicit_preview_target(&core.snapshot(), id.as_deref())
        };
        self.publish(&self.desktop_state());
        if let Some(dev) = target {
            let _transition = self.transition.lock().await;
            let current = self.snapshot();
            if !current.auth.signed_in
                && !current.phase.is_session_active()
                && current.selected_device.as_deref() == Some(dev.id.as_str())
            {
                let _ = self.start_device(dev).await;
            }
        }
    }

    pub fn set_onboarding_completed(&self, completed: bool) -> Result<DesktopState, AppError> {
        let state = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.set_onboarding_completed(completed)?;
            core.desktop_state()
        };
        self.publish(&state);
        Ok(state)
    }

    pub async fn update_preferences(
        self: &Arc<Self>,
        prefs: Preferences,
    ) -> Result<DesktopState, AppError> {
        let _transition = self.transition.lock().await;
        let (mic_changed, active_android, was_voice, state) = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let before = core.effective_mic();
            core.set_preferences(prefs)?;
            let after = core.effective_mic();
            let snap = core.snapshot();
            let active_android = snap
                .active_device
                .as_ref()
                .filter(|d| !d.platform.eq_ignore_ascii_case("ios"))
                .cloned();
            (
                before != after,
                active_android,
                snap.voice_enabled,
                core.desktop_state(),
            )
        };
        self.publish(&state);
        self.check_idle_plan();
        if mic_changed {
            if let Some(device) = active_android {
                self.start_device(device).await?;
                if was_voice {
                    self.set_voice(true).await?;
                }
            }
        }
        Ok(self.desktop_state())
    }

    pub async fn disconnect(&self) {
        let _transition = self.transition.lock().await;
        self.update(|core| core.suppress_autoconnect_current());
        self.stop_session_internal(None).await;
    }

    async fn stop_session_internal(&self, reason: Option<AppError>) {
        *self.retry.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let handle = self.session.lock().await.take();
        if let Some(mut h) = handle {
            h.stop_tx.send_replace(true);
            if tokio::time::timeout(Duration::from_secs(6), &mut h.join)
                .await
                .is_err()
            {
                tracing::warn!("session cleanup timed out; aborting task");
                h.join.abort();
                let _ = h.join.await;
            }
        }
        self.update(|core| core.on_session_ended(reason));
    }

    pub async fn shutdown(&self) {
        if let Some(task) = self.oauth_task.lock().await.take() {
            task.abort();
        }
        let _transition = self.transition.lock().await;
        self.stop_session_internal(None).await;
    }
}

struct DesktopObserver {
    controller: Arc<AppController>,
    mailbox: PreviewMailbox,
    grant: Arc<Mutex<Option<crate::fastest::Grant>>>,
    speed: watch::Sender<SpeedTier>,
    url: String,
}

impl DesktopObserver {
    fn register_retry(&self) -> tokio::sync::oneshot::Receiver<()> {
        let (signal, rx) = tokio::sync::oneshot::channel();
        *self
            .controller
            .retry
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(PreviewRetry {
            signal,
            speed: self.speed.clone(),
            url: self.url.clone(),
            grant: Arc::clone(&self.grant),
        });
        rx
    }
}

#[async_trait::async_trait]
impl SessionObserver for DesktopObserver {
    async fn authorize_model(
        &self,
        url: &str,
        model: &str,
        creds: &skyphone::auth::AuthCredentials,
    ) -> anyhow::Result<Option<reqwest::Client>> {
        if !crate::fastest::is_fastest(model) {
            return Ok(None);
        }
        let path = self
            .controller
            .core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .auth_file()
            .to_owned();
        let grant = self.grant.lock().unwrap_or_else(|e| e.into_inner()).take();
        Ok(Some(
            crate::fastest::authorize(&path, url, creds, grant).await?,
        ))
    }

    fn on_handshake_failed(
        &self,
        error: &skyphone::skydive::handshake::SkydiveError,
    ) -> Option<tokio::sync::oneshot::Receiver<()>> {
        use skyphone::skydive::handshake::SkydiveError;
        let app_error = match error {
            SkydiveError::Forbidden(reason) => AppError::from_skydive_http(403, reason),
            SkydiveError::Unauthorized => AppError::from_skydive_http(401, ""),
            SkydiveError::Http { status, .. } => AppError::from_skydive_http(*status, ""),
            SkydiveError::Transport(_) => AppError::from_skydive_http(0, ""),
        };
        let rx = self.register_retry();
        self.controller.update(|core| core.preview_only(app_error));
        Some(rx)
    }

    fn on_local_preview(&self) -> Option<tokio::sync::oneshot::Receiver<()>> {
        let rx = self.register_retry();
        self.controller.update(|core| core.enter_local_preview());
        let snap = self.controller.snapshot();
        let usb = crate::WINDOWS_IPHONE_USB
            && snap
                .active_device
                .as_ref()
                .is_some_and(|d| d.platform == "ios");
        if snap.auth.signed_in && !usb {
            let ctrl = Arc::clone(&self.controller);
            tauri::async_runtime::spawn(async move {
                let _ = ctrl.connect_device(snap.active_device.map(|d| d.id)).await;
            });
        }
        Some(rx)
    }

    fn on_phase(&self, phase: SessionPhase) {
        self.controller.update(|core| core.on_session_phase(phase));
    }

    fn on_telemetry(&self, telemetry: &SessionTelemetry) {
        self.controller.update(|core| core.on_telemetry(telemetry));
    }

    fn on_encoded_frame(&self, frame: EncodedVideoFrame) {
        self.mailbox.push_h264(frame);
    }

    fn on_preview_image(&self, bytes: &[u8], is_jpeg: bool) {
        self.mailbox.push_image(bytes, is_jpeg);
    }

    fn on_action(&self, action: &ActionLogEntry) {
        self.controller.update(|core| core.on_action(action));
    }
}

pub fn should_scan_devices(shutting_down: bool) -> bool {
    !shutting_down
}

/// Selecting an online device while signed out starts local preview only for that exact device.
/// A stale selection (e.g. an emulator that just shut down) must never fall back to another phone.
pub(crate) fn explicit_preview_target(
    snap: &AppSnapshot,
    id: Option<&str>,
) -> Option<DeviceSummary> {
    if snap.auth.signed_in || snap.phase.is_session_active() {
        return None;
    }
    let want = id?;
    snap.devices
        .iter()
        .find(|d| d.id == want && d.is_online())
        .cloned()
}

pub(crate) async fn poll_core_devices<F, Fut>(
    core: &Mutex<AppCore>,
    shutting_down: bool,
    poll: F,
) -> Option<(Option<DeviceSummary>, Vec<DeviceSummary>)>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Vec<DeviceSummary>>,
{
    if !should_scan_devices(shutting_down) {
        return None;
    }
    let can_scan = {
        let mut core = core.lock().unwrap_or_else(|e| e.into_inner());
        core.refresh_auth();
        core.snapshot().can_scan_devices()
    };
    if !can_scan {
        return None;
    }
    let devices = poll().await;
    if !should_scan_devices(shutting_down) {
        return None;
    }
    let mut core = core.lock().unwrap_or_else(|e| e.into_inner());
    let auto_target = core.apply_devices(devices.clone());
    Some((auto_target, devices))
}

pub fn resolve_device_mic(
    prefs: &Preferences,
    device: &DeviceSummary,
) -> Result<MicSource, AppError> {
    let mic = MicSource::parse_opt(&prefs.mic)
        .ok_or_else(|| AppError::new("invalid_mic").with_param("value", &prefs.mic))?;
    if mic == MicSource::Phone && device.platform.eq_ignore_ascii_case("ios") {
        return Err(AppError::new("ios_phone_mic"));
    }
    Ok(mic)
}

pub fn clean_error(raw: &str) -> AppError {
    AppError::from_raw(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_preview_upgrades_in_place_with_the_authorized_speed() {
        let (speed, bridge) = watch::channel(SpeedTier::Default);
        let retry = PreviewRetry {
            signal: tokio::sync::oneshot::channel().0,
            speed,
            url: String::new(),
            grant: Arc::new(Mutex::new(None)),
        };
        assert!(!retry.reuse_stream(SpeedTier::Ultrafast, false));
        assert_eq!(*bridge.borrow(), SpeedTier::Default);
        assert!(retry.reuse_stream(SpeedTier::Ultrafast, true));
        assert_eq!(*bridge.borrow(), SpeedTier::Ultrafast);
        assert!(retry.reuse_stream(SpeedTier::Default, true));
        assert_eq!(*bridge.borrow(), SpeedTier::Default);
    }

    #[test]
    fn usb_errors_and_localized_connection_survive_the_desktop_boundary() {
        let detail = "iPhone USB: ModuleNotFoundError: No module named 'av'";
        let locale = LocaleBundle::new(Some("en"));
        assert_eq!(clean_error(detail).localize(&locale), detail);
        let device = DeviceSummary {
            platform: "ios".to_owned(),
            connection: "usb".to_owned(),
            ..DeviceSummary::default()
        };
        assert_eq!(device.localized_detail("en"), "iOS · USB");
    }

    #[test]
    fn error_messages_are_actionable_and_truncated() {
        assert_eq!(
            clean_error("handshake failed: HTTP 403").code,
            "access_denied"
        );
        assert_eq!(clean_error("adb not found in PATH").code, "adb_missing");
        assert_eq!(
            clean_error("WebDriverAgent at 127.0.0.1 failed").code,
            "wda_unreachable"
        );
        assert_eq!(clean_error("HTTP 401 unauthorized").code, "auth_expired");
        assert_eq!(
            clean_error("Address already in use (os error 48)").code,
            "port_in_use"
        );
        assert_eq!(
            clean_error("first line\nsecond").detail.as_deref(),
            Some("first line")
        );
    }

    #[test]
    fn resolves_desktop_mic_for_android_and_rejects_phone_mic_on_ios() {
        let android = DeviceSummary {
            id: "usb-1".to_owned(),
            platform: "android".to_owned(),
            name: "PHY110".to_owned(),
            ..DeviceSummary::default()
        };
        let ios = DeviceSummary {
            id: "sim-1".to_owned(),
            platform: "ios".to_owned(),
            name: "iPhone".to_owned(),
            ..DeviceSummary::default()
        };
        let mut prefs = Preferences::default();
        assert_eq!(
            resolve_device_mic(&prefs, &android).unwrap(),
            MicSource::Computer
        );
        prefs.mic = "phone".to_owned();
        assert_eq!(
            resolve_device_mic(&prefs, &android).unwrap(),
            MicSource::Phone
        );
        let err = resolve_device_mic(&prefs, &ios).unwrap_err();
        assert_eq!(err.code, "ios_phone_mic");
    }

    fn test_core(auth_file: std::path::PathBuf) -> AppCore {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.keep().join("config.json");
        AppCore::with_config_path(auth_file, cfg)
    }

    fn emulator_device() -> DeviceSummary {
        DeviceSummary {
            id: "emulator-5590".to_owned(),
            platform: "android".to_owned(),
            name: "sdk_gphone64_arm64".to_owned(),
            detail: "Android 15 · Emulator".to_owned(),
            os_version: Some("15".to_owned()),
            is_simulator: true,
            width: 480,
            height: 1056,
            status: "online".to_owned(),
            connection: "emulator".to_owned(),
        }
    }

    #[tokio::test]
    async fn signed_out_polling_and_manual_refresh_scan_devices_until_shutdown() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        assert!(should_scan_devices(false));
        assert!(!should_scan_devices(true));

        let core = Mutex::new(test_core(std::path::PathBuf::from(
            "/nonexistent/auth.json",
        )));
        assert!(!core.lock().unwrap().snapshot().auth.signed_in);

        let calls = AtomicUsize::new(0);
        let dev = emulator_device();

        // Background poll while signed out must invoke the poller and surface devices.
        let (auto_target, devices) = poll_core_devices(&core, false, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            vec![dev.clone()]
        })
        .await
        .expect("signed-out poll should scan");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(devices.len(), 1);
        assert_eq!(
            auto_target.as_ref().map(|d| d.id.as_str()),
            Some("emulator-5590")
        );
        {
            let mut guard = core.lock().unwrap();
            guard.begin_connect(&dev).unwrap();
            guard.enter_local_preview();
        }

        // Manual refresh while signed out also scans, preserves local preview, and toggles refreshing.
        core.lock().unwrap().set_refreshing(true);
        assert!(core.lock().unwrap().snapshot().refreshing);
        let mut multi = vec![
            emulator_device(),
            DeviceSummary {
                id: "usb-unauth".to_owned(),
                status: "unauthorized".to_owned(),
                ..DeviceSummary::default()
            },
        ];
        let (auto_target, devices) = poll_core_devices(&core, false, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            multi.clone()
        })
        .await
        .expect("manual refresh should scan while signed out");
        core.lock().unwrap().set_refreshing(false);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(devices.len(), 2);
        assert!(auto_target.is_none());
        let snap = core.lock().unwrap().snapshot();
        assert!(!snap.refreshing);
        assert_eq!(snap.phase, AppPhase::PreviewOnly);
        assert!(!snap.can_preview());
        assert!(!snap.can_control_remote());

        // Shutdown stops further scans.
        assert!(poll_core_devices(&core, true, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Vec::new()
        })
        .await
        .is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        multi.clear();
    }

    #[tokio::test]
    async fn signed_in_polling_preserves_existing_autoconnect_behavior() {
        let dir = tempfile::tempdir().unwrap();
        let auth_file = dir.path().join("auth.json");
        skyphone::auth::save_credentials(
            &auth_file,
            &skyphone::auth::AuthCredentials {
                access_token: "token".to_owned(),
                refresh_token: Some("refresh".to_owned()),
                account_id: "acct-1".to_owned(),
                expires_at: skyphone::auth::now_unix_secs() + 3600,
                plan_type: Some("pro".to_owned()),
                email: Some("user@example.com".to_owned()),
            },
        )
        .unwrap();
        let core = Mutex::new(test_core(auth_file));
        let (auto_target, _) =
            poll_core_devices(&core, false, || async { vec![emulator_device()] })
                .await
                .expect("signed-in poll");
        assert_eq!(auto_target.map(|d| d.id), Some("emulator-5590".to_owned()));
        let snap = core.lock().unwrap().snapshot();
        assert!(snap.auth.signed_in);
        assert_eq!(snap.phase, AppPhase::DeviceFound);
        assert!(snap.can_preview());
    }

    #[test]
    fn signed_out_select_device_previews_only_exact_online_id_never_stale_fallback() {
        let mut core = test_core(std::path::PathBuf::from("/nonexistent/auth.json"));
        let phone = DeviceSummary {
            id: "device-serial".to_owned(),
            platform: "android".to_owned(),
            name: "PHY110".to_owned(),
            status: "online".to_owned(),
            ..DeviceSummary::default()
        };
        let emu = emulator_device();
        core.apply_devices(vec![phone.clone(), emu.clone()]);
        let snap = core.snapshot();
        assert_eq!(snap.selected_device.as_deref(), Some("device-serial"));
        assert_eq!(
            explicit_preview_target(&snap, Some("emulator-5590")).map(|d| d.id),
            Some("emulator-5590".to_owned())
        );
        // If the emulator vanished in a poll before the click arrived, never preview device-serial.
        core.apply_devices(vec![phone]);
        let stale = core.snapshot();
        assert_eq!(stale.selected_device.as_deref(), Some("device-serial"));
        assert!(explicit_preview_target(&stale, Some("emulator-5590")).is_none());
    }
}

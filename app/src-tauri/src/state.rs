use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use skyphone::auth::{
    display_plan, existing_codex_auth_file, inspect_status, is_paid_plan, now_unix_secs, AuthStatus,
};
use skyphone::cli::MicSource;
use skyphone::i18n::{params, translate, LocaleBundle};
use skyphone::skydive::{ActionLogEntry, SessionPhase, SessionTelemetry};

use crate::config::{default_config_path, load_preferences, save_preferences, Preferences};
use crate::error::AppError;
use crate::view::{connection_key, derive_view, DesktopState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppPhase {
    #[default]
    Idle,
    SignedOut,
    DeviceFound,
    Connecting,
    PreviewOnly,
    Streaming,
    Controlling,
    Reconnecting,
    Error,
}

impl AppPhase {
    pub fn is_session_active(self) -> bool {
        matches!(
            self,
            Self::Connecting
                | Self::PreviewOnly
                | Self::Streaming
                | Self::Controlling
                | Self::Reconnecting
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuthSnapshot {
    pub signed_in: bool,
    pub email: Option<String>,
    pub account_id: Option<String>,
    pub plan: Option<String>,
    pub is_paid: bool,
    pub plan_notice: Option<String>,
    pub expires_at: Option<String>,
    pub codex_available: bool,
    pub oauth_waiting: bool,
}

fn default_device_status() -> String {
    "online".to_owned()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceSummary {
    pub id: String,
    pub platform: String,
    pub name: String,
    pub detail: String,
    pub is_simulator: bool,
    pub width: u32,
    pub height: u32,
    #[serde(default = "default_device_status")]
    pub status: String,
    #[serde(default)]
    pub connection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
}

impl DeviceSummary {
    pub fn is_online(&self) -> bool {
        self.status.is_empty() || self.status == "online"
    }

    pub fn localized_detail(&self, locale: &str) -> String {
        let conn = translate(
            locale,
            connection_key(self),
            &skyphone::i18n::MessageMap::new(),
        );
        if self.status == "unauthorized" {
            return translate(
                locale,
                "device.detail.unauthorized",
                &params(&[("connection", &conn)]),
            );
        }
        if !self.is_online() {
            return translate(
                locale,
                "device.detail.offline",
                &params(&[("connection", &conn)]),
            );
        }
        if let Some(ver) = &self.os_version {
            let key = if self.platform.eq_ignore_ascii_case("ios") {
                "device.detail.ios"
            } else {
                "device.detail.android"
            };
            return translate(
                locale,
                key,
                &params(&[("version", ver), ("connection", &conn)]),
            );
        }
        if self.platform.eq_ignore_ascii_case("ios") {
            return translate(
                locale,
                "device.detail.iosNoVersion",
                &params(&[("connection", &conn)]),
            );
        }
        self.detail.clone()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ActionEvent {
    pub id: String,
    pub kind: String,
    pub raw_type: String,
    pub status: String,
    pub timestamp_ms: f64,
}

pub const MAX_ACTION_EVENTS: usize = 60;
pub const MAX_ACTIVITY_LOGS: usize = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TelemetrySnapshot {
    pub fps: f64,
    pub bitrate_kbps: u32,
    pub rtt_ms: Option<f64>,
    pub width: u32,
    pub height: u32,
    pub actions_executed: u64,
    pub frames_received: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppSnapshot {
    #[serde(skip)]
    pub fastest_plan: crate::fastest::Plan,
    pub phase: AppPhase,
    pub auth: AuthSnapshot,
    pub devices: Vec<DeviceSummary>,
    pub selected_device: Option<String>,
    pub active_device: Option<DeviceSummary>,
    pub telemetry: TelemetrySnapshot,
    pub voice_enabled: bool,
    pub preferences: Preferences,
    pub mic_source: String,
    pub mic_label: String,
    pub last_action: Option<String>,
    #[serde(default)]
    pub actions: Vec<ActionEvent>,
    #[serde(default)]
    pub activity_log: Vec<String>,
    #[serde(default)]
    pub current_instruction: Option<String>,
    #[serde(default)]
    pub instruction_sent_ms: Option<f64>,
    pub error: Option<AppError>,
    #[serde(default)]
    pub error_kind: Option<String>,
    #[serde(default)]
    pub refreshing: bool,
    pub status_line: String,
    pub tray_title: String,
}

impl AppSnapshot {
    /// Foreground device polling never depends on ChatGPT sign-in.
    pub fn can_scan_devices(&self) -> bool {
        true
    }

    pub fn preview_target(&self) -> Option<&DeviceSummary> {
        self.selected_device
            .as_ref()
            .and_then(|id| self.devices.iter().find(|d| &d.id == id && d.is_online()))
            .or_else(|| self.devices.iter().find(|d| d.is_online()))
    }

    /// Local scrcpy/iOS preview requires only an online device, never a ChatGPT account.
    pub fn can_preview(&self) -> bool {
        !self.phase.is_session_active() && self.preview_target().is_some()
    }

    /// Remote Skydive control requires both sign-in and an established remote stream.
    pub fn can_control_remote(&self) -> bool {
        self.auth.signed_in && matches!(self.phase, AppPhase::Streaming | AppPhase::Controlling)
    }
}

pub fn now_epoch_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or_default()
}

pub struct AppCore {
    fastest_status: crate::fastest::Status,
    auth_file: PathBuf,
    config_path: PathBuf,
    bundle: LocaleBundle,
    snapshot: AppSnapshot,
    suppressed_autoconnect: Option<String>,
    raw_logs: Vec<LogLine>,
    auth_expires_unix: Option<i64>,
}

#[derive(Debug, Clone)]
enum LogLine {
    Key(&'static str, Vec<(String, String)>),
    Raw(String),
}

impl AppCore {
    pub fn new(auth_file: PathBuf) -> Self {
        let config_path = default_config_path();
        Self::with_config_path(auth_file, config_path)
    }

    pub fn with_config_path(auth_file: PathBuf, config_path: PathBuf) -> Self {
        let prefs = load_preferences(&config_path);
        let bundle = LocaleBundle::new(prefs.language.as_deref());
        let mut core = Self {
            fastest_status: Default::default(),
            auth_file,
            config_path,
            bundle,
            snapshot: AppSnapshot {
                preferences: prefs,
                ..AppSnapshot::default()
            },
            suppressed_autoconnect: None,
            raw_logs: Vec::new(),
            auth_expires_unix: None,
        };
        core.refresh_auth();
        core.sync_labels();
        core
    }

    pub fn snapshot(&self) -> AppSnapshot {
        self.snapshot.clone()
    }

    pub fn bundle(&self) -> &LocaleBundle {
        &self.bundle
    }

    pub fn desktop_state(&self) -> DesktopState {
        let mut snapshot = self.snapshot.clone();
        snapshot.fastest_plan = self.fastest_status.displayed();
        let view = derive_view(&snapshot, &self.bundle, now_epoch_ms());
        DesktopState {
            snapshot,
            i18n: self.bundle.clone(),
            view,
        }
    }

    pub fn auth_file(&self) -> &Path {
        &self.auth_file
    }

    pub fn target_device(&self) -> Option<&DeviceSummary> {
        if let Some(active) = &self.snapshot.active_device {
            return Some(active);
        }
        if let Some(sel) = &self.snapshot.selected_device {
            if let Some(dev) = self.snapshot.devices.iter().find(|d| &d.id == sel) {
                return Some(dev);
            }
        }
        self.snapshot.devices.first()
    }

    pub fn effective_mic(&self) -> MicSource {
        let requested = MicSource::parse_opt(&self.snapshot.preferences.mic).unwrap_or_default();
        if requested == MicSource::Phone
            && self
                .target_device()
                .is_some_and(|d| d.platform.eq_ignore_ascii_case("ios"))
        {
            return MicSource::Computer;
        }
        requested
    }

    fn normalize_mic_for_target(&mut self) {
        if self
            .target_device()
            .is_some_and(|d| d.platform.eq_ignore_ascii_case("ios"))
            && MicSource::parse_opt(&self.snapshot.preferences.mic) == Some(MicSource::Phone)
        {
            self.snapshot.preferences.mic = "computer".to_owned();
        }
    }

    fn clear_fastest_error(&mut self) {
        if matches!(
            self.snapshot.error_kind.as_deref(),
            Some("fastest_required" | "fastest_unknown")
        ) {
            if self.snapshot.phase == AppPhase::PreviewOnly {
                self.snapshot.error = None;
                self.snapshot.error_kind = None;
            } else {
                self.on_session_ended(None);
            }
        }
    }

    pub fn begin_plan_check(&mut self) -> Option<(u64, skyphone::auth::AuthCredentials)> {
        if !self.snapshot.auth.signed_in
            || self.snapshot.preferences.speed != "ultrafast"
            || !matches!(self.snapshot.phase, AppPhase::Idle | AppPhase::DeviceFound)
        {
            return None;
        }
        let generation = self.fastest_status.begin()?;
        let creds = skyphone::auth::load_credentials(&self.auth_file).ok()?;
        Some((generation, creds))
    }

    pub fn finish_plan_check(&mut self, generation: u64, plan: crate::fastest::Plan) {
        self.refresh_auth();
        self.fastest_status.finish(generation, plan);
    }

    pub fn refresh_auth(&mut self) {
        let previous_account = self.snapshot.auth.account_id.clone();
        let status = inspect_status(&self.auth_file, now_unix_secs());
        let codex_available = existing_codex_auth_file().is_some();
        self.fastest_status.sync(match &status {
            AuthStatus::SignedIn { creds, .. }
                if self.snapshot.preferences.speed == "ultrafast" =>
            {
                Some(creds)
            }
            _ => None,
        });
        self.snapshot.auth = match status {
            AuthStatus::SignedIn {
                creds,
                expired,
                can_refresh,
            } if !expired || can_refresh => {
                self.auth_expires_unix = Some(creds.expires_at);
                AuthSnapshot {
                    signed_in: true,
                    email: creds.email.clone(),
                    account_id: Some(creds.account_id.clone()),
                    plan: Some(display_plan(creds.plan_type.as_deref()).to_owned()),
                    is_paid: is_paid_plan(creds.plan_type.as_deref()),
                    plan_notice: (!is_paid_plan(creds.plan_type.as_deref()))
                        .then(|| self.bundle.t("notice.free.body")),
                    expires_at: Some(skyphone::i18n::format_expiry_localized(
                        &self.bundle,
                        creds.expires_at,
                        now_unix_secs(),
                    )),
                    codex_available,
                    oauth_waiting: self.snapshot.auth.oauth_waiting,
                }
            }
            _ => {
                self.auth_expires_unix = None;
                AuthSnapshot {
                    codex_available,
                    oauth_waiting: self.snapshot.auth.oauth_waiting,
                    ..AuthSnapshot::default()
                }
            }
        };
        if self.snapshot.auth.account_id != previous_account {
            self.clear_fastest_error();
        }
        if !self.snapshot.auth.signed_in
            && matches!(self.snapshot.phase, AppPhase::Idle | AppPhase::DeviceFound)
        {
            self.snapshot.phase = AppPhase::SignedOut;
        } else if self.snapshot.auth.signed_in && self.snapshot.phase == AppPhase::SignedOut {
            self.snapshot.phase = if self.snapshot.devices.is_empty() {
                AppPhase::Idle
            } else {
                AppPhase::DeviceFound
            };
        }
        self.sync_labels();
    }

    pub fn set_oauth_waiting(&mut self, waiting: bool) {
        self.snapshot.auth.oauth_waiting = waiting;
        self.sync_labels();
    }

    pub fn signed_out(&mut self) {
        self.snapshot.active_device = None;
        self.snapshot.telemetry = TelemetrySnapshot::default();
        self.snapshot.phase = AppPhase::SignedOut;
        self.snapshot.error = None;
        self.snapshot.error_kind = None;
        self.snapshot.current_instruction = None;
        self.snapshot.instruction_sent_ms = None;
        self.snapshot.actions.clear();
        self.snapshot.activity_log.clear();
        self.raw_logs.clear();
        self.refresh_auth();
    }

    pub fn set_refreshing(&mut self, refreshing: bool) {
        self.snapshot.refreshing = refreshing;
    }

    pub fn set_instruction(&mut self, text: Option<String>) {
        if let Some(t) = &text {
            self.push_log_key("status.log.instruction", &[("text", t)]);
            self.snapshot.instruction_sent_ms = Some(now_epoch_ms());
        } else {
            self.snapshot.instruction_sent_ms = None;
        }
        self.snapshot.current_instruction = text;
    }

    fn push_log_line(&mut self, line: LogLine) {
        if self.raw_logs.len() >= MAX_ACTIVITY_LOGS {
            let drop = self.raw_logs.len() - MAX_ACTIVITY_LOGS + 1;
            self.raw_logs.drain(..drop);
        }
        self.raw_logs.push(line);
        self.rebuild_logs();
    }

    pub fn push_log(&mut self, line: String) {
        self.push_log_line(LogLine::Raw(line));
    }

    fn push_log_key(&mut self, key: &'static str, pairs: &[(&str, &str)]) {
        let owned = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        self.push_log_line(LogLine::Key(key, owned));
    }

    fn rebuild_logs(&mut self) {
        self.snapshot.activity_log = self
            .raw_logs
            .iter()
            .map(|line| match line {
                LogLine::Raw(s) => s.clone(),
                LogLine::Key(key, pairs) => {
                    let refs: Vec<(&str, &str)> = pairs
                        .iter()
                        .map(|(k, v)| (k.as_str(), v.as_str()))
                        .collect();
                    self.bundle.format(key, &params(&refs))
                }
            })
            .collect();
    }

    /// Applies a fresh device poll. Returns a device to auto-connect when exactly one eligible
    /// device is online and auto-connect is enabled (local preview when signed out, full session
    /// when signed in).
    pub fn apply_devices(&mut self, mut devices: Vec<DeviceSummary>) -> Option<DeviceSummary> {
        for d in &mut devices {
            if d.name.trim().is_empty() {
                d.name = self.bundle.t("device.genericAndroid");
            }
            d.detail = d.localized_detail(&self.bundle.locale);
        }
        if let Some(id) = &self.suppressed_autoconnect {
            if !devices.iter().any(|d| &d.id == id) {
                self.suppressed_autoconnect = None;
            }
        }
        self.snapshot.devices = devices;
        let first_online = self
            .snapshot
            .devices
            .iter()
            .find(|d| d.is_online())
            .or_else(|| self.snapshot.devices.first())
            .map(|d| d.id.clone());
        if let Some(sel) = &self.snapshot.selected_device {
            if !self.snapshot.devices.iter().any(|d| &d.id == sel) {
                self.snapshot.selected_device = first_online;
            }
        } else {
            self.snapshot.selected_device = first_online;
        }

        let idle_phase = if self.snapshot.auth.signed_in {
            AppPhase::DeviceFound
        } else {
            AppPhase::SignedOut
        };
        let mut auto_target = None;
        if !self.snapshot.phase.is_session_active() {
            if self.snapshot.devices.is_empty() {
                self.snapshot.phase = if self.snapshot.auth.signed_in {
                    AppPhase::Idle
                } else {
                    AppPhase::SignedOut
                };
                self.snapshot.error = None;
                self.snapshot.error_kind = None;
            } else if self.snapshot.phase != AppPhase::Error
                || self.suppressed_autoconnect.is_none()
            {
                self.snapshot.error = None;
                self.snapshot.error_kind = None;
                self.snapshot.phase = idle_phase;
                let mut online = self.snapshot.devices.iter().filter(|d| d.is_online());
                let only = online.next();
                if self.snapshot.preferences.auto_connect
                    && online.next().is_none()
                    && self.snapshot.phase != AppPhase::Error
                {
                    if let Some(only) = only {
                        if self.suppressed_autoconnect.as_deref() != Some(only.id.as_str()) {
                            auto_target = Some(only.clone());
                        }
                    }
                }
            }
        }
        self.normalize_mic_for_target();
        self.sync_labels();
        auto_target
    }

    pub fn begin_connect(&mut self, device: &DeviceSummary) -> Result<(), AppError> {
        if !device.is_online() {
            let err = if device.status == "unauthorized" {
                AppError::new("unauthorized")
            } else {
                AppError::new("device_disconnected").with_param("name", device.name.clone())
            };
            self.snapshot.error_kind = Some(err.kind().to_owned());
            self.snapshot.error = Some(err.clone());
            self.snapshot.phase = AppPhase::Error;
            self.sync_labels();
            return Err(err);
        }
        self.suppressed_autoconnect = None;
        self.snapshot.selected_device = Some(device.id.clone());
        self.snapshot.active_device = Some(device.clone());
        self.normalize_mic_for_target();
        self.snapshot.telemetry = TelemetrySnapshot::default();
        self.snapshot.last_action = None;
        self.snapshot.actions.clear();
        self.snapshot.activity_log.clear();
        self.raw_logs.clear();
        self.snapshot.current_instruction = None;
        self.snapshot.instruction_sent_ms = None;
        self.snapshot.error = None;
        self.snapshot.error_kind = None;
        self.snapshot.phase = AppPhase::Connecting;
        self.push_log_key(
            "status.log.connecting",
            &[("name", &device.name), ("detail", &device.detail)],
        );
        self.sync_labels();
        Ok(())
    }

    pub fn enter_local_preview(&mut self) {
        if self.snapshot.active_device.is_some() {
            self.snapshot.phase = AppPhase::PreviewOnly;
            self.snapshot.error = None;
            self.snapshot.error_kind = None;
            self.snapshot.voice_enabled = false;
            self.push_log_key("status.log.localPreview", &[]);
            self.sync_labels();
        }
    }

    pub fn preview_only(&mut self, error: AppError) {
        if self.snapshot.active_device.is_some() {
            let reason = error.localize(&self.bundle);
            self.snapshot.phase = AppPhase::PreviewOnly;
            self.snapshot.error_kind = Some(error.kind().to_owned());
            self.snapshot.error = Some(error);
            self.snapshot.voice_enabled = false;
            self.push_log_key("status.log.previewOnly", &[("reason", &reason)]);
            self.sync_labels();
        }
    }

    pub fn on_session_phase(&mut self, phase: SessionPhase) {
        if self.snapshot.active_device.is_none() {
            return;
        }
        let prev = self.snapshot.phase;
        self.snapshot.phase = match phase {
            SessionPhase::Connecting => AppPhase::Connecting,
            SessionPhase::Reconnecting => {
                if prev != AppPhase::Reconnecting {
                    self.push_log_key("status.log.streamInterrupted", &[]);
                }
                AppPhase::Reconnecting
            }
            SessionPhase::Streaming => {
                if prev == AppPhase::Connecting
                    || prev == AppPhase::Reconnecting
                    || prev == AppPhase::PreviewOnly
                {
                    self.push_log_key(
                        if prev == AppPhase::Reconnecting {
                            "status.log.streamRestored"
                        } else {
                            "status.log.streamConnected"
                        },
                        &[],
                    );
                }
                self.snapshot.error = None;
                self.snapshot.error_kind = None;
                AppPhase::Streaming
            }
            SessionPhase::Controlling => AppPhase::Controlling,
        };
        self.sync_labels();
    }

    pub fn on_telemetry(&mut self, t: &SessionTelemetry) {
        self.snapshot.telemetry = TelemetrySnapshot {
            fps: t.fps,
            bitrate_kbps: t.bitrate_kbps,
            rtt_ms: t.rtt_ms,
            width: t.width,
            height: t.height,
            actions_executed: t.actions_executed,
            frames_received: t.frames_received,
        };
        if let Some(dev) = self.snapshot.active_device.as_mut() {
            if !t.device_name.trim().is_empty() {
                dev.name = short_device_name(&t.device_name);
            }
            if t.width > 0 && t.height > 0 {
                dev.width = t.width;
                dev.height = t.height;
            }
        }
        self.sync_labels();
    }

    pub fn on_action(&mut self, action: &ActionLogEntry) {
        let kind = normalize_action_kind(&action.command_type);
        self.snapshot.last_action = Some(format!("{kind} · {}", action.status));
        self.push_log(format!("{kind} · {}", action.status));
        if self.snapshot.actions.len() >= MAX_ACTION_EVENTS {
            let drop = self.snapshot.actions.len() - MAX_ACTION_EVENTS + 1;
            self.snapshot.actions.drain(..drop);
        }
        self.snapshot.actions.push(ActionEvent {
            id: action.command_id.clone(),
            kind: kind.to_owned(),
            raw_type: action.command_type.clone(),
            status: action.status.clone(),
            timestamp_ms: action.timestamp_ms,
        });
        self.sync_labels();
    }

    pub fn on_session_ended(&mut self, error: Option<AppError>) {
        if self.snapshot.active_device.is_some() {
            self.suppress_autoconnect_current();
        }
        self.snapshot.active_device = None;
        self.snapshot.voice_enabled = false;
        self.snapshot.telemetry = TelemetrySnapshot::default();
        self.snapshot.current_instruction = None;
        self.snapshot.instruction_sent_ms = None;
        match error {
            Some(err) => {
                self.snapshot.error_kind = Some(err.kind().to_owned());
                self.snapshot.error = Some(err);
                self.snapshot.phase = AppPhase::Error;
            }
            None => {
                self.snapshot.error = None;
                self.snapshot.error_kind = None;
                self.snapshot.phase = if !self.snapshot.auth.signed_in {
                    AppPhase::SignedOut
                } else if self.snapshot.devices.is_empty() {
                    AppPhase::Idle
                } else {
                    AppPhase::DeviceFound
                };
            }
        }
        self.sync_labels();
    }

    pub fn suppress_autoconnect_current(&mut self) {
        if let Some(dev) = &self.snapshot.active_device {
            self.suppressed_autoconnect = Some(dev.id.clone());
        } else if self.snapshot.devices.len() == 1 {
            self.suppressed_autoconnect = Some(self.snapshot.devices[0].id.clone());
        }
    }

    pub fn set_voice(&mut self, enabled: bool) {
        self.snapshot.voice_enabled = enabled;
        self.sync_labels();
    }

    pub fn select_device(&mut self, id: Option<String>) {
        if let Some(want) = id {
            if self.snapshot.devices.iter().any(|d| d.id == want) {
                self.snapshot.selected_device = Some(want);
            }
        }
        self.normalize_mic_for_target();
        self.sync_labels();
    }

    pub fn set_onboarding_completed(&mut self, completed: bool) -> Result<(), AppError> {
        let mut prefs = self.snapshot.preferences.clone();
        prefs.onboarding_completed = completed;
        save_preferences(&self.config_path, &prefs)?;
        self.snapshot.preferences = prefs;
        Ok(())
    }

    pub fn set_preferences(&mut self, prefs: Preferences) -> Result<(), AppError> {
        let mut prefs = prefs.validate()?;
        let mic = MicSource::parse_opt(&prefs.mic).unwrap_or_default();
        if mic == MicSource::Phone
            && self
                .target_device()
                .is_some_and(|d| d.platform.eq_ignore_ascii_case("ios"))
        {
            return Err(AppError::new("ios_phone_mic"));
        }
        prefs.mic = mic.as_str().to_owned();
        save_preferences(&self.config_path, &prefs)?;
        let prev_locale = self.bundle.locale.clone();
        self.bundle = LocaleBundle::new(prefs.language.as_deref());
        let speed_changed = self.snapshot.preferences.speed != prefs.speed;
        self.snapshot.preferences = prefs;
        if speed_changed && self.snapshot.preferences.speed == "ultrafast" {
            self.refresh_auth();
        }
        if self.snapshot.preferences.speed == "default" {
            self.fastest_status.sync(None);
            self.clear_fastest_error();
        }
        if self.bundle.locale != prev_locale {
            for d in &mut self.snapshot.devices {
                d.detail = d.localized_detail(&self.bundle.locale);
            }
            if let Some(active) = &mut self.snapshot.active_device {
                active.detail = active.localized_detail(&self.bundle.locale);
            }
            if let Some(exp) = self.auth_expires_unix {
                self.snapshot.auth.expires_at = Some(skyphone::i18n::format_expiry_localized(
                    &self.bundle,
                    exp,
                    now_unix_secs(),
                ));
            }
            self.snapshot.auth.plan_notice = (self.snapshot.auth.signed_in
                && !self.snapshot.auth.is_paid)
                .then(|| self.bundle.t("notice.free.body"));
            self.rebuild_logs();
        }
        self.sync_labels();
        Ok(())
    }

    pub fn sync_labels(&mut self) {
        let mic = self.effective_mic();
        let mic_key = match mic {
            MicSource::Computer => "composer.mic.computer",
            MicSource::Phone => "composer.mic.phone",
        };
        let mic_label = self.bundle.t(mic_key);
        let status_line = compute_status_line(&self.snapshot, &self.bundle);
        let tray_title = compute_tray_title(&self.snapshot, &self.bundle);
        let status_line = if self.snapshot.voice_enabled && self.snapshot.phase.is_session_active()
        {
            format!("{status_line} · {mic_label}")
        } else {
            status_line
        };
        self.snapshot.mic_source = mic.as_str().to_owned();
        self.snapshot.mic_label = mic_label;
        self.snapshot.status_line = status_line;
        self.snapshot.tray_title = tray_title;
    }
}

pub fn short_device_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((first, _)) = trimmed.split_once(" (") {
        if !first.trim().is_empty() {
            return first.trim().to_owned();
        }
    }
    trimmed.to_owned()
}

pub fn compute_status_line(s: &AppSnapshot, bundle: &LocaleBundle) -> String {
    let dev_name = s
        .active_device
        .as_ref()
        .map(|d| short_device_name(&d.name))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| bundle.t("status.phoneFallback"));
    match s.phase {
        AppPhase::SignedOut => {
            if s.devices.len() == 1 {
                bundle.format(
                    "status.ready",
                    &params(&[("name", &short_device_name(&s.devices[0].name))]),
                )
            } else if !s.devices.is_empty() {
                bundle.format(
                    "status.devicesFound",
                    &params(&[("count", &s.devices.len().to_string())]),
                )
            } else {
                bundle.t("status.signedOut")
            }
        }
        AppPhase::Idle => bundle.t("status.idle"),
        AppPhase::DeviceFound => {
            if s.devices.len() == 1 {
                bundle.format(
                    "status.ready",
                    &params(&[("name", &short_device_name(&s.devices[0].name))]),
                )
            } else {
                bundle.format(
                    "status.devicesFound",
                    &params(&[("count", &s.devices.len().to_string())]),
                )
            }
        }
        AppPhase::Connecting => {
            let name = s
                .active_device
                .as_ref()
                .map(|d| short_device_name(&d.name))
                .unwrap_or_else(|| bundle.t("status.deviceFallback"));
            bundle.format("status.connecting", &params(&[("name", &name)]))
        }
        AppPhase::Reconnecting => {
            bundle.format("status.reconnecting", &params(&[("name", &dev_name)]))
        }
        AppPhase::PreviewOnly => {
            bundle.format("status.previewOnly", &params(&[("name", &dev_name)]))
        }
        AppPhase::Streaming => {
            let fps = s.telemetry.fps.round().max(0.0) as u32;
            let rate = if let Some(rtt) = s.telemetry.rtt_ms.filter(|v| *v > 0.0) {
                format!("{} ms", rtt.round() as u32)
            } else if s.telemetry.bitrate_kbps > 0 {
                format!("{:.1} Mbps", s.telemetry.bitrate_kbps as f64 / 1000.0)
            } else {
                bundle.t("status.live")
            };
            bundle.format(
                "status.connected",
                &params(&[
                    ("name", &dev_name),
                    ("fps", &fps.to_string()),
                    ("rate", &rate),
                ]),
            )
        }
        AppPhase::Controlling => {
            let fps = s.telemetry.fps.round().max(0.0) as u32;
            bundle.format(
                "status.controlling",
                &params(&[("name", &dev_name), ("fps", &fps.to_string())]),
            )
        }
        AppPhase::Error => {
            let detail = s
                .error
                .as_ref()
                .map(|e| e.localize(bundle))
                .unwrap_or_else(|| bundle.t("status.connectionFailed"));
            bundle.format("status.error", &params(&[("detail", &detail)]))
        }
    }
}

pub fn compute_tray_title(s: &AppSnapshot, bundle: &LocaleBundle) -> String {
    let name = s
        .active_device
        .as_ref()
        .map(|d| short_device_name(&d.name))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| bundle.t("status.phoneFallback"));
    match s.phase {
        AppPhase::Connecting | AppPhase::Reconnecting => format!("… {name}"),
        AppPhase::Streaming | AppPhase::Controlling => format!("● {name}"),
        AppPhase::PreviewOnly => format!("○ {name}"),
        _ => String::new(),
    }
}

pub fn normalize_action_kind(raw: &str) -> &str {
    let stripped = raw.strip_prefix("computer.").unwrap_or(raw);
    match stripped {
        "Click" | "click" => "click",
        "TapText" | "tap_text" => "tap_text",
        "Text" | "text" | "type" => "text",
        "Swipe" | "swipe" | "Fling" | "fling" => "swipe",
        "Scroll" | "scroll" => "scroll",
        "Drag" | "drag" => "drag",
        "LongPress" | "long_press" => "long_press",
        "Pinch" | "pinch" => "pinch",
        "Press" | "press" | "KeyEvent" | "key_event" => "press",
        "Wait" | "wait" | "Sleep" | "sleep" => "wait",
        "LaunchApp" | "launch_app" => "launch_app",
        "Stop" | "stop" => "stop",
        "Back" | "back" => "back",
        "Home" | "home" => "home",
        "Screenshot" | "screenshot" => "screenshot",
        "Move" | "move" => "move",
        "Release" | "release" => "release",
        "Gesture" | "gesture" => "gesture",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_core(auth_file: PathBuf) -> AppCore {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.keep().join("config.json");
        let mut core = AppCore::with_config_path(auth_file, cfg);
        core.bundle = LocaleBundle::with_system_locale(Some("en"), None);
        core.sync_labels();
        core
    }

    fn sample_device(id: &str, name: &str) -> DeviceSummary {
        DeviceSummary {
            id: id.to_owned(),
            platform: "android".to_owned(),
            name: name.to_owned(),
            detail: "Android 15 · USB".to_owned(),
            os_version: Some("15".to_owned()),
            is_simulator: false,
            width: 480,
            height: 1056,
            status: "online".to_owned(),
            connection: "usb".to_owned(),
        }
    }

    fn signed_in_core() -> AppCore {
        let mut core = test_core(PathBuf::from("/nonexistent/auth.json"));
        core.snapshot.auth.signed_in = true;
        core.snapshot.auth.plan = Some("promax".to_owned());
        core.snapshot.auth.is_paid = true;
        core.snapshot.phase = AppPhase::Idle;
        core
    }

    #[test]
    fn restored_fastest_has_a_warning_and_can_return_to_default_after_auto_start_fails() {
        let mut core = signed_in_core();
        let prefs = Preferences {
            speed: "sd-ultrafast".into(),
            ..Preferences::default()
        };
        save_preferences(&core.config_path, &prefs).unwrap();
        core.snapshot.preferences = load_preferences(&core.config_path);
        assert_eq!(core.snapshot.preferences.speed, "ultrafast");
        assert!(core
            .desktop_state()
            .view
            .onboarding
            .subtitle
            .contains("ChatGPT Pro Max"));
        let dev = sample_device("one", "Phone");
        assert!(core.apply_devices(vec![dev.clone()]).is_some());
        core.begin_connect(&dev).unwrap();
        core.on_session_ended(Some(AppError::new("fastest_required")));
        assert!(core.apply_devices(vec![dev]).is_none());
        let notice = core.desktop_state().view.notice.unwrap();
        assert_eq!(notice.action_command.as_deref(), Some("use_default"));
        core.set_preferences(Preferences::default()).unwrap();
        assert!(core.desktop_state().view.notice.is_none());
        assert_eq!(core.snapshot.phase, AppPhase::DeviceFound);
    }

    #[test]
    fn failed_upgrade_and_default_selection_keep_preview_alive() {
        let mut core = signed_in_core();
        core.snapshot.preferences.speed = "ultrafast".into();
        let dev = sample_device("preview", "Phone");
        core.begin_connect(&dev).unwrap();
        core.preview_only(AppError::new("fastest_required"));
        assert_eq!(
            core.desktop_state()
                .view
                .notice
                .unwrap()
                .action_command
                .as_deref(),
            Some("use_default")
        );
        core.set_preferences(Preferences::default()).unwrap();
        assert_eq!(core.snapshot.phase, AppPhase::PreviewOnly);
        assert_eq!(core.snapshot.active_device.unwrap().id, dev.id);
        assert!(core.snapshot.error.is_none());
    }

    #[test]
    fn signed_out_is_initial_state_without_credentials() {
        let core = test_core(PathBuf::from("/nonexistent/auth.json"));
        assert_eq!(core.snapshot().phase, AppPhase::SignedOut);
        assert!(!core.snapshot().auth.signed_in);
        assert_eq!(core.snapshot().status_line, "Sign in to ChatGPT");
    }

    #[test]
    fn plus_plan_is_paid_without_warning_while_free_warns() {
        let dir = tempfile::tempdir().unwrap();
        let auth_file = dir.path().join("auth.json");
        let cfg = dir.path().join("config.json");
        for plan in ["plus", "pro", "promax"] {
            skyphone::auth::save_credentials(
                &auth_file,
                &skyphone::auth::AuthCredentials {
                    access_token: "token".to_owned(),
                    refresh_token: Some("refresh".to_owned()),
                    account_id: "acct-1".to_owned(),
                    expires_at: now_unix_secs() + 3600,
                    plan_type: Some(plan.to_owned()),
                    email: Some("user@example.com".to_owned()),
                },
            )
            .unwrap();
            let core = AppCore::with_config_path(auth_file.clone(), cfg.clone());
            assert!(core.snapshot().auth.is_paid, "{plan}");
            assert!(core.snapshot().auth.plan_notice.is_none(), "{plan}");
        }

        skyphone::auth::save_credentials(
            &auth_file,
            &skyphone::auth::AuthCredentials {
                access_token: "token".to_owned(),
                refresh_token: Some("refresh".to_owned()),
                account_id: "acct-1".to_owned(),
                expires_at: now_unix_secs() + 3600,
                plan_type: Some("free".to_owned()),
                email: Some("user@example.com".to_owned()),
            },
        )
        .unwrap();
        let core = AppCore::with_config_path(auth_file, cfg);
        assert!(!core.snapshot().auth.is_paid);
        assert!(core.snapshot().auth.plan_notice.is_some());
    }

    #[test]
    fn unique_device_triggers_autoconnect_once_and_respects_manual_suppression() {
        let mut core = signed_in_core();
        let dev = sample_device("usb-1", "PHY110");
        let target = core.apply_devices(vec![dev.clone()]);
        assert_eq!(target, Some(dev.clone()));

        core.begin_connect(&dev).unwrap();
        assert_eq!(core.snapshot().phase, AppPhase::Connecting);
        assert_eq!(core.apply_devices(vec![dev.clone()]), None);
        assert_eq!(core.snapshot().phase, AppPhase::Connecting);

        core.suppress_autoconnect_current();
        core.on_session_ended(None);
        assert_eq!(core.snapshot().phase, AppPhase::DeviceFound);
        assert_eq!(core.apply_devices(vec![dev.clone()]), None);

        assert_eq!(core.apply_devices(vec![]), None);
        assert_eq!(core.snapshot().phase, AppPhase::Idle);
        assert_eq!(
            core.apply_devices(vec![dev]),
            Some(sample_device("usb-1", "PHY110"))
        );
    }

    #[test]
    fn failed_session_waits_for_manual_retry_and_preview_only_is_active() {
        let mut core = signed_in_core();
        let dev = sample_device("usb-1", "PHY110");
        core.apply_devices(vec![dev.clone()]);
        core.begin_connect(&dev).unwrap();
        core.on_session_ended(Some(AppError::from_raw("HTTP 403 forbidden")));
        for _ in 0..5 {
            assert_eq!(core.apply_devices(vec![dev.clone()]), None);
            assert_eq!(core.snapshot().phase, AppPhase::Error);
        }
        core.begin_connect(&dev).unwrap();
        core.preview_only(AppError::new("access_denied"));
        assert!(core.snapshot().phase.is_session_active());
        assert_eq!(core.apply_devices(vec![dev.clone()]), None);
        assert_eq!(core.snapshot().phase, AppPhase::PreviewOnly);
    }

    #[test]
    fn preview_survives_polling_and_stops_on_disconnect() {
        let mut core = signed_in_core();
        let dev = sample_device("usb-1", "Test");
        core.apply_devices(vec![dev.clone()]);
        core.begin_connect(&dev).unwrap();
        core.preview_only(AppError::new("access_denied"));
        assert_eq!(core.apply_devices(vec![dev.clone()]), None);
        assert_eq!(core.snapshot().phase, AppPhase::PreviewOnly);
        assert!(core.snapshot().phase.is_session_active());
        core.on_session_ended(None);
        assert_eq!(core.apply_devices(vec![dev]), None);
        assert!(core.snapshot().error.is_none());
    }

    #[test]
    fn multiple_devices_wait_for_selection() {
        let mut core = signed_in_core();
        let target = core.apply_devices(vec![
            sample_device("usb-1", "PHY110"),
            sample_device("emu-2", "Pixel 8"),
        ]);
        assert_eq!(target, None);
        assert_eq!(core.snapshot().phase, AppPhase::DeviceFound);
        assert_eq!(core.snapshot().status_line, "2 devices found");
    }

    #[test]
    fn session_lifecycle_transitions_streaming_controlling_and_disconnect() {
        let mut core = signed_in_core();
        let dev = sample_device("usb-1", "PHY110");
        core.apply_devices(vec![dev.clone()]);
        core.begin_connect(&dev).unwrap();

        core.on_session_phase(SessionPhase::Streaming);
        assert_eq!(core.snapshot().phase, AppPhase::Streaming);

        core.on_telemetry(&SessionTelemetry {
            phase: SessionPhase::Streaming,
            device_name: "PHY110".to_owned(),
            fps: 23.6,
            bitrate_kbps: 4000,
            rtt_ms: Some(42.2),
            width: 480,
            height: 1056,
            actions_executed: 0,
            frames_received: 120,
        });
        assert_eq!(
            core.snapshot().status_line,
            "Connected · PHY110 · 24 fps · 42 ms"
        );
        assert_eq!(core.snapshot().tray_title, "● PHY110");

        core.on_session_phase(SessionPhase::Controlling);
        core.on_action(&ActionLogEntry {
            command_id: "c1".to_owned(),
            command_type: "computer.click".to_owned(),
            status: "succeeded".to_owned(),
            timestamp_ms: 1.0,
        });
        assert_eq!(core.snapshot().phase, AppPhase::Controlling);
        assert_eq!(
            core.snapshot().last_action.as_deref(),
            Some("click · succeeded")
        );

        core.on_session_phase(SessionPhase::Streaming);
        assert_eq!(core.snapshot().phase, AppPhase::Streaming);

        core.on_session_ended(Some(AppError::from_raw("scrcpy exited")));
        assert_eq!(core.snapshot().phase, AppPhase::Error);
        assert!(core.snapshot().active_device.is_none());
        assert_eq!(
            core.snapshot().error.unwrap().detail.as_deref(),
            Some("scrcpy exited")
        );
    }

    #[test]
    fn signed_out_single_online_device_autoconnects_into_local_preview_only() {
        let mut core = test_core(PathBuf::from("/nonexistent/auth.json"));
        let dev = sample_device("emulator-5590", "Pixel 8");
        assert!(core.snapshot().can_scan_devices());
        assert!(!core.snapshot().can_preview());
        assert!(!core.snapshot().can_control_remote());

        let target = core.apply_devices(vec![dev.clone()]);
        assert_eq!(target, Some(dev.clone()));
        assert_eq!(core.snapshot().phase, AppPhase::SignedOut);
        assert!(core.snapshot().can_preview());
        assert!(!core.snapshot().can_control_remote());

        core.begin_connect(&dev).unwrap();
        assert_eq!(core.snapshot().phase, AppPhase::Connecting);
        core.enter_local_preview();
        assert_eq!(core.snapshot().phase, AppPhase::PreviewOnly);
        assert!(core.snapshot().error.is_none());
        assert!(!core.snapshot().can_preview());
        assert!(!core.snapshot().can_control_remote());
        assert_eq!(core.apply_devices(vec![dev.clone()]), None);

        core.suppress_autoconnect_current();
        core.on_session_ended(None);
        assert_eq!(core.snapshot().phase, AppPhase::SignedOut);
        assert_eq!(core.apply_devices(vec![dev]), None);
    }

    #[test]
    fn signed_out_multiple_devices_allow_selected_preview_without_remote_control() {
        let mut core = test_core(PathBuf::from("/nonexistent/auth.json"));
        let phone = sample_device("usb-1", "PHY110");
        let emu = sample_device("emulator-5590", "Pixel 8");
        assert_eq!(core.apply_devices(vec![phone, emu.clone()]), None);
        assert_eq!(core.snapshot().phase, AppPhase::SignedOut);
        assert!(core.snapshot().can_preview());
        assert!(!core.snapshot().can_control_remote());

        core.select_device(Some(emu.id.clone()));
        core.begin_connect(&emu).unwrap();
        core.enter_local_preview();
        let view = core.desktop_state().view;
        assert!(view.is_preview_only);
        assert!(!view.can_control_remote);
        assert!(view.auth_required);
    }

    #[test]
    fn signed_out_unauthorized_device_preserves_error_across_auth_refresh() {
        let mut core = test_core(PathBuf::from("/nonexistent/auth.json"));
        let mut unauth = sample_device("usb-unauth", "Pixel 9");
        unauth.status = "unauthorized".to_owned();
        assert_eq!(core.apply_devices(vec![unauth.clone()]), None);
        assert!(!core.snapshot().can_preview());

        let err = core.begin_connect(&unauth).unwrap_err();
        assert_eq!(err.code, "unauthorized");
        assert_eq!(core.snapshot().phase, AppPhase::Error);
        core.refresh_auth();
        assert_eq!(core.snapshot().phase, AppPhase::Error);
    }

    #[test]
    fn mic_source_preference_defaults_validates_ios_and_updates_labels() {
        let mut core = signed_in_core();
        assert_eq!(core.snapshot().preferences.mic, "computer");
        assert_eq!(core.effective_mic(), MicSource::Computer);

        let android = sample_device("usb-1", "PHY110");
        core.apply_devices(vec![android.clone()]);
        let mut prefs = core.snapshot().preferences.clone();
        prefs.mic = "phone".to_owned();
        prefs.language = Some("zh".to_owned());
        core.set_preferences(prefs.clone()).unwrap();
        assert_eq!(core.effective_mic(), MicSource::Phone);
        assert_eq!(core.snapshot().mic_source, "phone");
        assert_eq!(core.snapshot().mic_label, "手机麦克风");

        core.begin_connect(&android).unwrap();
        core.on_session_phase(SessionPhase::Streaming);
        core.set_voice(true);
        assert!(core.snapshot().status_line.ends_with("· 手机麦克风"));

        core.on_session_ended(None);
        assert_eq!(
            core.set_preferences(Preferences {
                mic: "bogus".into(),
                ..prefs.clone()
            })
            .unwrap_err()
            .code,
            "invalid_mic"
        );

        let ios = DeviceSummary {
            id: "ios-sim-1".to_owned(),
            platform: "ios".to_owned(),
            name: "iPhone 16".to_owned(),
            detail: "iOS 18 · Simulator".to_owned(),
            os_version: Some("18".to_owned()),
            is_simulator: true,
            width: 393,
            height: 852,
            status: "online".to_owned(),
            connection: "simulator".to_owned(),
        };
        core.apply_devices(vec![android, ios.clone()]);
        core.select_device(Some(ios.id.clone()));
        assert_eq!(core.effective_mic(), MicSource::Computer);
        assert_eq!(core.snapshot().preferences.mic, "computer");
        let err = core
            .set_preferences(Preferences {
                mic: "phone".to_owned(),
                ..prefs
            })
            .unwrap_err();
        assert_eq!(err.code, "ios_phone_mic");
        assert!(err.localize(core.bundle()).contains("iOS"));
        assert_eq!(core.snapshot().preferences.mic, "computer");
    }

    #[test]
    fn switching_locale_relabels_devices_logs_and_tray_without_restart() {
        let mut core = signed_in_core();
        let dev = sample_device("usb-1", "PHY110");
        core.apply_devices(vec![dev.clone()]);
        core.begin_connect(&dev).unwrap();
        core.on_session_phase(SessionPhase::Streaming);
        assert_eq!(
            core.snapshot().status_line,
            "Connected · PHY110 · 0 fps · live"
        );

        let mut prefs = core.snapshot().preferences.clone();
        prefs.language = Some("de".to_owned());
        core.set_preferences(prefs).unwrap();
        let state = core.desktop_state();
        assert_eq!(state.i18n.locale, "de");
        assert!(core
            .snapshot()
            .status_line
            .starts_with("Verbunden · PHY110"));
        assert!(core
            .snapshot()
            .activity_log
            .iter()
            .any(|l| l.contains("Live-Stream verbunden")));
    }

    #[test]
    fn reconnecting_preserves_active_device_and_records_actions() {
        let mut core = signed_in_core();
        let dev = sample_device("usb-1", "PHY110");
        core.apply_devices(vec![dev.clone()]);
        core.begin_connect(&dev).unwrap();
        core.on_session_phase(SessionPhase::Streaming);
        core.set_instruction(Some("Open WeChat".to_owned()));
        for i in 0..(MAX_ACTION_EVENTS + 5) {
            core.on_action(&ActionLogEntry {
                command_id: format!("cmd-{i}"),
                command_type: "computer.tap_text".to_owned(),
                status: "succeeded".to_owned(),
                timestamp_ms: i as f64,
            });
        }
        let snap = core.snapshot();
        assert_eq!(snap.actions.len(), MAX_ACTION_EVENTS);
        assert_eq!(snap.actions.last().unwrap().kind, "tap_text");
        assert_eq!(snap.current_instruction.as_deref(), Some("Open WeChat"));

        core.on_session_phase(SessionPhase::Reconnecting);
        assert_eq!(core.snapshot().phase, AppPhase::Reconnecting);
        assert!(core.snapshot().active_device.is_some());
        assert!(core
            .snapshot()
            .status_line
            .starts_with("Reconnecting · PHY110"));

        core.on_session_ended(Some(AppError::from_raw("handshake failed: HTTP 403")));
        assert_eq!(core.snapshot().error_kind.as_deref(), Some("access_denied"));
        assert!(core.snapshot().current_instruction.is_none());
    }

    #[test]
    fn unauthorized_device_never_autoconnects_and_gives_actionable_error() {
        let mut core = signed_in_core();
        let mut unauth = sample_device("usb-unauth", "Pixel 9");
        unauth.status = "unauthorized".to_owned();
        assert_eq!(core.apply_devices(vec![unauth.clone()]), None);
        assert_eq!(core.snapshot().phase, AppPhase::DeviceFound);

        let err = core.begin_connect(&unauth).unwrap_err();
        assert_eq!(err.code, "unauthorized");
        assert_eq!(core.snapshot().error_kind.as_deref(), Some("unauthorized"));
    }

    #[test]
    fn onboarding_completion_persists_and_preserves_other_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let auth_file = dir.path().join("auth.json");
        let cfg = dir.path().join("config.json");
        let mut core = AppCore::with_config_path(auth_file.clone(), cfg.clone());
        assert!(!core.desktop_state().view.settings.onboarding_completed);

        let mut prefs = core.snapshot().preferences;
        prefs.theme = "dark".to_owned();
        prefs.language = Some("ja".to_owned());
        core.set_preferences(prefs).unwrap();

        core.set_onboarding_completed(true).unwrap();
        let state = core.desktop_state();
        assert!(state.snapshot.preferences.onboarding_completed);
        assert!(state.view.settings.onboarding_completed);
        assert_eq!(state.snapshot.preferences.theme, "dark");
        assert_eq!(state.i18n.locale, "ja");

        let mut core = AppCore::with_config_path(auth_file, cfg);
        assert!(core.snapshot().preferences.onboarding_completed);
        assert_eq!(core.snapshot().preferences.theme, "dark");

        core.set_onboarding_completed(false).unwrap();
        assert!(!core.desktop_state().view.settings.onboarding_completed);
    }
}

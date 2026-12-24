use serde::Serialize;
use skyphone::i18n::{params, LocaleBundle};

use crate::state::{short_device_name, AppPhase, AppSnapshot, DeviceSummary};

pub const THINKING_WINDOW_MS: f64 = 15_000.0;
pub const PHONE_BEZEL_PX: f64 = 14.0;

#[derive(Debug, Clone, Serialize)]
pub struct DeviceView {
    pub id: String,
    pub platform: String,
    pub name: String,
    pub detail: String,
    pub status: String,
    pub status_label: String,
    pub connection_label: String,
    pub is_online: bool,
    pub is_selected: bool,
    pub selectable: bool,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolbarView {
    pub device_label: String,
    pub platform: Option<String>,
    pub dot: String,
    pub connection_label: Option<String>,
    pub voice_active: bool,
    pub voice_label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoticeView {
    pub key: String,
    pub variant: String,
    pub title: String,
    pub body: String,
    pub action_label: Option<String>,
    pub action_command: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StageView {
    pub device_name: String,
    pub device_detail: String,
    pub badge: Option<String>,
    pub empty_title: String,
    pub empty_sub: String,
    pub show_loader: bool,
    pub show_reconnecting: bool,
    pub resolution: String,
    pub orientation: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepView {
    pub state: String,
    pub title: String,
    pub desc: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OnboardingView {
    pub title: String,
    pub subtitle: String,
    pub account: StepView,
    pub account_done: bool,
    pub show_default: bool,
    pub show_auth_actions: bool,
    pub show_reauth: bool,
    pub oauth_waiting: bool,
    pub codex_available: bool,
    pub account_email: String,
    pub account_initial: String,
    pub plan_label: String,
    pub unpaid: bool,
    pub device: StepView,
    pub start: StepView,
    pub start_disabled: bool,
    pub start_action: String,
    pub start_label: String,
    pub can_preview: bool,
    pub preview_label: String,
    pub devices: Vec<DeviceView>,
    pub refreshing: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MetricView {
    pub value: Option<f64>,
    pub display: String,
    pub unit: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MetricsView {
    pub latency: MetricView,
    pub fps: MetricView,
    pub bitrate: MetricView,
    pub resolution: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineItemView {
    pub id: String,
    pub item_kind: String,
    pub action_kind: Option<String>,
    pub title: String,
    pub failed: bool,
    pub timestamp_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionView {
    pub mode: String,
    pub title: String,
    pub subtitle: String,
    pub current_instruction: Option<String>,
    pub metrics: MetricsView,
    pub action_count: usize,
    pub timeline: Vec<TimelineItemView>,
    pub empty_title: String,
    pub empty_sub: String,
    pub logs: String,
    pub preview_only: bool,
    pub preview_action_label: Option<String>,
    pub preview_action_command: Option<String>,
    pub preview_variant: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuickPromptView {
    pub label: String,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComposerView {
    pub can_type: bool,
    pub disabled: bool,
    pub auth_required: bool,
    pub placeholder: String,
    pub voice_active: bool,
    pub voice_disabled: bool,
    pub voice_title: String,
    pub mic_disabled: bool,
    pub mic_label: String,
    pub stop_visible: bool,
    pub quick_prompts: Vec<QuickPromptView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    pub theme: String,
    pub language: Option<String>,
    pub speed: String,
    pub reasoning: String,
    pub mic: String,
    pub auto_connect: bool,
    pub onboarding_completed: bool,
    pub speed_hint: String,
    pub mic_hint: String,
    pub phone_mic_disabled: bool,
    pub signed_in: bool,
    pub email: String,
    pub initial: String,
    pub expiry: String,
    pub plan_label: String,
    pub unpaid: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViewModel {
    pub phase: AppPhase,
    pub is_live: bool,
    pub is_connecting: bool,
    pub is_session: bool,
    pub is_preview_only: bool,
    pub has_active_device: bool,
    pub can_scan: bool,
    pub windows_iphone_usb: bool,
    pub can_preview: bool,
    pub can_control_remote: bool,
    pub auth_required: bool,
    pub toolbar: ToolbarView,
    pub notice: Option<NoticeView>,
    pub stage: StageView,
    pub onboarding: OnboardingView,
    pub session: SessionView,
    pub composer: ComposerView,
    pub settings: SettingsView,
}

#[derive(Debug, Clone, Serialize)]
pub struct DesktopState {
    pub snapshot: AppSnapshot,
    pub i18n: LocaleBundle,
    pub view: ViewModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PreviewLayout {
    pub width: f64,
    pub height: f64,
    pub aspect_ratio: f64,
    pub is_landscape: bool,
}

/// Fits the phone chassis into the stage bounds while preserving stream aspect ratio.
pub fn compute_preview_layout(
    bounds_w: f64,
    bounds_h: f64,
    stream_w: u32,
    stream_h: u32,
) -> PreviewLayout {
    let src_w = if stream_w > 0 { stream_w as f64 } else { 480.0 };
    let src_h = if stream_h > 0 {
        stream_h as f64
    } else {
        1020.0
    };
    let ratio = (src_w + PHONE_BEZEL_PX) / (src_h + PHONE_BEZEL_PX);
    let avail_w = (bounds_w - 28.0).max(120.0);
    let avail_h = (bounds_h - 20.0).max(180.0);
    let mut h = avail_h.min(580.0);
    let mut w = h * ratio;
    if w > avail_w {
        w = avail_w;
        h = w / ratio;
    }
    PreviewLayout {
        width: (w * 100.0).round() / 100.0,
        height: (h * 100.0).round() / 100.0,
        aspect_ratio: ratio,
        is_landscape: ratio > 1.0,
    }
}

pub fn format_plan_label(plan: Option<&str>) -> String {
    let Some(raw) = plan.map(str::trim).filter(|s| !s.is_empty()) else {
        return "Free".to_owned();
    };
    if raw.eq_ignore_ascii_case("unknown") {
        return "Free".to_owned();
    }
    let lower = raw.to_ascii_lowercase();
    if matches!(lower.as_str(), "promax" | "pro_max" | "pro-max") {
        return "ProMax".to_owned();
    }
    let mut chars = raw.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Free".to_owned(),
    }
}

pub fn connection_key(device: &DeviceSummary) -> &'static str {
    match device.connection.to_ascii_lowercase().as_str() {
        "wireless" => "device.connection.wireless",
        "emulator" => "device.connection.emulator",
        "simulator" => "device.connection.simulator",
        "usb" => "device.connection.usb",
        _ if device.is_simulator && device.platform == "ios" => "device.connection.simulator",
        _ if device.is_simulator => "device.connection.emulator",
        _ => "device.connection.usb",
    }
}

fn device_view(
    d: &DeviceSummary,
    selected_id: Option<&str>,
    is_session: bool,
    t: &LocaleBundle,
) -> DeviceView {
    let online = d.is_online();
    let status_label = match d.status.as_str() {
        "unauthorized" => t.t("device.status.unauthorized"),
        "offline" => t.t("device.status.offline"),
        _ => t.t("device.status.online"),
    };
    let hint = if d.status == "unauthorized" {
        t.t("device.unauthorizedHint")
    } else if !online {
        t.t("device.offlineHint")
    } else {
        d.detail.clone()
    };
    let detail = if d.status == "unauthorized" {
        t.t("device.unauthorizedShort")
    } else if !online {
        t.t("device.offlineHint")
    } else {
        d.detail.clone()
    };
    DeviceView {
        id: d.id.clone(),
        platform: d.platform.clone(),
        name: d.name.clone(),
        detail,
        status: d.status.clone(),
        status_label,
        connection_label: t.t(connection_key(d)),
        is_online: online,
        is_selected: selected_id == Some(d.id.as_str()),
        selectable: online && !is_session,
        hint,
    }
}

fn metric_number(value: Option<f64>, unit: &str) -> MetricView {
    match value {
        Some(v) => MetricView {
            value: Some(v),
            display: format!("{}", v.round() as i64),
            unit: unit.to_owned(),
        },
        None => MetricView {
            value: None,
            display: "—".to_owned(),
            unit: unit.to_owned(),
        },
    }
}

pub fn derive_view(s: &AppSnapshot, t: &LocaleBundle, now_ms: f64) -> ViewModel {
    let phase = s.phase;
    let signed_in = s.auth.signed_in;
    let active = s.active_device.as_ref();
    let is_preview_only = phase == AppPhase::PreviewOnly;
    let usb_preview = crate::WINDOWS_IPHONE_USB
        && is_preview_only
        && s.error.is_none()
        && active.is_some_and(|d| d.platform == "ios");
    let is_live = matches!(
        phase,
        AppPhase::Streaming | AppPhase::Controlling | AppPhase::Reconnecting
    );
    let is_connecting = phase == AppPhase::Connecting;
    let is_reconnecting = phase == AppPhase::Reconnecting;
    let is_session = is_live || is_connecting || is_preview_only;
    let voice_active = s.voice_enabled && is_live && !is_reconnecting;

    let target_device = active
        .or_else(|| {
            s.selected_device
                .as_ref()
                .and_then(|id| s.devices.iter().find(|d| &d.id == id))
        })
        .or_else(|| s.devices.iter().find(|d| d.is_online()))
        .or_else(|| s.devices.first());
    let online_devices: Vec<&DeviceSummary> = s.devices.iter().filter(|d| d.is_online()).collect();
    let selected_online = target_device
        .filter(|d| d.is_online())
        .or_else(|| online_devices.first().copied());
    let target_is_ios = target_device.is_some_and(|d| d.platform == "ios");
    let effective_mic = if target_is_ios {
        "computer"
    } else {
        s.preferences.mic.as_str()
    };
    let mic_label = if effective_mic == "phone" {
        t.t("composer.mic.phone")
    } else {
        t.t("composer.mic.computer")
    };

    let err_kind = s.error.as_ref().map(|e| e.kind());
    let auth_expired = phase == AppPhase::Error && err_kind == Some("auth_expired");
    use crate::fastest::Plan;
    let fastest = signed_in && s.preferences.speed == "ultrafast";
    let plan_error = matches!(err_kind, Some("fastest_unknown" | "fastest_required"));
    let show_default = fastest && !auth_expired && !plan_error && s.fastest_plan != Plan::Max;
    let unpaid = signed_in && !s.auth.is_paid && !fastest;
    let plan_label = if fastest {
        match (&s.fastest_plan, err_kind) {
            (_, Some("fastest_unknown"))
            | (Plan::Unknown, _)
            | (Plan::Max, Some("fastest_required")) => "—".to_owned(),
            (Plan::Max, _) => "Pro Max".to_owned(),
            (Plan::Other(plan), _) => format_plan_label(Some(plan)),
        }
    } else {
        format_plan_label(s.auth.plan.as_deref())
    };
    let email = s
        .auth
        .email
        .clone()
        .or_else(|| s.auth.account_id.clone())
        .unwrap_or_else(|| "ChatGPT".to_owned());
    let initial = email
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "S".to_owned());

    let task_thinking = s.current_instruction.is_some()
        && phase == AppPhase::Streaming
        && !voice_active
        && s.actions.is_empty()
        && s.instruction_sent_ms
            .is_some_and(|sent| now_ms - sent < THINKING_WINDOW_MS);

    // Toolbar
    let device_label = if let Some(dev) = active.or(target_device) {
        short_device_name(&dev.name)
    } else if s.devices.len() > 1 {
        t.format(
            "device.count",
            &params(&[("count", &s.devices.len().to_string())]),
        )
    } else {
        t.t("device.none")
    };
    let dot = if is_live {
        "live"
    } else if is_preview_only {
        "warning"
    } else if is_connecting || s.refreshing {
        "connecting"
    } else if phase == AppPhase::Error {
        "error"
    } else if target_device.is_some_and(|d| !d.is_online()) {
        "warning"
    } else if selected_online.is_some() {
        "online"
    } else {
        "idle"
    };
    let toolbar = ToolbarView {
        device_label,
        platform: target_device.map(|d| d.platform.clone()),
        dot: dot.to_owned(),
        connection_label: target_device.map(|d| t.t(connection_key(d))),
        voice_active,
        voice_label: format!("{} · {}", t.t("toolbar.listening"), mic_label),
    };

    // Notice banner
    let notice = derive_notice(s, t, is_session, signed_in, unpaid, &plan_label);

    // Stage
    let res_w = if s.telemetry.width > 0 {
        s.telemetry.width
    } else {
        active
            .or(target_device)
            .map(|d| d.width)
            .unwrap_or_default()
    };
    let res_h = if s.telemetry.height > 0 {
        s.telemetry.height
    } else {
        active
            .or(target_device)
            .map(|d| d.height)
            .unwrap_or_default()
    };
    let badge = if is_reconnecting {
        Some(t.t("stage.badge.reconnecting"))
    } else if phase == AppPhase::Controlling {
        Some(t.t("stage.badge.acting"))
    } else if is_preview_only {
        Some(t.t("stage.badge.preview"))
    } else if is_live {
        Some(if voice_active {
            t.t("stage.badge.voice")
        } else {
            t.t("stage.badge.live")
        })
    } else {
        None
    };
    let (empty_title, empty_sub, show_loader) = match phase {
        AppPhase::SignedOut => {
            if let Some(online) = selected_online {
                (
                    short_device_name(&online.name),
                    t.t("stage.empty.signedOut.readySub"),
                    false,
                )
            } else if s.devices.iter().any(|d| d.status == "unauthorized") {
                (
                    t.t("errors.unauthorized.title"),
                    t.t("device.unauthorizedHint"),
                    false,
                )
            } else if !s.devices.is_empty() {
                (
                    t.t("device.status.offline"),
                    t.t("device.offlineHint"),
                    false,
                )
            } else {
                (
                    t.t("stage.empty.signedOut.title"),
                    t.t("stage.empty.signedOut.sub"),
                    false,
                )
            }
        }
        AppPhase::Idle => (
            t.t("stage.empty.idle.title"),
            t.t("stage.empty.idle.sub"),
            false,
        ),
        AppPhase::DeviceFound => (
            selected_online
                .map(|d| short_device_name(&d.name))
                .unwrap_or_else(|| t.t("stage.empty.idle.title")),
            if selected_online.is_some() {
                t.t("stage.empty.ready.sub")
            } else {
                t.t("stage.empty.idle.sub")
            },
            false,
        ),
        AppPhase::Connecting => (
            t.format(
                "stage.empty.connecting.title",
                &params(&[(
                    "name",
                    &active
                        .map(|d| short_device_name(&d.name))
                        .unwrap_or_else(|| t.t("status.deviceFallback")),
                )]),
            ),
            if signed_in {
                t.t("stage.empty.connecting.sub")
            } else {
                t.t("stage.empty.connecting.previewSub")
            },
            true,
        ),
        AppPhase::PreviewOnly => (
            t.t("stage.empty.preview.title"),
            t.t("stage.empty.preview.sub"),
            true,
        ),
        AppPhase::Streaming | AppPhase::Controlling | AppPhase::Reconnecting => (
            t.t("stage.empty.ready.title"),
            t.t("stage.empty.ready.sub"),
            false,
        ),
        AppPhase::Error => (
            t.t("stage.empty.error.title"),
            t.t("stage.empty.error.sub"),
            false,
        ),
    };
    let stage = StageView {
        device_name: target_device
            .map(|d| short_device_name(&d.name))
            .unwrap_or_else(|| t.t("stage.phonePreview")),
        device_detail: target_device
            .map(|d| d.detail.clone())
            .unwrap_or_else(|| t.t("stage.notConnected")),
        badge,
        empty_title,
        empty_sub,
        show_loader,
        show_reconnecting: is_reconnecting,
        resolution: if res_w > 0 && res_h > 0 {
            format!("{res_w} × {res_h}")
        } else {
            "— × —".to_owned()
        },
        orientation: if res_w > res_h && res_h > 0 {
            t.t("stage.landscape")
        } else {
            t.t("stage.portrait")
        },
        width: res_w,
        height: res_h,
    };

    // Onboarding steps
    let (onb_title, onb_sub, acct_state, dev_state, start_state, start_desc) = if auth_expired {
        (
            t.t("onboarding.error.title"),
            t.t("onboarding.error.sub"),
            "warning",
            "dimmed",
            "dimmed",
            t.t("onboarding.step.start.locked"),
        )
    } else if !signed_in {
        let has_unauth = s.devices.iter().any(|d| d.status == "unauthorized");
        let (dev_state, start_state, start_desc) = if let Some(online) = selected_online {
            (
                "done",
                "current",
                t.format(
                    "onboarding.step.start.previewReady",
                    &params(&[("name", &short_device_name(&online.name))]),
                ),
            )
        } else if has_unauth {
            ("warning", "current", t.t("errors.unauthorized.body"))
        } else if !s.devices.is_empty() {
            ("warning", "current", t.t("device.offlineHint"))
        } else {
            ("current", "current", t.t("onboarding.step.start.noDevice"))
        };
        (
            t.t("onboarding.signedOut.title"),
            t.t("onboarding.signedOut.sub"),
            "current",
            dev_state,
            start_state,
            start_desc,
        )
    } else if let Some(online) = selected_online {
        let is_err = phase == AppPhase::Error;
        let ready_name = short_device_name(&online.name);
        (
            t.t(if is_err {
                "onboarding.error.title"
            } else {
                "onboarding.ready.title"
            }),
            t.t(if is_err {
                "onboarding.error.sub"
            } else {
                "onboarding.ready.sub"
            }),
            if unpaid { "warning" } else { "done" },
            "done",
            "current",
            if is_connecting {
                t.t("stage.empty.connecting.sub")
            } else if s.preferences.auto_connect && online_devices.len() == 1 && !is_err {
                t.t("onboarding.step.start.auto")
            } else {
                t.format(
                    "onboarding.step.start.ready",
                    &params(&[("name", &ready_name)]),
                )
            },
        )
    } else {
        let is_err = phase == AppPhase::Error;
        (
            t.t(if is_err {
                "onboarding.error.title"
            } else {
                "onboarding.idle.title"
            }),
            t.t(if is_err {
                "onboarding.error.sub"
            } else {
                "onboarding.idle.sub"
            }),
            if unpaid { "warning" } else { "done" },
            "current",
            "dimmed",
            t.t("onboarding.step.start.noDevice"),
        )
    };

    let acct_title = if auth_expired {
        t.t("onboarding.step.account.expired.title")
    } else if signed_in {
        t.t("onboarding.step.account.signedIn.title")
    } else {
        t.t("onboarding.step.account.signedOut.title")
    };
    let acct_desc = if auth_expired {
        t.t("onboarding.step.account.expired.desc")
    } else if plan_error {
        String::new()
    } else if show_default {
        t.t(if s.fastest_plan == Plan::Unknown {
            "settings.fastestUnverified"
        } else {
            "errors.fastest_required.title"
        })
    } else if unpaid {
        t.t("onboarding.step.account.unpaidDesc")
    } else if signed_in {
        t.t("onboarding.step.account.signedIn.desc")
    } else {
        t.t("onboarding.step.account.signedOut.desc")
    };
    let selected_id = active
        .map(|d| d.id.as_str())
        .or(s.selected_device.as_deref());
    let device_views: Vec<DeviceView> = s
        .devices
        .iter()
        .map(|d| device_view(d, selected_id, is_session, t))
        .collect();

    let onboarding = OnboardingView {
        title: onb_title,
        subtitle: if fastest && s.phase != AppPhase::Error {
            format!(
                "{} · {}",
                t.t("settings.speed.ultrafast"),
                t.t("settings.speedUltraHint")
            )
        } else {
            onb_sub
        },
        account: StepView {
            state: if show_default || plan_error {
                "warning"
            } else {
                acct_state
            }
            .to_owned(),
            title: acct_title,
            desc: acct_desc,
        },
        account_done: signed_in && !auth_expired,
        show_default,
        show_auth_actions: !signed_in && !auth_expired,
        show_reauth: auth_expired,
        oauth_waiting: s.auth.oauth_waiting,
        codex_available: s.auth.codex_available,
        account_email: email.clone(),
        account_initial: initial.clone(),
        plan_label: plan_label.clone(),
        unpaid,
        device: StepView {
            state: dev_state.to_owned(),
            title: t.t("onboarding.step.device.title"),
            desc: t.t("onboarding.step.device.desc"),
        },
        start: StepView {
            state: start_state.to_owned(),
            title: t.t("onboarding.step.start.title"),
            desc: if show_default && selected_online.is_some() {
                t.t("settings.fastestUnverified")
            } else {
                start_desc
            },
        },
        start_disabled: if signed_in {
            is_connecting || selected_online.is_none() || auth_expired
        } else {
            auth_expired
        },
        start_action: if signed_in {
            "connect_device".to_owned()
        } else {
            "start_oauth".to_owned()
        },
        start_label: if !signed_in {
            t.t("onboarding.step.start.signInButton")
        } else if phase == AppPhase::Error {
            t.t("onboarding.step.start.retry")
        } else {
            t.t("onboarding.step.start.button")
        },
        can_preview: s.can_preview(),
        preview_label: if is_connecting {
            t.t("onboarding.step.start.connecting")
        } else {
            t.t("onboarding.step.start.previewButton")
        },
        devices: device_views.clone(),
        refreshing: s.refreshing,
    };

    // Live session card & metrics
    let (mode, sess_title, sess_sub) = if is_connecting {
        (
            "connecting",
            t.t("session.state.connecting.title"),
            if signed_in {
                t.t("session.state.connecting.sub")
            } else {
                t.t("stage.empty.connecting.previewSub")
            },
        )
    } else if is_reconnecting {
        (
            "reconnecting",
            t.t("session.state.reconnecting.title"),
            t.t("session.state.reconnecting.sub"),
        )
    } else if usb_preview && signed_in {
        (
            "preview",
            t.t("notice.previewSignedOut.title"),
            t.t("device.usbPreview"),
        )
    } else if is_preview_only {
        if signed_in {
            (
                "preview",
                t.t("session.state.preview.title"),
                t.t("session.state.preview.sub"),
            )
        } else {
            (
                "preview",
                t.t("session.state.previewSignedOut.title"),
                t.t("session.state.previewSignedOut.sub"),
            )
        }
    } else if phase == AppPhase::Controlling {
        (
            "acting",
            t.t("session.state.acting.title"),
            t.t("session.state.acting.sub"),
        )
    } else if voice_active {
        (
            "listening",
            t.t("session.state.listening.title"),
            t.format(
                "session.state.listening.sub",
                &params(&[("mic", &mic_label)]),
            ),
        )
    } else if task_thinking {
        (
            "thinking",
            t.t("session.state.thinking.title"),
            t.t("session.state.thinking.sub"),
        )
    } else {
        (
            "ready",
            t.t("session.state.connected.title"),
            t.t("session.state.connected.sub"),
        )
    };

    let show_stream_metrics = (is_live || is_preview_only) && !is_reconnecting;
    let fps_val = s.telemetry.fps.round().max(0.0);
    let metrics = MetricsView {
        latency: metric_number(
            s.telemetry.rtt_ms.filter(|v| *v > 0.0).map(f64::round),
            &t.t("session.units.ms"),
        ),
        fps: metric_number(
            (show_stream_metrics && s.telemetry.fps > 0.0).then_some(fps_val),
            &t.t("session.units.fps"),
        ),
        bitrate: if show_stream_metrics && s.telemetry.bitrate_kbps > 0 {
            let mbps = (s.telemetry.bitrate_kbps as f64 / 100.0).round() / 10.0;
            MetricView {
                value: Some(mbps),
                display: format!("{mbps:.1}"),
                unit: t.t("session.units.mbps"),
            }
        } else {
            MetricView {
                value: None,
                display: "—".to_owned(),
                unit: t.t("session.units.mbps"),
            }
        },
        resolution: if res_w > 0 && res_h > 0 {
            format!("{res_w}×{res_h}")
        } else {
            "—".to_owned()
        },
    };

    let mut timeline = Vec::new();
    if let Some(instruction) = &s.current_instruction {
        timeline.push(TimelineItemView {
            id: "current-task".to_owned(),
            item_kind: "task".to_owned(),
            action_kind: None,
            title: instruction.clone(),
            failed: false,
            timestamp_ms: s.instruction_sent_ms.unwrap_or(now_ms),
        });
    }
    let mut visible_action_count = 0usize;
    for a in &s.actions {
        if a.kind == "move" {
            continue;
        }
        visible_action_count += 1;
        let key = format!("session.action.{}", a.kind);
        let localized = t.t(&key);
        let title = if localized == key {
            a.kind.clone()
        } else {
            localized
        };
        let failed = !a.status.is_empty() && a.status != "succeeded";
        timeline.push(TimelineItemView {
            id: a.id.clone(),
            item_kind: "action".to_owned(),
            action_kind: Some(a.kind.clone()),
            title,
            failed,
            timestamp_ms: a.timestamp_ms,
        });
    }
    timeline.reverse();

    let (empty_title, empty_sub) = match phase {
        AppPhase::Connecting if !signed_in => (
            t.t("session.stream.previewSignedOut.title"),
            t.t("session.stream.previewSignedOut.sub"),
        ),
        AppPhase::Connecting => (
            t.t("session.stream.waiting.title"),
            t.t("session.stream.waiting.sub"),
        ),
        AppPhase::Reconnecting => (
            t.t("session.stream.reconnect.title"),
            t.t("session.stream.reconnect.sub"),
        ),
        AppPhase::PreviewOnly if usb_preview && signed_in => (
            t.t("notice.previewSignedOut.title"),
            t.t("device.usbPreview"),
        ),
        AppPhase::PreviewOnly if !signed_in => (
            t.t("session.stream.previewSignedOut.title"),
            t.t("session.stream.previewSignedOut.sub"),
        ),
        AppPhase::PreviewOnly => (
            t.t("session.stream.preview.title"),
            t.t("session.stream.preview.sub"),
        ),
        _ => (
            t.t("session.stream.empty.title"),
            t.t("session.stream.empty.sub"),
        ),
    };
    let logs = if !s.activity_log.is_empty() {
        s.activity_log.join("\n")
    } else {
        s.last_action.clone().unwrap_or_else(|| "—".to_owned())
    };
    let session = SessionView {
        mode: mode.to_owned(),
        title: sess_title,
        subtitle: if is_connecting && fastest {
            t.t("settings.speedUltraHint")
        } else {
            sess_sub
        },
        current_instruction: s.current_instruction.clone(),
        metrics,
        action_count: visible_action_count,
        timeline,
        empty_title,
        empty_sub,
        logs,
        preview_only: is_preview_only,
        preview_action_label: is_preview_only.then(|| {
            if usb_preview && signed_in {
                t.t("onboarding.step.start.button")
            } else if signed_in {
                t.t("session.previewRetry")
            } else {
                t.t("onboarding.step.account.signIn")
            }
        }),
        preview_action_command: is_preview_only.then(|| {
            if signed_in {
                "retry_session"
            } else {
                "start_oauth"
            }
            .to_owned()
        }),
        preview_variant: if signed_in && !usb_preview {
            "warning"
        } else {
            "info"
        }
        .to_owned(),
    };

    // Composer
    let can_type = s.can_control_remote();
    let placeholder = if !signed_in {
        t.t("composer.placeholder.signedOut")
    } else if voice_active {
        t.t("composer.placeholder.voice")
    } else if can_type {
        t.t("composer.placeholder.live")
    } else if is_preview_only {
        t.t("composer.placeholder.preview")
    } else {
        t.t("composer.placeholder.offline")
    };
    let voice_title = if !signed_in {
        t.t("composer.voiceSignInTitle")
    } else {
        t.format(
            if voice_active {
                "composer.voiceOnTitle"
            } else {
                "composer.voiceOffTitle"
            },
            &params(&[("mic", &mic_label)]),
        )
    };
    let composer = ComposerView {
        can_type,
        disabled: !is_session,
        auth_required: !signed_in,
        placeholder,
        voice_active,
        voice_disabled: !is_live || is_reconnecting,
        voice_title,
        mic_disabled: !is_live || target_is_ios,
        mic_label: if voice_active {
            format!("{} · {}", t.t("toolbar.listening"), mic_label)
        } else {
            mic_label.clone()
        },
        stop_visible: is_session,
        quick_prompts: ["wechat", "scroll", "home", "screen"]
            .iter()
            .map(|k| QuickPromptView {
                label: t.t(&format!("composer.quick.{k}.label")),
                prompt: t.t(&format!("composer.quick.{k}.prompt")),
            })
            .collect(),
    };

    // Settings
    let speed_hint = if s.preferences.speed == "ultrafast" {
        t.t("settings.speedUltraHint")
    } else {
        t.t("settings.speedDefaultHint")
    };
    let mic_hint = if target_is_ios {
        t.t("settings.micIosHint")
    } else if effective_mic == "phone" {
        t.t("settings.micPhoneHint")
    } else {
        t.t("settings.micComputerHint")
    };
    let settings = SettingsView {
        theme: s.preferences.theme.clone(),
        language: s.preferences.language.clone(),
        speed: s.preferences.speed.clone(),
        reasoning: s.preferences.reasoning.clone(),
        mic: effective_mic.to_owned(),
        auto_connect: s.preferences.auto_connect,
        onboarding_completed: s.preferences.onboarding_completed,
        speed_hint,
        mic_hint,
        phone_mic_disabled: target_is_ios,
        signed_in,
        email,
        initial,
        expiry: s.auth.expires_at.clone().unwrap_or_default(),
        plan_label,
        unpaid,
    };

    ViewModel {
        phase,
        is_live,
        is_connecting,
        is_session,
        is_preview_only,
        has_active_device: active.is_some(),
        can_scan: s.can_scan_devices(),
        windows_iphone_usb: crate::WINDOWS_IPHONE_USB,
        can_preview: s.can_preview(),
        can_control_remote: s.can_control_remote(),
        auth_required: !signed_in,
        toolbar,
        notice,
        stage,
        onboarding,
        session,
        composer,
        settings,
    }
}

fn derive_notice(
    s: &AppSnapshot,
    t: &LocaleBundle,
    is_session: bool,
    signed_in: bool,
    unpaid: bool,
    plan_label: &str,
) -> Option<NoticeView> {
    if s.phase == AppPhase::PreviewOnly {
        if !signed_in {
            return Some(NoticeView {
                key: "preview:signed_out".to_owned(),
                variant: "info".to_owned(),
                title: t.t("notice.previewSignedOut.title"),
                body: t.t("notice.previewSignedOut.body"),
                action_label: Some(t.t("onboarding.step.account.signIn")),
                action_command: Some("start_oauth".to_owned()),
            });
        }
        if crate::WINDOWS_IPHONE_USB
            && s.error.is_none()
            && s.active_device
                .as_ref()
                .is_some_and(|d| d.platform == "ios")
        {
            return Some(NoticeView {
                key: "preview:usb".to_owned(),
                variant: "info".to_owned(),
                title: t.t("notice.previewSignedOut.title"),
                body: t.t("device.usbPreview"),
                action_label: Some(t.t("onboarding.step.start.button")),
                action_command: Some("retry_session".to_owned()),
            });
        }
        let err = s.error.as_ref();
        let switch = matches!(
            err.map(|e| e.kind()),
            Some("fastest_unknown" | "fastest_required")
        );
        let title_key = err
            .map(|e| format!("errors.{}.title", e.code))
            .unwrap_or_else(|| "notice.preview.title".to_owned());
        let title = {
            let v = t.t(&title_key);
            if v == title_key {
                t.t("notice.preview.title")
            } else {
                v
            }
        };
        let body = err
            .map(|e| e.localize(t))
            .unwrap_or_else(|| t.t("notice.preview.body"));
        return Some(NoticeView {
            key: format!(
                "preview:{}:{:?}",
                err.map(|e| e.code.as_str()).unwrap_or("generic"),
                body
            ),
            variant: "warning".to_owned(),
            title,
            body,
            action_label: Some(t.t(if switch {
                "settings.useDefault"
            } else {
                "session.previewRetry"
            })),
            action_command: Some(
                if switch {
                    "use_default"
                } else {
                    "retry_session"
                }
                .to_owned(),
            ),
        });
    }
    if s.phase == AppPhase::Error {
        let err = s
            .error
            .clone()
            .unwrap_or_else(|| crate::error::AppError::new("generic"));
        let kind = err.kind().to_owned();
        let title_key = format!("errors.{}.title", err.code);
        let title = {
            let v = t.t(&title_key);
            if v == title_key {
                t.t("errors.generic.title")
            } else {
                v
            }
        };
        let body = err.localize(t);
        let (variant, action_label, action_command) = match kind.as_str() {
            "auth_expired" => (
                "warning",
                Some(t.t("notice.signInAgain")),
                Some("start_oauth"),
            ),
            "fastest_required" | "fastest_unknown" => (
                "warning",
                Some(t.t("settings.useDefault")),
                Some("use_default"),
            ),
            "plan_required" => ("warning", Some(t.t("notice.switchAccount")), Some("logout")),
            "access_denied" => ("warning", Some(t.t("notice.retry")), Some("retry_session")),
            "unauthorized" => (
                "warning",
                Some(t.t("notice.refresh")),
                Some("refresh_devices"),
            ),
            "adb_missing" => ("danger", None, None),
            _ => ("danger", Some(t.t("notice.retry")), Some("retry_session")),
        };
        return Some(NoticeView {
            key: format!("err:{}:{body}", err.code),
            variant: variant.to_owned(),
            title,
            body,
            action_label,
            action_command: action_command.map(str::to_owned),
        });
    }
    if is_session {
        return None;
    }
    if s.devices.iter().any(|d| d.status == "unauthorized") {
        return Some(NoticeView {
            key: "unauth-device".to_owned(),
            variant: "warning".to_owned(),
            title: t.t("errors.unauthorized.title"),
            body: t.t("errors.unauthorized.body"),
            action_label: Some(t.t("notice.refresh")),
            action_command: Some("refresh_devices".to_owned()),
        });
    }
    if !s.devices.is_empty() && !s.devices.iter().any(|d| d.is_online()) {
        return Some(NoticeView {
            key: "offline-device".to_owned(),
            variant: "warning".to_owned(),
            title: t.t("errors.offline.title"),
            body: t.t("device.offlineHint"),
            action_label: Some(t.t("notice.refresh")),
            action_command: Some("refresh_devices".to_owned()),
        });
    }
    if unpaid {
        return Some(NoticeView {
            key: format!("free:{plan_label}"),
            variant: "info".to_owned(),
            title: t.format("notice.free.title", &params(&[("plan", plan_label)])),
            body: t.t("notice.free.body"),
            action_label: None,
            action_command: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Preferences;
    use crate::error::AppError;
    use crate::state::{ActionEvent, AuthSnapshot, TelemetrySnapshot};

    fn online_device() -> DeviceSummary {
        DeviceSummary {
            id: "usb-1".to_owned(),
            platform: "android".to_owned(),
            name: "PHY110 (Phone)".to_owned(),
            detail: "Android 15 · USB".to_owned(),
            os_version: Some("15".to_owned()),
            is_simulator: false,
            width: 480,
            height: 1056,
            status: "online".to_owned(),
            connection: "usb".to_owned(),
        }
    }

    #[test]
    fn preview_layout_preserves_aspect_and_detects_landscape() {
        let portrait = compute_preview_layout(500.0, 620.0, 480, 1056);
        assert!(!portrait.is_landscape);
        assert!((portrait.height - 580.0).abs() < 0.01);
        assert!(portrait.width < portrait.height);

        let landscape = compute_preview_layout(400.0, 620.0, 1056, 480);
        assert!(landscape.is_landscape);
        assert!(landscape.width > landscape.height);
        assert!(landscape.width <= 372.0);

        let tiny = compute_preview_layout(0.0, 0.0, 0, 0);
        assert!(tiny.width > 0.0 && tiny.width <= 120.0 && tiny.height >= 180.0);
    }

    #[test]
    fn derives_signed_out_onboarding_with_active_scan_and_login_guided_controls() {
        let snap = AppSnapshot {
            phase: AppPhase::SignedOut,
            preferences: Preferences::default(),
            ..AppSnapshot::default()
        };
        let bundle = LocaleBundle::with_system_locale(Some("en"), None);
        let view = derive_view(&snap, &bundle, 0.0);
        assert!(view.can_scan);
        assert!(!view.can_preview);
        assert!(!view.can_control_remote);
        assert!(view.auth_required);
        assert_eq!(view.onboarding.account.state, "current");
        assert_eq!(view.onboarding.device.state, "current");
        assert_eq!(view.onboarding.start_action, "start_oauth");
        assert!(!view.onboarding.start_disabled);
        assert!(!view.onboarding.can_preview);
        assert!(!view.composer.can_type);
        assert!(view.composer.auth_required);
        assert!(!view.composer.stop_visible);
    }

    #[test]
    fn signed_out_online_device_allows_local_preview_and_gates_remote_behind_login() {
        let dev = online_device();
        let found = AppSnapshot {
            phase: AppPhase::SignedOut,
            devices: vec![dev.clone()],
            selected_device: Some(dev.id.clone()),
            preferences: Preferences::default(),
            ..AppSnapshot::default()
        };
        let bundle = LocaleBundle::with_system_locale(Some("zh"), None);
        let view = derive_view(&found, &bundle, 0.0);
        assert!(view.can_scan);
        assert!(view.can_preview);
        assert!(!view.can_control_remote);
        assert!(view.auth_required);
        assert_eq!(view.toolbar.device_label, "PHY110");
        assert_eq!(view.stage.empty_title, "PHY110");
        assert_eq!(view.onboarding.device.state, "done");
        assert_eq!(view.onboarding.start.state, "current");
        assert!(view.onboarding.can_preview);
        assert_eq!(view.onboarding.start_action, "start_oauth");

        let previewing = AppSnapshot {
            phase: AppPhase::PreviewOnly,
            devices: vec![dev.clone()],
            selected_device: Some(dev.id.clone()),
            active_device: Some(dev),
            preferences: Preferences::default(),
            ..AppSnapshot::default()
        };
        let pv = derive_view(&previewing, &bundle, 0.0);
        assert!(pv.is_session);
        assert!(pv.is_preview_only);
        assert!(!pv.can_preview);
        assert!(!pv.can_control_remote);
        assert!(pv.auth_required);
        assert_eq!(pv.session.title, "本地预览中");
        assert_eq!(pv.session.subtitle, "登录 ChatGPT 后可语音/文字操控");
        assert_eq!(pv.session.preview_variant, "info");
        assert_eq!(
            pv.session.preview_action_command.as_deref(),
            Some("start_oauth")
        );
        assert_eq!(
            pv.session.preview_action_label.as_deref(),
            Some("使用 ChatGPT 登录")
        );
        let notice = pv.notice.unwrap();
        assert_eq!(notice.variant, "info");
        assert_eq!(notice.action_command.as_deref(), Some("start_oauth"));
        assert!(notice.body.contains("登录 ChatGPT 后可语音/文字操控"));
        assert!(!pv.composer.can_type);
        assert!(pv.composer.auth_required);
        assert!(pv.composer.voice_disabled);
        assert!(pv.composer.stop_visible);
    }

    #[test]
    fn signed_out_unauthorized_and_offline_devices_surface_actionable_notices() {
        let mut unauth = online_device();
        unauth.status = "unauthorized".to_owned();
        let snap = AppSnapshot {
            phase: AppPhase::SignedOut,
            devices: vec![unauth.clone()],
            selected_device: Some(unauth.id.clone()),
            preferences: Preferences::default(),
            ..AppSnapshot::default()
        };
        let zh = LocaleBundle::with_system_locale(Some("zh"), None);
        let view = derive_view(&snap, &zh, 0.0);
        assert!(view.can_scan);
        assert!(!view.can_preview);
        assert_eq!(view.onboarding.device.state, "warning");
        assert_eq!(view.stage.empty_title, "请在手机上允许 USB 调试");
        let notice = view.notice.expect("unauthorized notice while signed out");
        assert_eq!(notice.key, "unauth-device");
        assert_eq!(notice.title, "请在手机上允许 USB 调试");
        assert_eq!(notice.action_command.as_deref(), Some("refresh_devices"));

        let mut offline = online_device();
        offline.status = "offline".to_owned();
        let snap = AppSnapshot {
            phase: AppPhase::SignedOut,
            devices: vec![offline.clone()],
            selected_device: Some(offline.id.clone()),
            preferences: Preferences::default(),
            ..AppSnapshot::default()
        };
        let view = derive_view(&snap, &zh, 0.0);
        let notice = view.notice.expect("offline notice while signed out");
        assert_eq!(notice.key, "offline-device");
        assert_eq!(notice.action_command.as_deref(), Some("refresh_devices"));
    }

    #[test]
    fn derives_thinking_window_and_localizes_timeline_in_rust() {
        let dev = online_device();
        let snap = AppSnapshot {
            phase: AppPhase::Streaming,
            auth: AuthSnapshot {
                signed_in: true,
                is_paid: true,
                plan: Some("promax".into()),
                ..AuthSnapshot::default()
            },
            devices: vec![dev.clone()],
            active_device: Some(dev),
            current_instruction: Some("Open Settings".into()),
            instruction_sent_ms: Some(1_000.0),
            telemetry: TelemetrySnapshot {
                fps: 23.7,
                rtt_ms: Some(38.4),
                bitrate_kbps: 4000,
                width: 480,
                height: 1056,
                ..TelemetrySnapshot::default()
            },
            ..AppSnapshot::default()
        };
        let de = LocaleBundle::with_system_locale(Some("de"), None);
        let thinking = derive_view(&snap, &de, 5_000.0);
        assert!(thinking.can_control_remote);
        assert!(thinking.composer.can_type);
        assert!(!thinking.composer.auth_required);
        assert_eq!(thinking.session.mode, "thinking");
        assert_eq!(thinking.settings.plan_label, "ProMax");
        assert_eq!(thinking.session.metrics.fps.display, "24");
        assert_eq!(thinking.session.metrics.bitrate.display, "4.0");

        let ready = derive_view(&snap, &de, 20_000.0);
        assert_eq!(ready.session.mode, "ready");

        let mut with_actions = snap;
        with_actions.actions = vec![
            ActionEvent {
                id: "m0".into(),
                kind: "move".into(),
                raw_type: "computer.move".into(),
                status: "succeeded".into(),
                timestamp_ms: 2_000.0,
            },
            ActionEvent {
                id: "c1".into(),
                kind: "click".into(),
                raw_type: "computer.click".into(),
                status: "succeeded".into(),
                timestamp_ms: 3_000.0,
            },
        ];
        let acted = derive_view(&with_actions, &de, 4_000.0);
        assert_eq!(acted.session.action_count, 1);
        assert_eq!(acted.session.timeline.len(), 2);
        assert_eq!(acted.session.timeline[0].title, "Bildschirm angetippt");
    }

    #[test]
    fn preview_only_keeps_session_shell_disables_controls_and_offers_retry() {
        let dev = online_device();
        let snap = AppSnapshot {
            phase: AppPhase::PreviewOnly,
            auth: AuthSnapshot {
                signed_in: true,
                is_paid: true,
                ..AuthSnapshot::default()
            },
            telemetry: TelemetrySnapshot {
                fps: 23.4,
                bitrate_kbps: 4000,
                rtt_ms: None,
                width: 480,
                height: 1056,
                actions_executed: 0,
                frames_received: 42,
            },
            devices: vec![dev.clone()],
            active_device: Some(dev),
            error: Some(AppError::new("access_denied")),
            ..AppSnapshot::default()
        };
        let bundle = LocaleBundle::with_system_locale(Some("zh"), None);
        let view = derive_view(&snap, &bundle, 0.0);
        assert!(view.is_session);
        assert!(view.is_preview_only);
        assert!(!view.can_control_remote);
        assert!(!view.auth_required);
        assert!(!view.composer.can_type);
        assert!(!view.composer.auth_required);
        assert!(view.composer.voice_disabled);
        assert!(view.composer.stop_visible);
        assert_eq!(view.session.preview_variant, "warning");
        assert_eq!(
            view.session.preview_action_command.as_deref(),
            Some("retry_session")
        );
        assert_eq!(
            view.session.metrics.fps.display, "23",
            "local preview telemetry must show real stream FPS instead of —"
        );
        assert_eq!(
            view.session.metrics.bitrate.display, "4.0",
            "local preview telemetry must show real stream bitrate instead of —"
        );
        assert_eq!(view.session.metrics.resolution, "480×1056");
        assert_eq!(
            view.session.metrics.latency.display, "—",
            "local adb preview has no WebRTC RTT sample"
        );
        let notice = view.notice.unwrap();
        assert_eq!(notice.variant, "warning");
        assert_eq!(notice.action_command.as_deref(), Some("retry_session"));
        assert_eq!(notice.action_label.as_deref(), Some("重试远程控制"));
    }

    #[test]
    fn ios_target_disables_phone_mic_and_computer_mic_toggle() {
        let ios = DeviceSummary {
            id: "ios-1".to_owned(),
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
        let snap = AppSnapshot {
            phase: AppPhase::Streaming,
            devices: vec![ios.clone()],
            selected_device: Some(ios.id.clone()),
            preferences: Preferences::default(),
            ..AppSnapshot::default()
        };
        let bundle = LocaleBundle::with_system_locale(Some("en"), None);
        let view = derive_view(&snap, &bundle, 0.0);
        assert!(view.settings.phone_mic_disabled);
        assert_eq!(view.settings.mic, "computer");
        assert!(view.composer.mic_disabled);
    }
}

export type AppPhase =
  | "idle"
  | "signed_out"
  | "device_found"
  | "connecting"
  | "preview_only"
  | "streaming"
  | "controlling"
  | "reconnecting"
  | "error";

export interface AppError {
  code: string;
  params: Record<string, string>;
  detail?: string | null;
}

export interface LocaleInfo {
  code: string;
  native_name: string;
  english_name: string;
  bcp47: string;
}

export interface LocaleBundle {
  preference: string | null;
  locale: string;
  bcp47: string;
  system_locale: string | null;
  locales: LocaleInfo[];
  messages: Record<string, string>;
}

export interface Preferences {
  speed: string;
  reasoning: string;
  auto_connect: boolean;
  mic: string;
  language: string | null;
  theme: string;
  onboarding_completed: boolean;
}

export interface DeviceSummary {
  id: string;
  platform: string;
  name: string;
  detail: string;
  is_simulator: boolean;
  width: number;
  height: number;
  status: string;
  connection: string;
  os_version?: string | null;
}

export interface AppSnapshot {
  phase: AppPhase;
  auth: {
    signed_in: boolean;
    email: string | null;
    account_id: string | null;
    plan: string | null;
    is_paid: boolean;
    expires_at: string | null;
    codex_available: boolean;
    oauth_waiting: boolean;
  };
  devices: DeviceSummary[];
  selected_device: string | null;
  active_device: DeviceSummary | null;
  preferences: Preferences;
  current_instruction: string | null;
  refreshing: boolean;
  error: AppError | null;
  status_line: string;
}

export interface DeviceView {
  id: string;
  platform: string;
  name: string;
  detail: string;
  status: string;
  status_label: string;
  connection_label: string;
  is_online: boolean;
  is_selected: boolean;
  selectable: boolean;
  hint: string;
}

export interface NoticeView {
  key: string;
  variant: "info" | "warning" | "danger";
  title: string;
  body: string;
  action_label: string | null;
  action_command: "start_oauth" | "logout" | "refresh_devices" | "retry_session" | "use_default" | null;
}

export interface StepView {
  state: "current" | "done" | "dimmed" | "warning";
  title: string;
  desc: string;
}

export interface MetricView {
  value: number | null;
  display: string;
  unit: string;
}

export interface TimelineItemView {
  id: string;
  item_kind: "task" | "action";
  action_kind: string | null;
  title: string;
  failed: boolean;
  timestamp_ms: number;
}

export interface QuickPromptView {
  label: string;
  prompt: string;
}

export interface ViewModel {
  phase: AppPhase;
  is_live: boolean;
  is_connecting: boolean;
  is_session: boolean;
  is_preview_only: boolean;
  has_active_device: boolean;
  can_scan: boolean;
  windows_iphone_usb: boolean;
  can_preview: boolean;
  can_control_remote: boolean;
  auth_required: boolean;
  toolbar: {
    device_label: string;
    platform: string | null;
    dot: "idle" | "online" | "live" | "connecting" | "warning" | "error";
    connection_label: string | null;
    voice_active: boolean;
    voice_label: string;
  };
  notice: NoticeView | null;
  stage: {
    device_name: string;
    device_detail: string;
    badge: string | null;
    empty_title: string;
    empty_sub: string;
    show_loader: boolean;
    show_reconnecting: boolean;
    resolution: string;
    orientation: string;
    width: number;
    height: number;
  };
  onboarding: {
    title: string;
    subtitle: string;
    account: StepView;
    account_done: boolean;
    show_default: boolean;
    show_auth_actions: boolean;
    show_reauth: boolean;
    oauth_waiting: boolean;
    codex_available: boolean;
    account_email: string;
    account_initial: string;
    plan_label: string;
    unpaid: boolean;
    device: StepView;
    start: StepView;
    start_disabled: boolean;
    start_action: "start_oauth" | "connect_device";
    start_label: string;
    can_preview: boolean;
    preview_label: string;
    devices: DeviceView[];
    refreshing: boolean;
  };
  session: {
    mode: "ready" | "connecting" | "reconnecting" | "acting" | "listening" | "thinking" | "preview";
    title: string;
    subtitle: string;
    current_instruction: string | null;
    metrics: {
      latency: MetricView;
      fps: MetricView;
      bitrate: MetricView;
      resolution: string;
    };
    action_count: number;
    timeline: TimelineItemView[];
    empty_title: string;
    empty_sub: string;
    logs: string;
    preview_only: boolean;
    preview_action_label: string | null;
    preview_action_command: "start_oauth" | "retry_session" | null;
    preview_variant: "info" | "warning";
  };
  composer: {
    can_type: boolean;
    disabled: boolean;
    auth_required: boolean;
    placeholder: string;
    voice_active: boolean;
    voice_disabled: boolean;
    voice_title: string;
    mic_disabled: boolean;
    mic_label: string;
    stop_visible: boolean;
    quick_prompts: QuickPromptView[];
  };
  settings: {
    theme: string;
    language: string | null;
    speed: string;
    reasoning: string;
    mic: string;
    auto_connect: boolean;
    onboarding_completed: boolean;
    speed_hint: string;
    mic_hint: string;
    phone_mic_disabled: boolean;
    signed_in: boolean;
    email: string;
    initial: string;
    expiry: string;
    plan_label: string;
    unpaid: boolean;
  };
}

export interface DesktopState {
  snapshot: AppSnapshot;
  i18n: LocaleBundle;
  view: ViewModel;
}

export interface PreviewLayout {
  width: number;
  height: number;
  aspect_ratio: number;
  is_landscape: boolean;
}

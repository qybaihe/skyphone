mod config;
mod devices;
mod error;
mod fastest;
#[cfg(test)]
mod fixture;
mod preview;
mod session;
mod state;
mod tray;
mod view;

const WINDOWS_IPHONE_USB: bool = cfg!(all(windows, feature = "windows-iphone-usb"));

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use config::Preferences;
use error::AppError;
use session::AppController;
use skyphone::i18n::{params, translate, LocaleBundle, MessageMap};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent, Wry};
use view::{compute_preview_layout, DesktopState, PreviewLayout};

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn get_state(ctrl: tauri::State<'_, Arc<AppController>>) -> DesktopState {
    ctrl.desktop_state()
}

#[tauri::command]
fn get_i18n(ctrl: tauri::State<'_, Arc<AppController>>) -> LocaleBundle {
    ctrl.i18n()
}

#[tauri::command]
fn translate_message(
    key: String,
    args: Option<MessageMap>,
    locale: Option<String>,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> String {
    let empty = MessageMap::new();
    let params_ref = args.as_ref().unwrap_or(&empty);
    match locale {
        Some(tag) => translate(&tag, &key, params_ref),
        None => ctrl.i18n().format(&key, params_ref),
    }
}

#[tauri::command]
async fn set_locale(
    locale: Option<String>,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<DesktopState, AppError> {
    let prefs = Preferences {
        language: locale,
        ..ctrl.snapshot().preferences
    };
    Arc::clone(&ctrl).update_preferences(prefs).await
}

#[tauri::command]
async fn set_theme(
    theme: String,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<DesktopState, AppError> {
    let prefs = Preferences {
        theme,
        ..ctrl.snapshot().preferences
    };
    Arc::clone(&ctrl).update_preferences(prefs).await
}

#[tauri::command]
#[cfg(all(windows, feature = "windows-iphone-usb"))]
async fn preview_touch(
    device_id: String,
    start: [f64; 2],
    end: [f64; 2],
    duration_ms: u64,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<(), AppError> {
    ctrl.preview_touch(&device_id, start, end, duration_ms)
        .await
}

#[tauri::command]
fn fit_preview_frame(bounds_w: f64, bounds_h: f64, stream_w: u32, stream_h: u32) -> PreviewLayout {
    compute_preview_layout(bounds_w, bounds_h, stream_w, stream_h)
}

#[tauri::command]
fn localize_action(
    kind: String,
    locale: Option<String>,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> String {
    let bundle = ctrl.i18n();
    let _ = params(&[]);
    let target = locale.unwrap_or(bundle.locale);
    translate(
        &target,
        &format!("session.action.{kind}"),
        &MessageMap::new(),
    )
}

#[tauri::command]
fn subscribe_frames(channel: tauri::ipc::Channel, ctrl: tauri::State<'_, Arc<AppController>>) {
    Arc::clone(&ctrl).subscribe_frames(channel);
}

#[tauri::command]
async fn start_oauth(ctrl: tauri::State<'_, Arc<AppController>>) -> Result<String, AppError> {
    Arc::clone(&ctrl).start_oauth().await
}

#[tauri::command]
async fn cancel_oauth(ctrl: tauri::State<'_, Arc<AppController>>) -> Result<(), AppError> {
    ctrl.cancel_oauth().await;
    Ok(())
}

#[tauri::command]
async fn import_codex(ctrl: tauri::State<'_, Arc<AppController>>) -> Result<(), AppError> {
    Arc::clone(&ctrl).import_codex_credentials().await
}

#[tauri::command]
async fn logout(ctrl: tauri::State<'_, Arc<AppController>>) -> Result<(), AppError> {
    Arc::clone(&ctrl).logout().await
}

#[tauri::command]
async fn connect_device(
    device_id: Option<String>,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<(), AppError> {
    Arc::clone(&ctrl).connect_device(device_id).await
}

#[tauri::command]
async fn disconnect_device(ctrl: tauri::State<'_, Arc<AppController>>) -> Result<(), AppError> {
    ctrl.disconnect().await;
    Ok(())
}

#[tauri::command]
async fn send_instruction(
    text: String,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<(), AppError> {
    ctrl.send_instruction(text).await
}

#[tauri::command]
async fn set_voice(
    enabled: bool,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<(), AppError> {
    ctrl.set_voice(enabled).await
}

#[tauri::command]
async fn select_device(
    device_id: Option<String>,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<(), AppError> {
    Arc::clone(&ctrl).select_device(device_id).await;
    Ok(())
}

#[tauri::command]
async fn update_preferences(
    prefs: Preferences,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<DesktopState, AppError> {
    Arc::clone(&ctrl).update_preferences(prefs).await
}

#[tauri::command]
fn set_onboarding_completed(
    completed: bool,
    ctrl: tauri::State<'_, Arc<AppController>>,
) -> Result<DesktopState, AppError> {
    ctrl.set_onboarding_completed(completed)
}

#[tauri::command]
async fn refresh_devices(ctrl: tauri::State<'_, Arc<AppController>>) -> Result<(), AppError> {
    Arc::clone(&ctrl).refresh_devices_manual().await;
    Ok(())
}

#[tauri::command]
fn hide_to_tray(window: tauri::WebviewWindow) {
    let _ = window.hide();
}

pub(crate) fn quit_app(app: &AppHandle<Wry>, ctrl: &Arc<AppController>) {
    if SHUTTING_DOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    let app_handle = app.clone();
    let controller = Arc::clone(ctrl);
    tauri::async_runtime::spawn(async move {
        controller.shutdown().await;
        app_handle.exit(0);
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_state,
            get_i18n,
            translate_message,
            set_locale,
            set_theme,
            #[cfg(all(windows, feature = "windows-iphone-usb"))]
            preview_touch,
            fit_preview_frame,
            localize_action,
            subscribe_frames,
            start_oauth,
            cancel_oauth,
            import_codex,
            logout,
            connect_device,
            disconnect_device,
            send_instruction,
            set_voice,
            select_device,
            update_preferences,
            set_onboarding_completed,
            refresh_devices,
            hide_to_tray,
        ])
        .setup(|app| {
            let controller = AppController::new(app.handle().clone())?;
            tray::setup_tray(app.handle(), &controller)?;
            app.manage(controller);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if SHUTTING_DOWN.load(Ordering::SeqCst) {
                    return;
                }
                api.prevent_close();
                #[cfg(windows)]
                quit_app(window.app_handle(), &window.state::<Arc<AppController>>());
                #[cfg(not(windows))]
                let _ = window.hide();
            }
        });

    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building skyphone desktop app");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            if !SHUTTING_DOWN.load(Ordering::SeqCst) {
                api.prevent_exit();
                if let Some(ctrl) = app_handle
                    .try_state::<Arc<AppController>>()
                    .map(|s| Arc::clone(&s))
                {
                    quit_app(app_handle, &ctrl);
                }
            }
        }
    });
}

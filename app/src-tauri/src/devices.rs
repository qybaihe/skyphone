use std::collections::HashMap;
use std::time::Duration;

use skyphone::adb::Adb;

use crate::state::{short_device_name, DeviceSummary};

pub const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Polls online ADB devices (Android phones & emulators) and, on Windows and macOS, iOS devices.
/// Per-device Android properties are cached so steady-state polling only runs `adb devices -l`.
#[derive(Default)]
pub struct DevicePoller {
    android_cache: HashMap<String, DeviceSummary>,
}

impl DevicePoller {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn poll(&mut self) -> Vec<DeviceSummary> {
        let android = self.poll_android().await;
        #[cfg(any(target_os = "macos", all(windows, feature = "windows-iphone-usb")))]
        {
            let mut devices = android;
            devices.extend(poll_ios().await);
            devices
        }
        #[cfg(not(any(target_os = "macos", all(windows, feature = "windows-iphone-usb"))))]
        android
    }

    async fn poll_android(&mut self) -> Vec<DeviceSummary> {
        let Ok(adb) = Adb::discover(None) else {
            self.android_cache.clear();
            return Vec::new();
        };
        let Ok(raw_list) = adb.output(&["devices", "-l"]).await else {
            // A failed query is not evidence of an unplug/replug.
            return self.android_cache.values().cloned().collect();
        };
        let rows = parse_adb_rows(&raw_list);
        let serials: Vec<String> = rows
            .iter()
            .filter(|(_, state)| state == "device")
            .map(|(serial, _)| serial.clone())
            .collect();
        self.android_cache.retain(|k, _| serials.contains(k));
        let mut out = Vec::with_capacity(rows.len());
        for serial in &serials {
            if let Some(cached) = self.android_cache.get(serial) {
                out.push(cached.clone());
                continue;
            }
            if let Ok(info) = adb.device_info(serial, 1056).await {
                let name = if info.model.trim().is_empty() || info.model == "unknown" {
                    serial.clone()
                } else {
                    info.model.clone()
                };
                let conn = android_connection(serial);
                let summary = DeviceSummary {
                    id: serial.clone(),
                    platform: "android".to_owned(),
                    name: short_device_name(&name),
                    detail: String::new(),
                    os_version: Some(info.android_version),
                    is_simulator: conn != "usb",
                    width: info.stream_width,
                    height: info.stream_height,
                    status: "online".to_owned(),
                    connection: conn.to_owned(),
                };
                self.android_cache.insert(serial.clone(), summary.clone());
                out.push(summary);
            }
        }
        for (serial, state) in rows {
            if state == "device" {
                continue;
            }
            let conn = android_connection(&serial);
            out.push(DeviceSummary {
                id: serial,
                platform: "android".to_owned(),
                name: String::new(),
                detail: String::new(),
                os_version: None,
                is_simulator: conn != "usb",
                width: 0,
                height: 0,
                status: state,
                connection: conn.to_owned(),
            });
        }
        out
    }
}

pub fn android_connection(serial: &str) -> &'static str {
    if serial.starts_with("emulator-") {
        "emulator"
    } else if serial.contains(':') {
        "wireless"
    } else {
        "usb"
    }
}

pub fn parse_adb_rows(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("List of devices"))
        .filter_map(|line| {
            let mut cols = line.split_whitespace();
            let serial = cols.next()?;
            let state = cols.next()?;
            Some((serial.to_owned(), state.to_owned()))
        })
        .collect()
}

#[cfg(any(target_os = "macos", all(windows, feature = "windows-iphone-usb")))]
async fn poll_ios() -> Vec<DeviceSummary> {
    let devices = tokio::time::timeout(
        Duration::from_secs(6),
        skyphone::ios::discover_all_devices(),
    )
    .await
    .unwrap_or_default();
    devices
        .into_iter()
        .map(|d| {
            let (w, h) = if d.width == 0 {
                (0, 0)
            } else {
                d.stream_size(1056)
            };
            let name = if d.is_simulator || d.name.trim().is_empty() {
                d.model.clone()
            } else {
                d.name.clone()
            };
            let connection = if d.is_simulator { "simulator" } else { "usb" };
            DeviceSummary {
                id: d.udid,
                platform: "ios".to_owned(),
                name: short_device_name(&name),
                detail: String::new(),
                os_version: (!d.ios_version.is_empty()).then_some(d.ios_version),
                is_simulator: d.is_simulator,
                width: w,
                height: h,
                status: "online".to_owned(),
                connection: connection.to_owned(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poller_starts_empty() {
        let poller = DevicePoller::new();
        assert!(poller.android_cache.is_empty());
    }

    #[test]
    fn parses_unauthorized_and_offline_adb_rows() {
        let out = "List of devices attached\nR58M123 device usb:1 product:foo\nR58M124 unauthorized usb:2\nemulator-5554 offline\n\n";
        assert_eq!(
            parse_adb_rows(out),
            vec![
                ("R58M123".to_owned(), "device".to_owned()),
                ("R58M124".to_owned(), "unauthorized".to_owned()),
                ("emulator-5554".to_owned(), "offline".to_owned()),
            ]
        );
        assert_eq!(android_connection("emulator-5554"), "emulator");
        assert_eq!(android_connection("192.168.1.8:5555"), "wireless");
        assert_eq!(android_connection("R58M123"), "usb");
    }
}

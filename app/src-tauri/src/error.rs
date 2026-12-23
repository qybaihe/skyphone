use std::fmt;

use serde::{Deserialize, Serialize};
use skyphone::i18n::{params, LocaleBundle, MessageMap};

/// Structured error returned by Tauri commands and stored in `AppSnapshot`.
/// Frontend localizes `code` + `params` via the Rust-provided catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppError {
    pub code: String,
    #[serde(default)]
    pub params: MessageMap,
    /// Sanitized diagnostic detail (never contains raw HTML bodies or credentials).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl AppError {
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            params: MessageMap::new(),
            detail: None,
        }
    }

    pub fn with_param(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn kind(&self) -> &str {
        match self.code.as_str() {
            "access_denied"
            | "access_denied_region"
            | "access_denied_network"
            | "access_denied_model" => "access_denied",
            other => other,
        }
    }

    pub fn localize(&self, bundle: &LocaleBundle) -> String {
        if self.code == "ios_usb" {
            if let Some(detail) = self.detail.as_deref().filter(|s| !s.is_empty()) {
                return detail.to_owned();
            }
        }
        let body_key = format!("errors.{}.body", self.code);
        let direct_key = format!("errors.{}", self.code);
        let body = bundle.format(&body_key, &self.params);
        if body != body_key {
            return body;
        }
        let direct = bundle.format(&direct_key, &self.params);
        if direct != direct_key {
            return direct;
        }
        if let Some(detail) = &self.detail {
            if !detail.trim().is_empty() {
                return detail.clone();
            }
        }
        bundle.t("errors.generic.body")
    }

    /// Maps backend / transport errors to stable localization codes without leaking raw HTML.
    pub fn from_raw(raw: &str) -> Self {
        let lower = raw.to_ascii_lowercase();
        let first_line = sanitize_detail(raw);
        if lower.contains("iphone usb:") {
            Self::new("ios_usb").with_detail(first_line)
        } else if lower.contains("unsupported_country") || lower.contains("unsupported_region") {
            Self::new("access_denied_region")
        } else if lower.contains("cloudflare")
            || lower.contains("<html")
            || lower.contains("<!doctype")
        {
            Self::new("access_denied_network")
        } else if lower.contains("model_not_found") || lower.contains("model_not_available") {
            Self::new("access_denied_model")
        } else if lower.contains("403") || lower.contains("forbidden") {
            if lower.contains("paid chatgpt subscription") || lower.contains("quota") {
                Self::new("plan_required")
            } else {
                Self::new("access_denied")
            }
        } else if lower.contains("401")
            || lower.contains("session expired")
            || lower.contains("sign in again")
            || lower.contains("not signed in")
            || (lower.contains("credentials") && lower.contains("expired"))
        {
            Self::new("auth_expired")
        } else if lower.contains("unauthorized")
            || (lower.contains("usb debugging") && lower.contains("allow"))
        {
            Self::new("unauthorized")
        } else if lower.contains("adb not found") || lower.contains("platform-tools") {
            Self::new("adb_missing")
        } else if lower.contains("webdriveragent")
            || lower.contains("wda")
            || lower.contains("8100")
        {
            Self::new("wda_unreachable")
        } else if lower.contains("disconnected")
            || lower.contains("offline")
            || lower.contains("went offline")
            || lower.contains("no longer online")
        {
            Self::new("device_disconnected").with_param("name", first_line.clone())
        } else if lower.contains("already in use") || lower.contains("port ") {
            Self::new("port_in_use")
        } else if lower.contains("timed out") || lower.contains("connection refused") {
            Self::new("network_unreachable")
        } else {
            Self::new("generic").with_detail(first_line)
        }
    }

    pub fn from_skydive_http(status: u16, reason: &str) -> Self {
        let lower = reason.to_ascii_lowercase();
        match status {
            401 => Self::new("auth_expired"),
            403 => {
                if lower.contains("unsupported_country") || lower.contains("unsupported_region") {
                    Self::new("access_denied_region")
                } else if lower.contains("cloudflare") || lower.contains("<html") {
                    Self::new("access_denied_network")
                } else if lower.contains("model_not_found") || lower.contains("model_not_available")
                {
                    Self::new("access_denied_model")
                } else {
                    Self::new("access_denied")
                }
            }
            0 => Self::new("network_unreachable"),
            code => Self::new("skydive_unavailable").with_param("status", code.to_string()),
        }
    }
}

pub fn sanitize_detail(raw: &str) -> String {
    raw.lines()
        .next()
        .unwrap_or(raw)
        .chars()
        .take(160)
        .collect()
}

impl std::error::Error for AppError {}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(detail) = &self.detail {
            write!(f, "{}: {detail}", self.code)
        } else if self.params.is_empty() {
            write!(f, "{}", self.code)
        } else {
            write!(f, "{} {:?}", self.code, self.params)
        }
    }
}

pub fn invalid_value_error(code: &str, value: &str) -> AppError {
    let _ = params(&[]);
    AppError::new(code).with_param("value", value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_403_neutrally_without_leaking_html_or_private_data() {
        let err = AppError::from_raw("handshake failed: HTTP 403 forbidden");
        assert_eq!(err.code, "access_denied");
        let html = AppError::from_raw("HTTP 403 <html>Cloudflare private account details</html>");
        assert_eq!(html.code, "access_denied_network");
        assert!(html.detail.is_none());
        let region = AppError::from_raw("HTTP 403 unsupported_country");
        assert_eq!(region.code, "access_denied_region");
        let quota = AppError::from_raw("HTTP 403 paid ChatGPT subscription required");
        assert_eq!(quota.code, "plan_required");
    }

    #[test]
    fn localizes_errors_in_all_languages_and_truncates_generic_detail() {
        let zh = LocaleBundle::with_system_locale(Some("zh"), None);
        let err = AppError::from_raw("adb not found in PATH");
        assert_eq!(err.code, "adb_missing");
        assert_eq!(
            err.localize(&zh),
            "请安装 Android platform-tools 或启动模拟器后重试。"
        );

        let de = LocaleBundle::with_system_locale(Some("de"), None);
        let invalid = invalid_value_error("invalid_mic", "studio");
        assert!(invalid.localize(&de).contains("studio"));

        let generic = AppError::from_raw(&format!("{}\nsecond line", "x".repeat(300)));
        assert_eq!(generic.code, "generic");
        assert_eq!(generic.detail.as_deref().unwrap().len(), 160);
    }

    #[test]
    fn maps_skydive_http_codes() {
        assert_eq!(AppError::from_skydive_http(401, "").code, "auth_expired");
        assert_eq!(
            AppError::from_skydive_http(403, "model_not_available").code,
            "access_denied_model"
        );
        let err = AppError::from_skydive_http(503, "");
        assert_eq!(err.code, "skydive_unavailable");
        assert_eq!(err.params.get("status").map(String::as_str), Some("503"));
    }
}

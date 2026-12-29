use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::adb::Adb;

pub const MAX_PACKAGE_NAME_LEN: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppTarget {
    Package(String),
    Camera { package: String },
}

/// Returns true for a dotted Android package name: two or more `.`-separated
/// segments, each starting with an ASCII letter followed by ASCII letters,
/// digits, or `_`, with a total length of at most [`MAX_PACKAGE_NAME_LEN`].
pub fn is_valid_package_name(pkg: &str) -> bool {
    if pkg.is_empty() || pkg.len() > MAX_PACKAGE_NAME_LEN {
        return false;
    }
    let mut segments = 0usize;
    for segment in pkg.split('.') {
        let bytes = segment.as_bytes();
        if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
            return false;
        }
        if !bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            return false;
        }
        segments += 1;
    }
    segments >= 2
}

fn validate_package_name(query: &str, pkg: &str) -> Result<()> {
    if !is_valid_package_name(pkg) {
        bail!(
            "invalid app name or package {query:?}: expected a known app alias or a dotted \
             Android package name such as com.example.app (letters, digits, '_' and '.', \
             each segment starting with a letter, at most {MAX_PACKAGE_NAME_LEN} bytes)"
        );
    }
    Ok(())
}

fn brand_key(brand: &str) -> &'static str {
    match brand.trim().to_ascii_lowercase().as_str() {
        "oppo" | "oneplus" | "realme" => "oppo",
        "xiaomi" | "redmi" | "poco" => "xiaomi",
        "vivo" | "iqoo" => "vivo",
        "huawei" | "honor" => "huawei",
        "samsung" => "samsung",
        _ => "generic",
    }
}

fn oem_candidates(brand: &str, table: &[(&str, &[&str])]) -> Vec<String> {
    let key = brand_key(brand);
    let mut out: Vec<String> = Vec::new();
    let preferred = table
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or(&[]);
    let generic = table
        .iter()
        .find(|(k, _)| *k == "generic")
        .map(|(_, v)| *v)
        .unwrap_or(&[]);
    for pkg in preferred.iter().chain(generic.iter()) {
        if !out.iter().any(|p| p == pkg) {
            out.push((*pkg).to_owned());
        }
    }
    out
}

const CALCULATOR_PACKAGES: &[(&str, &[&str])] = &[
    ("oppo", &["com.coloros.calculator"]),
    ("xiaomi", &["com.miui.calculator"]),
    ("vivo", &["com.vivo.calculator"]),
    ("huawei", &["com.huawei.calculator"]),
    ("samsung", &["com.sec.android.app.popupcalculator"]),
    (
        "generic",
        &[
            "com.google.android.calculator",
            "com.android.calculator2",
            "com.coloros.calculator",
            "com.miui.calculator",
            "com.sec.android.app.popupcalculator",
        ],
    ),
];

const FILES_PACKAGES: &[(&str, &[&str])] = &[
    ("oppo", &["com.coloros.filemanager"]),
    ("xiaomi", &["com.android.fileexplorer"]),
    ("vivo", &["com.vivo.filemanager"]),
    ("huawei", &["com.huawei.filemanager"]),
    ("samsung", &["com.sec.android.app.myfiles"]),
    (
        "generic",
        &[
            "com.google.android.documentsui",
            "com.android.fileexplorer",
            "com.coloros.filemanager",
        ],
    ),
];

const CLOCK_PACKAGES: &[(&str, &[&str])] = &[
    ("oppo", &["com.coloros.alarmclock"]),
    ("xiaomi", &["com.android.deskclock"]),
    ("vivo", &["com.vivo.deskclock"]),
    ("huawei", &["com.huawei.deskclock"]),
    ("samsung", &["com.sec.android.app.clockpackage"]),
    (
        "generic",
        &[
            "com.google.android.deskclock",
            "com.android.deskclock",
            "com.coloros.alarmclock",
        ],
    ),
];

const CALENDAR_PACKAGES: &[(&str, &[&str])] = &[
    ("oppo", &["com.coloros.calendar"]),
    ("xiaomi", &["com.miui.calendar"]),
    ("vivo", &["com.vivo.calendar"]),
    ("huawei", &["com.huawei.calendar"]),
    ("samsung", &["com.samsung.android.calendar"]),
    ("generic", &["com.google.android.calendar"]),
];

/// Resolves a known Chinese/English app alias into a launch target, or `None` when `query` is not an alias.
fn resolve_alias(query: &str, brand: &str) -> Option<AppTarget> {
    let lower = query.trim().to_ascii_lowercase();
    let pkg = match lower.as_str() {
        "微信" | "wechat" | "weixin" => "com.tencent.mm".to_owned(),
        "支付宝" | "alipay" => "com.eg.android.AlipayGphone".to_owned(),
        "qq" => "com.tencent.mobileqq".to_owned(),
        "抖音" | "douyin" | "tiktok" => "com.ss.android.ugc.aweme".to_owned(),
        "淘宝" | "taobao" => "com.taobao.taobao".to_owned(),
        "京东" | "jd" => "com.jingdong.app.mall".to_owned(),
        "拼多多" | "pinduoduo" => "com.xunmeng.pinduoduo".to_owned(),
        "美团" | "meituan" => "com.sankuai.meituan".to_owned(),
        "高德地图" | "高德" | "amap" => "com.autonavi.minimap".to_owned(),
        "百度地图" | "baidumap" => "com.baidu.BaiduMap".to_owned(),
        "b站" | "哔哩哔哩" | "bilibili" => "tv.danmaku.bili".to_owned(),
        "小红书" | "xiaohongshu" | "rednote" => "com.xingin.xhs".to_owned(),
        "微博" | "weibo" => "com.sina.weibo".to_owned(),
        "网易云音乐" | "netease" => "com.netease.cloudmusic".to_owned(),
        "qq音乐" => "com.tencent.qqmusic".to_owned(),
        "设置" | "settings" | "setting" => "com.android.settings".to_owned(),
        "浏览器" | "chrome" => "com.android.chrome".to_owned(),
        "文件" | "文件管理" | "files" | "filemanager" => {
            return Some(
                oem_candidates(brand, FILES_PACKAGES)
                    .into_iter()
                    .next()
                    .map(AppTarget::Package)
                    .unwrap_or_else(|| {
                        AppTarget::Package("com.google.android.documentsui".to_owned())
                    }),
            );
        }
        "电话" | "拨号" | "phone" | "dialer" => "com.android.dialer".to_owned(),
        "短信" | "信息" | "messages" => "com.google.android.apps.messaging".to_owned(),
        "日历" | "calendar" => {
            return Some(
                oem_candidates(brand, CALENDAR_PACKAGES)
                    .into_iter()
                    .next()
                    .map(AppTarget::Package)
                    .unwrap_or_else(|| {
                        AppTarget::Package("com.google.android.calendar".to_owned())
                    }),
            );
        }
        "时钟" | "闹钟" | "clock" | "alarm" => {
            return Some(
                oem_candidates(brand, CLOCK_PACKAGES)
                    .into_iter()
                    .next()
                    .map(AppTarget::Package)
                    .unwrap_or_else(|| {
                        AppTarget::Package("com.google.android.deskclock".to_owned())
                    }),
            );
        }
        "计算器" | "calculator" | "calc" => {
            return Some(
                oem_candidates(brand, CALCULATOR_PACKAGES)
                    .into_iter()
                    .next()
                    .map(AppTarget::Package)
                    .unwrap_or_else(|| AppTarget::Package("com.android.calculator2".to_owned())),
            );
        }
        "相机" | "拍照" | "camera" => {
            return Some(AppTarget::Camera {
                package: camera_package_for_brand(brand).to_owned(),
            });
        }
        _ => return None,
    };
    Some(AppTarget::Package(pkg))
}

/// Resolves common Chinese/English app aliases or raw package names into launch targets.
pub fn resolve_app(query: &str, brand: &str) -> AppTarget {
    resolve_alias(query, brand).unwrap_or_else(|| AppTarget::Package(query.trim().to_owned()))
}

/// Ordered package candidates for aliases whose OEM system apps use different package names.
/// Returns an empty vec for camera targets (handled by intent + brand fallback).
pub fn app_package_candidates(query: &str, brand: &str) -> Vec<String> {
    let lower = query.trim().to_ascii_lowercase();
    match lower.as_str() {
        "计算器" | "calculator" | "calc" => oem_candidates(brand, CALCULATOR_PACKAGES),
        "文件" | "文件管理" | "files" | "filemanager" => {
            oem_candidates(brand, FILES_PACKAGES)
        }
        "时钟" | "闹钟" | "clock" | "alarm" => oem_candidates(brand, CLOCK_PACKAGES),
        "日历" | "calendar" => oem_candidates(brand, CALENDAR_PACKAGES),
        _ => match resolve_app(query, brand) {
            AppTarget::Package(p) => vec![p],
            AppTarget::Camera { .. } => Vec::new(),
        },
    }
}

pub fn camera_package_for_brand(brand: &str) -> &'static str {
    match brand_key(brand) {
        "oppo" => "com.oplus.camera",
        "xiaomi" => "com.android.camera",
        "vivo" => "com.vivo.camera",
        "huawei" => "com.huawei.camera",
        "samsung" => "com.sec.android.app.camera",
        _ => "com.google.android.GoogleCamera",
    }
}

/// Reverse lookup from a package name to a human-friendly app label.
pub fn app_name_for_package(package: &str) -> Option<&'static str> {
    match package.trim() {
        "com.tencent.mm" => Some("微信 (WeChat)"),
        "com.eg.android.AlipayGphone" => Some("支付宝 (Alipay)"),
        "com.tencent.mobileqq" => Some("QQ"),
        "com.ss.android.ugc.aweme" => Some("抖音 (Douyin)"),
        "com.taobao.taobao" => Some("淘宝 (Taobao)"),
        "com.jingdong.app.mall" => Some("京东 (JD)"),
        "com.xunmeng.pinduoduo" => Some("拼多多 (Pinduoduo)"),
        "com.sankuai.meituan" => Some("美团 (Meituan)"),
        "com.sankuai.meituan.takeoutnew" => Some("美团外卖 (Meituan Waimai)"),
        "me.ele" => Some("饿了么 (Ele.me)"),
        "com.autonavi.minimap" => Some("高德地图 (Amap)"),
        "com.baidu.BaiduMap" => Some("百度地图 (Baidu Maps)"),
        "tv.danmaku.bili" => Some("哔哩哔哩 (Bilibili)"),
        "com.xingin.xhs" => Some("小红书 (RedNote)"),
        "com.sina.weibo" => Some("微博 (Weibo)"),
        "com.netease.cloudmusic" => Some("网易云音乐 (NetEase Cloud Music)"),
        "com.tencent.qqmusic" => Some("QQ音乐 (QQ Music)"),
        "com.alibaba.android.rimet" => Some("钉钉 (DingTalk)"),
        "com.tencent.wework" => Some("企业微信 (WeCom)"),
        "com.ss.android.lark" => Some("飞书 (Lark)"),
        "com.whatsapp" => Some("WhatsApp"),
        "org.telegram.messenger" => Some("Telegram"),
        "com.android.settings" => Some("设置 (Settings)"),
        "com.android.chrome" => Some("Chrome"),
        "com.android.dialer"
        | "com.google.android.dialer"
        | "com.android.incallui"
        | "com.android.server.telecom" => Some("电话 (Phone)"),
        "com.google.android.apps.messaging"
        | "com.android.mms"
        | "com.coloros.mms"
        | "com.oplus.mms"
        | "com.miui.smsextra" => Some("短信 (Messages)"),
        "com.google.android.calendar"
        | "com.coloros.calendar"
        | "com.miui.calendar"
        | "com.vivo.calendar"
        | "com.huawei.calendar"
        | "com.samsung.android.calendar" => Some("日历 (Calendar)"),
        "com.google.android.deskclock"
        | "com.android.deskclock"
        | "com.coloros.alarmclock"
        | "com.vivo.deskclock"
        | "com.huawei.deskclock"
        | "com.sec.android.app.clockpackage" => Some("时钟 (Clock)"),
        "com.google.android.calculator"
        | "com.android.calculator2"
        | "com.coloros.calculator"
        | "com.miui.calculator"
        | "com.vivo.calculator"
        | "com.huawei.calculator"
        | "com.sec.android.app.popupcalculator" => Some("计算器 (Calculator)"),
        "com.google.android.documentsui"
        | "com.coloros.filemanager"
        | "com.android.fileexplorer"
        | "com.vivo.filemanager"
        | "com.huawei.filemanager"
        | "com.sec.android.app.myfiles" => Some("文件 (Files)"),
        "com.oplus.camera"
        | "com.android.camera"
        | "com.vivo.camera"
        | "com.huawei.camera"
        | "com.sec.android.app.camera"
        | "com.google.android.GoogleCamera" => Some("相机 (Camera)"),
        "android" => Some("Android 系统 (Android System)"),
        "com.android.systemui" => Some("系统界面 (System UI)"),
        "com.android.vending" => Some("Google Play"),
        _ => None,
    }
}

pub fn build_launch_command(target: &AppTarget) -> String {
    match target {
        AppTarget::Package(pkg) => {
            format!("monkey -p {pkg} -c android.intent.category.LAUNCHER 1 2>&1")
        }
        AppTarget::Camera { package } => format!(
            "am start -a android.media.action.STILL_IMAGE_CAMERA >/dev/null 2>&1 || \
             monkey -p {package} -c android.intent.category.LAUNCHER 1 2>&1"
        ),
    }
}

fn is_monkey_failure(out: &str) -> bool {
    out.contains("No activities found")
        || out.contains("monkey aborted")
        || out.contains("Events injected: 0")
}

pub async fn launch_app(adb: &Adb, serial: &str, query: &str) -> Result<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        bail!("app name or package must not be empty");
    }
    if resolve_alias(trimmed, "").is_none() {
        validate_package_name(trimmed, trimmed)?;
    }
    let brand = adb
        .shell(serial, "getprop ro.product.brand")
        .await
        .unwrap_or_default();
    let brand = brand.trim();
    let candidates = app_package_candidates(trimmed, brand);
    if candidates.is_empty() {
        let target = resolve_app(trimmed, brand);
        if let AppTarget::Camera { package } = &target {
            validate_package_name(trimmed, package)?;
        }
        let cmd = build_launch_command(&target);
        let out = adb.shell(serial, &cmd).await?;
        if is_monkey_failure(&out) {
            bail!("could not launch '{trimmed}': {}", out.trim());
        }
        let label = match &target {
            AppTarget::Package(p) => p.clone(),
            AppTarget::Camera { package } => format!("camera ({package})"),
        };
        return Ok(format!("Launched {label} on {serial}"));
    }

    for pkg in &candidates {
        validate_package_name(trimmed, pkg)?;
    }
    let mut last_detail = String::new();
    for pkg in &candidates {
        let target = AppTarget::Package(pkg.clone());
        let cmd = build_launch_command(&target);
        match adb.shell(serial, &cmd).await {
            Ok(out) if !is_monkey_failure(&out) => {
                return Ok(format!("Launched {pkg} on {serial}"));
            }
            Ok(out) => {
                last_detail = out
                    .lines()
                    .find(|l| {
                        l.contains("No activities found")
                            || l.contains("monkey aborted")
                            || l.contains("Events injected:")
                    })
                    .unwrap_or(out.trim())
                    .to_owned();
            }
            Err(e) => {
                // `monkey` exits 252 (often with empty output) when the package is absent.
                let msg = format!("{e:#}");
                if let Some((_, tail)) = msg.split_once("): ") {
                    last_detail = if tail.trim().is_empty() {
                        "package not installed or launch failed".to_owned()
                    } else {
                        tail.trim().to_owned()
                    };
                } else {
                    last_detail = msg;
                }
            }
        }
    }
    bail!(
        "could not launch '{trimmed}' on {serial} (tried {}): {}. \
         If this app uses a different package on your ROM, run `skyphone open <package.name>`.",
        candidates.join(", "),
        if last_detail.is_empty() {
            "no launchable activity"
        } else {
            &last_detail
        }
    )
}

pub fn alias_summary() -> String {
    [
        ("微信/wechat", "com.tencent.mm"),
        ("支付宝/alipay", "com.eg.android.AlipayGphone"),
        ("相机/camera", "brand camera"),
        ("设置/settings", "com.android.settings"),
        ("计算器/calculator", "brand calculator"),
        ("文件/files", "brand file manager"),
        ("抖音/douyin", "com.ss.android.ugc.aweme"),
        ("淘宝/taobao", "com.taobao.taobao"),
        ("高德地图/amap", "com.autonavi.minimap"),
        ("bilibili", "tv.danmaku.bili"),
        ("小红书/rednote", "com.xingin.xhs"),
    ]
    .iter()
    .map(|(a, p)| format!("{a} -> {p}"))
    .collect::<Vec<_>>()
    .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_aliases_and_brand_cameras() {
        assert_eq!(
            resolve_app("微信", "OPPO"),
            AppTarget::Package("com.tencent.mm".to_owned())
        );
        assert_eq!(
            resolve_app("alipay", "Xiaomi"),
            AppTarget::Package("com.eg.android.AlipayGphone".to_owned())
        );
        assert_eq!(
            resolve_app("com.example.app", "Google"),
            AppTarget::Package("com.example.app".to_owned())
        );
        assert_eq!(
            resolve_app("相机", "OPPO"),
            AppTarget::Camera {
                package: "com.oplus.camera".to_owned()
            }
        );
        assert_eq!(
            resolve_app("camera", "samsung"),
            AppTarget::Camera {
                package: "com.sec.android.app.camera".to_owned()
            }
        );
        assert!(
            build_launch_command(&resolve_app("微信", "OPPO")).contains("monkey -p com.tencent.mm")
        );
    }

    #[test]
    fn oem_system_app_candidates_prefer_brand_then_fall_back() {
        assert_eq!(
            resolve_app("calculator", "OPPO"),
            AppTarget::Package("com.coloros.calculator".to_owned())
        );
        assert_eq!(
            resolve_app("计算器", "OnePlus"),
            AppTarget::Package("com.coloros.calculator".to_owned())
        );
        assert_eq!(
            resolve_app("calculator", "Xiaomi"),
            AppTarget::Package("com.miui.calculator".to_owned())
        );
        assert_eq!(
            resolve_app("calculator", "samsung"),
            AppTarget::Package("com.sec.android.app.popupcalculator".to_owned())
        );
        assert_eq!(
            resolve_app("文件", "OPPO"),
            AppTarget::Package("com.coloros.filemanager".to_owned())
        );
        assert_eq!(
            resolve_app("时钟", "OPPO"),
            AppTarget::Package("com.coloros.alarmclock".to_owned())
        );
        assert_eq!(
            resolve_app("日历", "OPPO"),
            AppTarget::Package("com.coloros.calendar".to_owned())
        );

        let cands = app_package_candidates("calculator", "OPPO");
        assert_eq!(cands[0], "com.coloros.calculator");
        assert!(cands.contains(&"com.android.calculator2".to_owned()));
        let mut dedup = cands.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), cands.len());
    }

    #[test]
    fn maps_known_packages_to_friendly_app_names() {
        assert_eq!(
            app_name_for_package("com.tencent.mm"),
            Some("微信 (WeChat)")
        );
        assert_eq!(
            app_name_for_package(" com.sankuai.meituan "),
            Some("美团 (Meituan)")
        );
        assert_eq!(
            app_name_for_package("com.coloros.calculator"),
            Some("计算器 (Calculator)")
        );
        assert_eq!(
            app_name_for_package("com.google.android.apps.messaging"),
            Some("短信 (Messages)")
        );
        assert_eq!(app_name_for_package("com.example.unknown"), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_app_falls_back_on_monkey_252_and_reports_clean_missing_error() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("attempts.log");
        let fake_adb = tmp.path().join("adb");
        let script = format!(
            r#"#!/bin/sh
if [ "$4" = "getprop ro.product.brand" ]; then
  echo "OPPO"
  exit 0
fi
echo "$4" >> "{log}"
case "$4" in
  *"com.coloros.calculator"*) echo "Events injected: 1"; exit 0 ;;
  *"com.miui.calculator"*) echo "Events injected: 1"; exit 0 ;;
  *"monkey -p com.nonexistent.app"*) exit 252 ;;
  *) exit 252 ;;
esac
"#,
            log = log.display()
        );
        std::fs::write(&fake_adb, script).unwrap();
        std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adb = Adb::new(fake_adb);

        let ok = launch_app(&adb, "usb-device-1", "calculator")
            .await
            .unwrap();
        assert!(ok.contains("com.coloros.calculator"), "{ok}");
        let attempts = std::fs::read_to_string(&log).unwrap();
        assert!(
            !attempts.contains("com.google.android.calculator"),
            "brand package should succeed on first attempt: {attempts}"
        );

        let err = launch_app(&adb, "usb-device-1", "com.nonexistent.app")
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("could not launch 'com.nonexistent.app'"),
            "{err}"
        );
        assert!(!err.contains("exit status: 252"), "{err}");
    }

    const ALL_ALIASES: &[&str] = &[
        "微信",
        "wechat",
        "weixin",
        "支付宝",
        "alipay",
        "qq",
        "抖音",
        "douyin",
        "tiktok",
        "淘宝",
        "taobao",
        "京东",
        "jd",
        "拼多多",
        "pinduoduo",
        "美团",
        "meituan",
        "高德地图",
        "高德",
        "amap",
        "百度地图",
        "baidumap",
        "b站",
        "哔哩哔哩",
        "bilibili",
        "小红书",
        "xiaohongshu",
        "rednote",
        "微博",
        "weibo",
        "网易云音乐",
        "netease",
        "qq音乐",
        "设置",
        "settings",
        "setting",
        "浏览器",
        "chrome",
        "文件",
        "文件管理",
        "files",
        "filemanager",
        "电话",
        "拨号",
        "phone",
        "dialer",
        "短信",
        "信息",
        "messages",
        "日历",
        "calendar",
        "时钟",
        "闹钟",
        "clock",
        "alarm",
        "计算器",
        "calculator",
        "calc",
        "相机",
        "拍照",
        "camera",
    ];

    #[test]
    fn validates_android_package_names_strictly() {
        let max_len_pkg = format!(
            "com.{}.app",
            "a".repeat(MAX_PACKAGE_NAME_LEN - "com..app".len())
        );
        assert_eq!(max_len_pkg.len(), MAX_PACKAGE_NAME_LEN);
        for valid in [
            "com.example.app",
            "com.example",
            "com.eg.android.AlipayGphone",
            "tv.danmaku.bili",
            "me.ele",
            "com.example.my_app2",
            "a.b",
            max_len_pkg.as_str(),
        ] {
            assert!(is_valid_package_name(valid), "should accept {valid:?}");
        }

        let overlong = format!("{max_len_pkg}x");
        for invalid in [
            "",
            "   ",
            "android",
            "settings",
            "com.example.app; bad",
            "com.example.app;bad",
            "com.example.app|bad",
            "com.example.app&&bad",
            "com.example.app$(bad)",
            "com.example.app`bad`",
            "com.example.app$HOME",
            "com.example.app>out",
            "com.example.app#comment",
            "com.example.app'bad'",
            "com.example.app\"bad\"",
            "com.example.app\\bad",
            "com.example.app bad",
            "com.example.app\tbad",
            "com.example.app\nbad",
            "com.example.app\rbad",
            "com.example.app/bad",
            "com..example",
            ".com.example",
            "com.example.",
            "com.1example",
            "com.-example",
            "com._example",
            "com.exam-ple",
            "com.example.应用",
            overlong.as_str(),
        ] {
            assert!(!is_valid_package_name(invalid), "should reject {invalid:?}");
        }
    }

    #[test]
    fn every_alias_resolves_to_valid_package_names_for_all_brands() {
        for brand in [
            "OPPO", "OnePlus", "realme", "Xiaomi", "Redmi", "POCO", "vivo", "iQOO", "HUAWEI",
            "Honor", "samsung", "Google", "",
        ] {
            for alias in ALL_ALIASES {
                assert!(
                    resolve_alias(alias, brand).is_some(),
                    "{alias} should be a known alias"
                );
                match resolve_app(alias, brand) {
                    AppTarget::Package(p) => assert!(is_valid_package_name(&p), "{alias} -> {p}"),
                    AppTarget::Camera { package } => {
                        assert!(is_valid_package_name(&package), "{alias} -> {package}")
                    }
                }
                for candidate in app_package_candidates(alias, brand) {
                    assert!(is_valid_package_name(&candidate), "{alias} -> {candidate}");
                }
            }
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_app_rejects_invalid_input_without_calling_adb() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("calls.log");
        let fake_adb = tmp.path().join("adb");
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\necho \"OPPO\"\nexit 0\n",
            log.display()
        );
        std::fs::write(&fake_adb, script).unwrap();
        std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adb = Adb::new(fake_adb);

        let overlong = format!("com.{}.app", "a".repeat(MAX_PACKAGE_NAME_LEN));
        for invalid in [
            "   ",
            "com.example.app; bad",
            "com.example.app | bad",
            "com.example.app $(bad)",
            "com.example.app\nbad",
            "com.example.app bad",
            "notapackage",
            "com..example",
            overlong.as_str(),
        ] {
            let err = launch_app(&adb, "usb-device-1", invalid)
                .await
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("must not be empty") || err.contains("invalid app name or package"),
                "unexpected error for {invalid:?}: {err}"
            );
            assert!(!err.contains('\n'), "error must stay single-line: {err:?}");
        }
        assert!(
            !log.exists(),
            "adb must not be invoked at all for invalid input: {:?}",
            std::fs::read_to_string(&log)
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_app_still_launches_aliases_and_valid_packages() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("calls.log");
        let fake_adb = tmp.path().join("adb");
        let script = format!(
            r#"#!/bin/sh
echo "$4" >> "{log}"
if [ "$4" = "getprop ro.product.brand" ]; then
  echo "OPPO"
  exit 0
fi
echo "Events injected: 1"
exit 0
"#,
            log = log.display()
        );
        std::fs::write(&fake_adb, script).unwrap();
        std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adb = Adb::new(fake_adb);

        for (query, expected) in [
            ("微信", "com.tencent.mm"),
            (" 支付宝 ", "com.eg.android.AlipayGphone"),
            ("camera", "camera (com.oplus.camera)"),
            ("settings", "com.android.settings"),
            ("calculator", "com.coloros.calculator"),
            ("com.example.my_app2", "com.example.my_app2"),
        ] {
            let msg = launch_app(&adb, "usb-device-1", query).await.unwrap();
            assert!(msg.contains(expected), "{query} -> {msg}");
        }
    }
}

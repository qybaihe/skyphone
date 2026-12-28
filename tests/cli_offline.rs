#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn cli(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_skyphone"));
    cmd.env_clear().env("HOME", home).current_dir(home);
    cmd
}

#[test]
fn pairing_code_stays_out_of_help_process_args_and_diagnostics() {
    let tmp = tempfile::tempdir().unwrap();
    let adb = tmp.path().join("模拟 adb");
    fs::write(
        &adb,
        r#"#!/bin/sh
[ "$#" = 2 ] && [ "$1" = pair ] && [ -z "$SKYPHONE_PAIR_CODE" ] || exit 9
read -r pin
[ "$pin" = 674321 ] || exit 8
case "$2" in
    *:1) echo "rejected $pin" >&2; exit 1 ;;
    *:2) echo "invalid $pin" ;;
    *:3) echo "Successfully paired $pin" ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&adb, fs::Permissions::from_mode(0o700)).unwrap();
    for (arg, status, expected) in [
        ("--help", 0, "SKYPHONE_PAIR_CODE"),
        ("127.0.0.1:1", 1, "rejected [redacted]"),
        ("127.0.0.1:2", 1, "invalid [redacted]"),
        ("127.0.0.1:3", 0, "Successfully paired [redacted]"),
    ] {
        let out = cli(tmp.path())
            .env("SKYPHONE_PAIR_CODE", "674321")
            .arg("--adb")
            .arg(&adb)
            .args(["pair", arg])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(status));
        assert!(!text.contains("674321"));
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn non_utf8_auth_path_reports_missing_login_without_panicking() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let tmp = tempfile::tempdir().unwrap();
    let out = cli(tmp.path())
        .arg("--auth-file")
        .arg(OsStr::from_bytes(b"missing-\xff"))
        .args(["login", "--status"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("missing-"));
}

#[test]
fn notifications_json_outputs_pure_json_without_logging_body() {
    let tmp = tempfile::tempdir().unwrap();
    let adb = tmp.path().join("adb");
    fs::write(
        &adb,
        r#"#!/bin/sh
if [ "$1" = "devices" ]; then
  printf 'List of devices attached\n<device-serial> device\n'
  exit 0
fi
if [ "$4" = "dumpsys notification --noredact" ]; then
  cat <<'EOF'
Current Notification Manager state:
  Notification List:
    NotificationRecord(0x01: pkg=com.tencent.mm user=UserHandle{0} id=5 tag=null key=0|com.tencent.mm|5|null|10005: Notification(channel=msg flags=0x10))
      when=1735000500000
      extras={
        android.title=String (测试群)
        android.text=String (明天上午十点开会)
      }
    NotificationRecord(0x02: pkg=android user=UserHandle{0} id=9 tag=null key=0|android|9|null|1000: Notification(channel=sys flags=0x02))
      when=1735000100000
      extras={
        android.title=String (系统常驻)
        android.text=String (后台运行中)
      }
EOF
  exit 0
fi
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&adb, fs::Permissions::from_mode(0o700)).unwrap();

    let out = cli(tmp.path())
        .arg("--adb")
        .arg(&adb)
        .args(["notifications", "--json", "--include-ongoing", "false"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    let items: serde_json::Value = serde_json::from_str(&stdout).expect("stdout must be pure JSON");
    let arr = items.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["package"], "com.tencent.mm");
    assert_eq!(arr[0]["app_name"], "微信 (WeChat)");
    assert_eq!(arr[0]["title"], "测试群");
    assert_eq!(arr[0]["text"], "明天上午十点开会");
    assert!(
        !stderr.contains("明天上午十点开会"),
        "stderr must not log body"
    );
}

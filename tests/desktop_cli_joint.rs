#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use axum::routing::post;
use axum::Router;
use serde_json::json;
use skyphone::adb::Adb;
use skyphone::scrcpy::{ScrcpyConfig, VideoCodec};
use skyphone::skydive::{
    run_local_preview, SessionObserver, SessionOptions, SessionPhase, SessionSummary,
    SessionTelemetry,
};
use tokio::sync::{oneshot, watch};

const JOINT_FAKE_ADB: &str = r#"#!/usr/bin/env python3
import fcntl, json, os, sys, time

state_dir = os.environ["FAKE_ADB_STATE_DIR"]
args = sys.argv[1:]
serial = None
if len(args) >= 2 and args[0] == "-s":
    serial = args[1]
    args = args[2:]

def log(line):
    with open(os.path.join(state_dir, "events.log"), "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        f.write(line + "\n")

def read_forwards():
    p = os.path.join(state_dir, "forwards.json")
    if os.path.exists(p):
        with open(p) as f:
            return json.load(f)
    return []

def write_forwards(items):
    with open(os.path.join(state_dir, "forwards.json"), "w") as f:
        json.dump(items, f)

if args == ["start-server"]:
    pass
elif args[:2] == ["devices", "-l"]:
    print("List of devices attached")
    print("emulator-busy\tdevice usb:1 product:sdk model:BusyEmu device:emu")
    print("emu-desktop\tdevice usb:2 product:sdk model:DesktopEmu device:emu")
    print("emu-cli\tdevice usb:3 product:sdk model:CliEmu device:emu")
elif args and args[0] == "shell" and "__BRAND__" in args[1]:
    print("__BRAND__\nGoogle\n__MODEL__\nEmu\n__ANDROID__\n16\n__SIZE__\nPhysical size: 1080x2400\n__DENSITY__\nPhysical density: 420")
elif args and args[0] == "shell" and "getprop ro.product.brand" in args[1]:
    print("Google")
elif args and args[0] == "shell" and "__POWER__" in args[1]:
    print("__POWER__\nmWakefulness=Awake\nDisplay Power: state=ON\n__LOCK__\nisKeyguardShowing=false")
elif args and args[0] == "shell" and "__STAYAWAKE__" in args[1]:
    print("__STAYAWAKE__\n0\n__TIMEOUT__\n60000")
elif args and args[0] == "shell" and "__SF__" in args[1]:
    print("__SF__\nDisplay 1 (HWC display 0): port=131\n__DISPLAY__\n    mBaseDisplayInfo=DisplayInfo{\"screen\", displayId 0, displayGroupId 0, real 1080 x 2400, state ON, app 1080 x 2400, density 420 (515.154 x 509.286) dpi, uniqueId \"local:1\"}")
elif args and args[0] == "shell" and "__K0__" in args[1]:
    print("__K0__\nGoogle\n__K1__\nEmu\n__K2__\n\n__K3__\n\n__K4__\n16.0\n__K5__\n\n__K6__\n\n__K7__\n\n__K8__")
elif args and args[0] == "get-state":
    print("device")
elif args and args[0] == "shell" and "dumpsys display" in args[1]:
    print('mBaseDisplayInfo=DisplayInfo{"screen", displayId 0}')
elif args and args[0] == "shell" and "wc -c" in args[1]:
    print("734514")
elif args and args[0] == "push":
    log(f"{serial} push")
elif args and args[0] == "forward" and args[1].startswith("tcp:"):
    with open(os.path.join(state_dir, "listener_port")) as f:
        port = f.read().strip()
    items = read_forwards()
    items.append([serial, f"tcp:{port}", args[2]])
    write_forwards(items)
    log(f"{serial} forward {port} {args[2]}")
    print(port)
elif args[:2] == ["forward", "--list"]:
    for s, local, remote in read_forwards():
        print(f"{s} {local} {remote}")
elif args[:2] == ["forward", "--remove"]:
    log(f"{serial} remove {args[2]}")
    items = [it for it in read_forwards() if not (it[0] == serial and it[1] == args[2])]
    write_forwards(items)
elif args and args[0] == "shell" and "pidof app_process" in args[1]:
    log(f"{serial} kill_remote")
elif args and args[0] == "shell" and "scid=" in args[1] and "app_process" in args[1]:
    log(f"{serial} start")
    time.sleep(60)
"#;

#[derive(Default)]
struct PreviewMetrics {
    ticks: usize,
    last_fps: f64,
    last_bitrate_kbps: u32,
    last_size: (u32, u32),
    last_frames: u64,
}

struct JointDesktopObserver {
    upgrade_slot: Mutex<Option<oneshot::Sender<()>>>,
    retry_slot: Mutex<Option<oneshot::Sender<()>>>,
    preview_enters: AtomicUsize,
    handshake_failures: AtomicUsize,
    telemetry: Mutex<PreviewMetrics>,
}

impl JointDesktopObserver {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            upgrade_slot: Mutex::new(None),
            retry_slot: Mutex::new(None),
            preview_enters: AtomicUsize::new(0),
            handshake_failures: AtomicUsize::new(0),
            telemetry: Mutex::new(PreviewMetrics::default()),
        })
    }
}

#[async_trait::async_trait]
impl SessionObserver for JointDesktopObserver {
    fn on_local_preview(&self) -> Option<oneshot::Receiver<()>> {
        self.preview_enters.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.upgrade_slot.lock().unwrap().replace(tx);
        Some(rx)
    }

    fn on_handshake_failed(
        &self,
        _error: &skyphone::skydive::handshake::SkydiveError,
    ) -> Option<oneshot::Receiver<()>> {
        self.handshake_failures.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.retry_slot.lock().unwrap().replace(tx);
        Some(rx)
    }

    fn on_phase(&self, _phase: SessionPhase) {}

    fn on_telemetry(&self, t: &SessionTelemetry) {
        let mut m = self.telemetry.lock().unwrap();
        m.ticks += 1;
        m.last_fps = t.fps;
        m.last_bitrate_kbps = t.bitrate_kbps;
        m.last_size = (t.width, t.height);
        m.last_frames = t.frames_received;
    }
}

struct JointHarness {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    run_dir: PathBuf,
    state_dir: PathBuf,
    auth_file: PathBuf,
    adb_path: PathBuf,
    scrcpy_server: PathBuf,
    base_url: String,
    forbidden_hits: Arc<AtomicUsize>,
    slow_hits: Arc<AtomicUsize>,
    frames_sent: Arc<AtomicU64>,
}

impl JointHarness {
    fn new() -> Option<Self> {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let run_dir = tmp.path().join("run");
        let state_dir = tmp.path().join("state");
        std::fs::create_dir_all(home.join(".skyphone/bin")).unwrap();
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::create_dir_all(&state_dir).unwrap();

        let src = std::env::var_os("SKYPHONE_SCRCPY_SERVER")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|h| Path::new(&h).join(".skyphone/bin/scrcpy-server-v5.1"))
            })?;
        let bytes = std::fs::read(&src).ok()?;
        if skyphone::scrcpy::sha256_hex(&bytes) != skyphone::scrcpy::SCRCPY_SERVER_SHA256 {
            return None;
        }
        let scrcpy_server = home.join(".skyphone/bin/scrcpy-server-v5.1");
        std::fs::write(&scrcpy_server, &bytes).unwrap();

        std::fs::write(
            state_dir.join("forwards.json"),
            json!([[
                "emulator-busy",
                "tcp:64441",
                "localabstract:scrcpy_4d06bdee"
            ]])
            .to_string(),
        )
        .unwrap();
        let adb_path = tmp.path().join("adb");
        std::fs::write(&adb_path, JOINT_FAKE_ADB).unwrap();
        std::fs::set_permissions(&adb_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let frames_sent = Arc::new(AtomicU64::new(0));
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        std_listener.set_nonblocking(true).unwrap();
        let scrcpy_port = std_listener.local_addr().unwrap().port();
        std::fs::write(state_dir.join("listener_port"), scrcpy_port.to_string()).unwrap();
        let fs = Arc::clone(&frames_sent);
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::from_std(std_listener).unwrap();
            while let Ok(((mut video, _), (mut ctrl, _))) = async {
                let v = listener.accept().await?;
                let c = listener.accept().await?;
                Ok::<_, std::io::Error>((v, c))
            }
            .await
            {
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 1024];
                    while let Ok(n) = ctrl.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                    }
                });
                let fs = Arc::clone(&fs);
                tokio::spawn(async move {
                    let mut hs = vec![0u8];
                    let mut name = [0u8; 64];
                    name[..8].copy_from_slice(b"JointEmu");
                    hs.extend_from_slice(&name);
                    hs.extend_from_slice(b"h264");
                    if video.write_all(&hs).await.is_err() {
                        return;
                    }
                    let mut meta = Vec::new();
                    meta.extend_from_slice(&((1u64 << 63) | 480).to_be_bytes());
                    meta.extend_from_slice(&1056u32.to_be_bytes());
                    let _ = video.write_all(&meta).await;
                    let cfg = b"\x00\x00\x00\x01\x67\x42\x00\x1f\x00\x00\x00\x01\x68\xce\x06";
                    let mut cfg_pkt = Vec::new();
                    cfg_pkt.extend_from_slice(&(1u64 << 62).to_be_bytes());
                    cfg_pkt.extend_from_slice(&(cfg.len() as u32).to_be_bytes());
                    cfg_pkt.extend_from_slice(cfg);
                    let _ = video.write_all(&cfg_pkt).await;
                    for i in 0..2400u64 {
                        let pts = 1000 + i * 50_000;
                        let flags = if i % 10 == 0 { (1u64 << 61) | pts } else { pts };
                        let mut nal = if i % 10 == 0 {
                            vec![0, 0, 0, 1, 0x65, 0x88, 0x84, 0x21]
                        } else {
                            vec![0, 0, 0, 1, 0x41, 0x9a, 0x22]
                        };
                        nal.resize(2048, 0x55);
                        let mut pkt = Vec::new();
                        pkt.extend_from_slice(&flags.to_be_bytes());
                        pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                        pkt.extend_from_slice(&nal);
                        if video.write_all(&pkt).await.is_err() {
                            break;
                        }
                        fs.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                });
            }
        });

        let forbidden_hits = Arc::new(AtomicUsize::new(0));
        let slow_hits = Arc::new(AtomicUsize::new(0));
        let fh = Arc::clone(&forbidden_hits);
        let sh = Arc::clone(&slow_hits);
        let app = Router::new()
            .route(
                "/forbidden",
                post(move || {
                    let fh = Arc::clone(&fh);
                    async move {
                        fh.fetch_add(1, Ordering::SeqCst);
                        (StatusCode::FORBIDDEN, "synthetic forbidden")
                    }
                }),
            )
            .route(
                "/slow",
                post(move || {
                    let sh = Arc::clone(&sh);
                    async move {
                        sh.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_secs(30)).await;
                        (StatusCode::INTERNAL_SERVER_ERROR, "slow timeout")
                    }
                }),
            );
        let sd_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        sd_listener.set_nonblocking(true).unwrap();
        let base_url = format!("http://{}", sd_listener.local_addr().unwrap());
        tokio::spawn(async move {
            let listener = tokio::net::TcpListener::from_std(sd_listener).unwrap();
            axum::serve(listener, app).await.unwrap();
        });

        let auth_file = tmp.path().join("auth.json");
        std::fs::write(
            &auth_file,
            json!({
                "access_token": "synthetic-token",
                "refresh_token": "synthetic-refresh",
                "account_id": "acct-synthetic",
                "expires_at": 4_102_444_800_i64,
                "plan_type": "promax"
            })
            .to_string(),
        )
        .unwrap();

        Some(Self {
            _tmp: tmp,
            home,
            run_dir,
            state_dir,
            auth_file,
            adb_path,
            scrcpy_server,
            base_url,
            forbidden_hits,
            slow_hits,
            frames_sent,
        })
    }

    fn cli_command(&self, sd_path: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_skyphone"));
        cmd.env_clear()
            .env("HOME", &self.home)
            .env("SKYPHONE_AUTH_FILE", &self.auth_file)
            .env("SKYPHONE_RUN_DIR", &self.run_dir)
            .env("SKYPHONE_ADB_OVERRIDE", &self.adb_path)
            .env("SKYPHONE_SCRCPY_SERVER", &self.scrcpy_server)
            .env("SKYPHONE_SD_URL", format!("{}{sd_path}", self.base_url))
            .env("FAKE_ADB_STATE_DIR", &self.state_dir)
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env("PATH", "/usr/bin:/bin")
            .env("RUST_LOG", "skyphone=info")
            .current_dir(&self.home);
        cmd
    }

    fn forwards(&self) -> Vec<Vec<String>> {
        serde_json::from_str(
            &std::fs::read_to_string(self.state_dir.join("forwards.json")).unwrap(),
        )
        .unwrap()
    }

    fn serials_with_forwards(&self) -> Vec<String> {
        let mut serials: Vec<String> = self.forwards().into_iter().map(|f| f[0].clone()).collect();
        serials.sort();
        serials.dedup();
        serials
    }
}

async fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    cond()
}

fn send_signal(pid: u32, sig: i32) {
    assert_eq!(unsafe { libc::kill(pid as i32, sig) }, 0);
}

struct PidGuard(Option<u32>);

impl Drop for PidGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            unsafe {
                libc::kill(pid as i32, libc::SIGKILL);
            }
        }
    }
}

#[tokio::test]
async fn desktop_preview_and_cli_signal_shutdown_isolate_devices_and_leave_no_residue() {
    let Some(h) = JointHarness::new() else {
        eprintln!("skipping joint regression: no cached scrcpy-server-v5.1");
        return;
    };
    std::env::set_var("FAKE_ADB_STATE_DIR", &h.state_dir);
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");

    let observer = JointDesktopObserver::new();
    let (stop_tx, stop_rx) = watch::channel(false);
    let scrcpy = ScrcpyConfig {
        max_long_edge: 1056,
        video_codec: VideoCodec::H264,
        phone_audio: false,
        phone_mic: false,
        ..ScrcpyConfig::default()
    };
    let mut opts = SessionOptions::for_device(
        Adb::new(h.adb_path.clone()),
        "emu-desktop",
        scrcpy,
        h.auth_file.clone(),
        format!("{}/forbidden", h.base_url),
    );
    opts.codec_fallback = false;
    opts.stop_rx = Some(stop_rx);
    opts.observer = Some(Arc::clone(&observer) as Arc<dyn SessionObserver>);
    let desktop_task = tokio::spawn(async move { run_local_preview(opts).await });

    assert!(
        wait_until(
            || h.serials_with_forwards()
                .contains(&"emu-desktop".to_owned()),
            Duration::from_secs(8)
        )
        .await,
        "desktop preview did not establish emu-desktop forward"
    );
    assert!(
        wait_until(
            || {
                let m = observer.telemetry.lock().unwrap();
                m.ticks >= 2 && m.last_frames > 0 && m.last_fps > 0.0
            },
            Duration::from_secs(5)
        )
        .await,
        "desktop preview telemetry did not report live fps and frames"
    );
    {
        let m = observer.telemetry.lock().unwrap();
        assert!(m.last_bitrate_kbps > 0);
        assert_eq!(m.last_size, (480, 1056));
    }
    assert_eq!(
        h.serials_with_forwards(),
        vec!["emu-desktop".to_owned(), "emulator-busy".to_owned()]
    );

    // 1. Concurrent CLI foreground session on emu-cli during handshake retry backoff + Ctrl+C.
    let before_forbidden = h.forbidden_hits.load(Ordering::SeqCst);
    let run_log = h.state_dir.join("joint-run.log");
    let log_file = std::fs::File::create(&run_log).unwrap();
    let mut run_cmd = tokio::process::Command::from(h.cli_command("/forbidden"));
    let mut run_child = run_cmd
        .args([
            "run",
            "-s",
            "emu-cli",
            "--text",
            "hold",
            "--reconnect-policy",
            "always",
            "--max-retries",
            "20",
            "--max-duration",
            "60",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file.try_clone().unwrap()))
        .stderr(Stdio::from(log_file))
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let run_pid = run_child.id().unwrap();
    let mut run_guard = PidGuard(Some(run_pid));

    assert!(
        wait_until(
            || h.forbidden_hits.load(Ordering::SeqCst) >= before_forbidden + 3,
            Duration::from_secs(10)
        )
        .await,
        "CLI run did not enter handshake retry backoff"
    );
    assert_eq!(
        h.serials_with_forwards(),
        vec![
            "emu-cli".to_owned(),
            "emu-desktop".to_owned(),
            "emulator-busy".to_owned()
        ]
    );
    let t0 = Instant::now();
    send_signal(run_pid, libc::SIGINT);
    let status = tokio::time::timeout(Duration::from_secs(4), run_child.wait())
        .await
        .expect("CLI run ignored Ctrl+C during handshake backoff")
        .unwrap();
    assert!(status.success());
    assert!(t0.elapsed() < Duration::from_secs(4));
    run_guard.0 = None;
    assert_eq!(
        h.serials_with_forwards(),
        vec!["emu-desktop".to_owned(), "emulator-busy".to_owned()],
        "Ctrl+C on emu-cli must not disturb desktop preview on emu-desktop"
    );

    // 2. CLI serve on emu-cli with active stalled handshake + queued task + SIGTERM.
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let serve_port = probe.local_addr().unwrap().port();
    drop(probe);
    let addr = format!("127.0.0.1:{serve_port}");
    let serve_log = h.state_dir.join("joint-serve.log");
    let serve_file = std::fs::File::create(&serve_log).unwrap();
    let mut serve_cmd = tokio::process::Command::from(h.cli_command("/slow"));
    let mut serve_child = serve_cmd
        .args([
            "serve",
            "-s",
            "emu-cli",
            "--addr",
            &addr,
            "--token",
            "joint-serve-test-token",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(serve_file.try_clone().unwrap()))
        .stderr(Stdio::from(serve_file))
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let serve_pid = serve_child.id().unwrap();
    let mut serve_guard = PidGuard(Some(serve_pid));

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(r) = client.get(format!("{base}/healthz")).send().await {
            if r.status().is_success() {
                break;
            }
        }
        assert!(Instant::now() < deadline, "serve did not become healthy");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let c1 = client.clone();
    let b1 = base.clone();
    let active = tokio::spawn(async move {
        c1.post(format!("{b1}/v1/tasks"))
            .bearer_auth("joint-serve-test-token")
            .json(&json!({"text":"hold","wait_ms":30000}))
            .send()
            .await
    });
    assert!(
        wait_until(
            || h.slow_hits.load(Ordering::SeqCst) >= 1,
            Duration::from_secs(10)
        )
        .await,
        "serve active task did not reach stalled handshake"
    );
    let c2 = client.clone();
    let b2 = base.clone();
    let queued = tokio::spawn(async move {
        c2.post(format!("{b2}/v1/tasks"))
            .bearer_auth("joint-serve-test-token")
            .json(&json!({"text":"queued","wait_ms":30000}))
            .send()
            .await
            .map(|r| r.status())
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    send_signal(serve_pid, libc::SIGTERM);
    let serve_status = tokio::time::timeout(Duration::from_secs(4), serve_child.wait())
        .await
        .expect("serve ignored SIGTERM during active + queued tasks")
        .unwrap();
    assert!(serve_status.success());
    serve_guard.0 = None;
    let _ = tokio::time::timeout(Duration::from_secs(2), active)
        .await
        .expect("active serve task must finish on SIGTERM");
    if let Ok(Ok(Ok(code))) = tokio::time::timeout(Duration::from_secs(2), queued).await {
        assert_eq!(code, reqwest::StatusCode::SERVICE_UNAVAILABLE);
    }
    assert_eq!(
        h.serials_with_forwards(),
        vec!["emu-desktop".to_owned(), "emulator-busy".to_owned()]
    );

    // 3. Repeated stop on already-stopped CLI device is a safe no-op.
    for _ in 0..2 {
        let out = h
            .cli_command("/forbidden")
            .args(["stop", "-s", "emu-cli"])
            .output()
            .unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            combined.contains("no background skyphone session"),
            "{combined}"
        );
    }
    assert_eq!(
        h.serials_with_forwards(),
        vec!["emu-desktop".to_owned(), "emulator-busy".to_owned()]
    );

    // 4. Upgrade desktop preview into remote session (403) -> preview-retry -> retry -> stop.
    let upgrade_tx = observer
        .upgrade_slot
        .lock()
        .unwrap()
        .take()
        .expect("upgrade sender registered by on_local_preview");
    upgrade_tx.send(()).unwrap();
    assert!(
        wait_until(
            || observer.handshake_failures.load(Ordering::SeqCst) >= 1,
            Duration::from_secs(8)
        )
        .await,
        "upgraded desktop session did not fall back to preview on 403"
    );
    let retry_tx = observer
        .retry_slot
        .lock()
        .unwrap()
        .take()
        .expect("retry sender registered by on_handshake_failed");
    retry_tx.send(()).unwrap();
    assert!(
        wait_until(
            || observer.handshake_failures.load(Ordering::SeqCst) >= 2,
            Duration::from_secs(8)
        )
        .await,
        "manual preview retry did not re-run handshake"
    );

    stop_tx.send_replace(true);
    let summary: SessionSummary = tokio::time::timeout(Duration::from_secs(4), desktop_task)
        .await
        .expect("desktop preview-retry did not stop cleanly")
        .unwrap()
        .unwrap();
    assert_eq!(summary.stop_reason, "stopped");
    assert!(summary.frames_received > 0);
    assert_eq!(
        h.serials_with_forwards(),
        vec!["emulator-busy".to_owned()],
        "all forwards except unrelated emulator-busy must be cleaned up"
    );
    assert!(
        h.forwards()
            == vec![vec![
                "emulator-busy".to_owned(),
                "tcp:64441".to_owned(),
                "localabstract:scrcpy_4d06bdee".to_owned()
            ]]
    );
    let events = std::fs::read_to_string(h.state_dir.join("events.log")).unwrap();
    assert!(events.contains("emu-desktop kill_remote"), "{events}");
    assert!(events.contains("emu-cli kill_remote"), "{events}");
    assert!(!events.contains("emulator-busy remove"), "{events}");
    assert!(h.frames_sent.load(Ordering::SeqCst) > 0);
}

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};
use webrtc::api::interceptor_registry::register_default_interceptors;
use webrtc::api::APIBuilder;
use webrtc::data_channel::RTCDataChannel;
use webrtc::interceptor::registry::Registry;
use webrtc::peer_connection::configuration::RTCConfiguration;

const FAKE_ADB: &str = r#"#!/usr/bin/env python3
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
    print("emu-target\tdevice usb:2 product:sdk model:TargetEmu device:emu")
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
    time.sleep(30)
"#;

const TEST_SERVE_TOKEN: &str = "serve-shutdown-test-token";

struct ServeHarness {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    state_dir: PathBuf,
    auth_file: PathBuf,
    adb: PathBuf,
    sd_base: String,
    slow_hits: Arc<AtomicUsize>,
    dc_opens: Arc<AtomicUsize>,
    dc_notify: Arc<Notify>,
}

impl ServeHarness {
    fn new() -> Option<Self> {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let state_dir = tmp.path().join("state");
        std::fs::create_dir_all(home.join(".skyphone/bin")).unwrap();
        std::fs::create_dir_all(&state_dir).unwrap();

        let mut candidates = Vec::new();
        if let Ok(p) = std::env::var("SKYPHONE_SCRCPY_SERVER") {
            candidates.push(PathBuf::from(p));
        }
        if let Ok(h) = std::env::var("HOME") {
            candidates.push(Path::new(&h).join(".skyphone/bin/scrcpy-server-v5.1"));
        }
        let mut seeded = false;
        for src in candidates {
            if let Ok(bytes) = std::fs::read(&src) {
                if skyphone::scrcpy::sha256_hex(&bytes) == skyphone::scrcpy::SCRCPY_SERVER_SHA256 {
                    std::fs::write(home.join(".skyphone/bin/scrcpy-server-v5.1"), bytes).unwrap();
                    seeded = true;
                    break;
                }
            }
        }
        if !seeded {
            eprintln!("skipping serve shutdown regression: no cached scrcpy-server-v5.1");
            return None;
        }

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
        let adb = tmp.path().join("adb");
        std::fs::write(&adb, FAKE_ADB).unwrap();
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();

        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        std_listener.set_nonblocking(true).unwrap();
        let scrcpy_port = std_listener.local_addr().unwrap().port();
        std::fs::write(state_dir.join("listener_port"), scrcpy_port.to_string()).unwrap();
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
                tokio::spawn(async move {
                    let mut hs = vec![0u8];
                    let mut name = [0u8; 64];
                    name[..8].copy_from_slice(b"FakeSrv ");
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
                    for i in 0..1200u64 {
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
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                });
            }
        });

        let slow_hits = Arc::new(AtomicUsize::new(0));
        let dc_opens = Arc::new(AtomicUsize::new(0));
        let dc_notify = Arc::new(Notify::new());
        let sh = Arc::clone(&slow_hits);
        let app = Router::new()
            .route(
                "/forbidden",
                post(|| async { (StatusCode::FORBIDDEN, "synthetic forbidden") }),
            )
            .route(
                "/slow",
                post(move || {
                    let sh = Arc::clone(&sh);
                    async move {
                        sh.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_secs(30)).await;
                        (StatusCode::INTERNAL_SERVER_ERROR, "slow")
                    }
                }),
            )
            .route(
                "/webrtc",
                post({
                    let dc_opens = Arc::clone(&dc_opens);
                    let dc_notify = Arc::clone(&dc_notify);
                    move |Json(body): Json<Value>| {
                        let dc_opens = Arc::clone(&dc_opens);
                        let dc_notify = Arc::clone(&dc_notify);
                        async move {
                            let offer = body["transport"]["sdp"].as_str().unwrap().to_owned();
                            match hold_webrtc_session(offer, dc_opens, dc_notify).await {
                                Ok(sdp) => (
                                    StatusCode::CREATED,
                                    Json(json!({"session":{"id":"srv-hold"},"transport":{"sdp":sdp}})),
                                ),
                                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"err":e}))),
                            }
                        }
                    }
                }),
            );
        let sd_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        sd_listener.set_nonblocking(true).unwrap();
        let sd_base = format!("http://{}", sd_listener.local_addr().unwrap());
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
            state_dir,
            auth_file,
            adb,
            sd_base,
            slow_hits,
            dc_opens,
            dc_notify,
        })
    }

    fn spawn_serve(&self, sd_path: &str) -> (tokio::process::Child, u32, String, PathBuf) {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let addr = format!("127.0.0.1:{port}");
        let log_path = self.state_dir.join(format!("serve-{port}.log"));
        let log_file = std::fs::File::create(&log_path).unwrap();
        let err_file = log_file.try_clone().unwrap();

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_skyphone"));
        cmd.env_clear()
            .env("HOME", &self.home)
            .env("CODEX_HOME", self.home.join(".codex"))
            .env("CLAUDE_CONFIG_DIR", self.home.join(".claude"))
            .env("SKYPHONE_AUTH_FILE", &self.auth_file)
            .env("SKYPHONE_RUN_DIR", self.home.join("run"))
            .env("SKYPHONE_ADB_OVERRIDE", &self.adb)
            .env("SKYPHONE_SD_URL", format!("{}{sd_path}", self.sd_base))
            .env("FAKE_ADB_STATE_DIR", &self.state_dir)
            .env("PATH", "/usr/bin:/bin")
            .env("RUST_LOG", "skyphone=info")
            .current_dir(&self.home)
            .args([
                "serve",
                "-s",
                "emu-target",
                "--addr",
                &addr,
                "--token",
                TEST_SERVE_TOKEN,
            ]);
        let child = tokio::process::Command::from(cmd)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(err_file))
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        (child, pid, format!("http://{addr}"), log_path)
    }

    fn forwards(&self) -> Vec<Vec<String>> {
        serde_json::from_str(
            &std::fs::read_to_string(self.state_dir.join("forwards.json")).unwrap(),
        )
        .unwrap()
    }

    fn assert_only_busy_forward_remains(&self) {
        assert_eq!(
            self.forwards(),
            vec![vec![
                "emulator-busy".to_owned(),
                "tcp:64441".to_owned(),
                "localabstract:scrcpy_4d06bdee".to_owned()
            ]]
        );
    }
}

async fn hold_webrtc_session(
    offer_sdp: String,
    dc_opens: Arc<AtomicUsize>,
    dc_notify: Arc<Notify>,
) -> Result<String, String> {
    let mut m = skyphone::media::webrtc::configure_media_engine().map_err(|e| e.to_string())?;
    let mut reg = Registry::new();
    reg = register_default_interceptors(reg, &mut m).map_err(|e| e.to_string())?;
    let api = APIBuilder::new()
        .with_media_engine(m)
        .with_interceptor_registry(reg)
        .build();
    let pc = Arc::new(
        api.new_peer_connection(RTCConfiguration::default())
            .await
            .map_err(|e| e.to_string())?,
    );
    let (dc_tx, mut dc_rx) = mpsc::unbounded_channel::<Arc<RTCDataChannel>>();
    pc.on_data_channel(Box::new(move |dc| {
        let dc_tx = dc_tx.clone();
        Box::pin(async move {
            let _ = dc_tx.send(dc);
        })
    }));
    pc.on_track(Box::new(move |track, _, _| {
        tokio::spawn(async move {
            let mut buf = vec![0u8; 1500];
            while track.read(&mut buf).await.is_ok() {}
        });
        Box::pin(async move {})
    }));
    pc.set_remote_description(
        webrtc::peer_connection::sdp::session_description::RTCSessionDescription::offer(offer_sdp)
            .map_err(|e| e.to_string())?,
    )
    .await
    .map_err(|e| e.to_string())?;
    let answer = pc.create_answer(None).await.map_err(|e| e.to_string())?;
    let mut gather = pc.gathering_complete_promise().await;
    pc.set_local_description(answer)
        .await
        .map_err(|e| e.to_string())?;
    let _ = tokio::time::timeout(Duration::from_secs(3), gather.recv()).await;
    let sdp = pc.local_description().await.unwrap().sdp;

    tokio::spawn(async move {
        let Some(dc) = dc_rx.recv().await else { return };
        let (open_tx, mut open_rx) = mpsc::unbounded_channel::<()>();
        dc.on_open(Box::new(move || {
            let open_tx = open_tx.clone();
            Box::pin(async move {
                let _ = open_tx.send(());
            })
        }));
        dc.on_message(Box::new(move |_| Box::pin(async move {})));
        if open_rx.recv().await.is_none() {
            return;
        }
        let _ = dc
            .send_text(json!({"type":"session.created","session":{"id":"srv-hold"}}).to_string())
            .await;
        dc_opens.fetch_add(1, Ordering::SeqCst);
        dc_notify.notify_waiters();
    });
    Ok(sdp)
}

async fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    cond()
}

fn probe_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn authed_client() -> reqwest::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        format!("Bearer {TEST_SERVE_TOKEN}").parse().unwrap(),
    );
    reqwest::Client::builder()
        .no_proxy()
        .default_headers(headers)
        .build()
        .unwrap()
}

async fn wait_healthz(client: &reqwest::Client, base: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let url = format!("{base}/healthz");
    while Instant::now() < deadline {
        if let Ok(resp) = client.get(&url).send().await {
            if resp.status().is_success() {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("serve did not become healthy at {url}");
}

async fn wait_dc_opens(h: &ServeHarness, want: usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let notified = h.dc_notify.notified();
        if h.dc_opens.load(Ordering::SeqCst) >= want {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "DataChannel did not reach {want} opens"
        );
        let _ = tokio::time::timeout(Duration::from_millis(100), notified).await;
    }
}

fn send_signal(pid: u32, sig: i32) {
    let rc = unsafe { libc::kill(pid as i32, sig) };
    assert_eq!(rc, 0, "kill({pid}, {sig}) failed");
}

async fn wait_exit_ok(child: &mut tokio::process::Child, timeout: Duration, log_path: &Path) {
    let status = tokio::time::timeout(timeout, child.wait())
        .await
        .unwrap_or_else(|_| {
            let log = std::fs::read_to_string(log_path).unwrap_or_default();
            panic!("serve did not exit within {timeout:?} after signal:\n{log}")
        })
        .unwrap();
    let log = std::fs::read_to_string(log_path).unwrap_or_default();
    assert!(status.success(), "serve exited with {status}:\n{log}");
}

#[tokio::test]
async fn serve_idle_after_task_exits_cleanly_on_sigterm_and_ctrl_c() {
    let Some(h) = ServeHarness::new() else { return };
    let client = authed_client();

    for sig in [libc::SIGTERM, libc::SIGINT] {
        let (mut child, pid, base, log_path) = h.spawn_serve("/forbidden");
        wait_healthz(&probe_client(), &base).await;

        if sig == libc::SIGTERM {
            let unauth = probe_client()
                .get(format!("{base}/v1/sessions"))
                .send()
                .await
                .unwrap();
            assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

            let bad_host = client
                .get(format!("{base}/v1/sessions"))
                .header(reqwest::header::HOST, "evil.example:8787")
                .send()
                .await
                .unwrap();
            assert_eq!(bad_host.status(), reqwest::StatusCode::FORBIDDEN);

            let bad_origin = client
                .post(format!("{base}/stop"))
                .header(reqwest::header::ORIGIN, "https://evil.example")
                .json(&json!({}))
                .send()
                .await
                .unwrap();
            assert_eq!(bad_origin.status(), reqwest::StatusCode::FORBIDDEN);
        }

        // Complete one task so `run_session` has installed tokio signal handlers, then go idle.
        let resp = client
            .post(format!("{base}/v1/tasks"))
            .json(&json!({"text":"ping","wait_ms":5000}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        h.assert_only_busy_forward_remains();
        assert!(unsafe { libc::kill(pid as i32, 0) == 0 });

        send_signal(pid, sig);
        wait_exit_ok(&mut child, Duration::from_secs(3), &log_path).await;
        h.assert_only_busy_forward_remains();
    }
}

#[tokio::test]
async fn serve_sigterm_during_stalled_task_cancels_and_cleans_up() {
    let Some(h) = ServeHarness::new() else { return };
    let client = authed_client();
    let (mut child, pid, base, log_path) = h.spawn_serve("/slow");
    wait_healthz(&probe_client(), &base).await;

    let task_client = client.clone();
    let task_base = base.clone();
    let task = tokio::spawn(async move {
        task_client
            .post(format!("{task_base}/v1/tasks"))
            .json(&json!({"text":"hold","wait_ms":30000}))
            .send()
            .await
    });

    assert!(
        wait_until(
            || h.slow_hits.load(Ordering::SeqCst) >= 1,
            Duration::from_secs(10)
        )
        .await
    );
    assert!(
        h.forwards().iter().any(|f| f[0] == "emu-target"),
        "active task must own an emu-target forward"
    );

    let started = Instant::now();
    send_signal(pid, libc::SIGTERM);
    wait_exit_ok(&mut child, Duration::from_secs(4), &log_path).await;
    assert!(started.elapsed() < Duration::from_secs(4));
    let _ = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("in-flight task request should finish promptly on server shutdown");
    h.assert_only_busy_forward_remains();
    let events = std::fs::read_to_string(h.state_dir.join("events.log")).unwrap();
    assert!(events.contains("emu-target remove tcp:"), "{events}");
    assert!(!events.contains("emulator-busy remove"), "{events}");
}

#[tokio::test]
async fn serve_http_stop_and_ctrl_c_during_established_webrtc_session() {
    let Some(h) = ServeHarness::new() else { return };
    let client = authed_client();
    let (mut child, pid, base, log_path) = h.spawn_serve("/webrtc");
    wait_healthz(&probe_client(), &base).await;

    // 1. HTTP /stop cancels only the target session and keeps `serve` running.
    let c1 = client.clone();
    let b1 = base.clone();
    let task1 = tokio::spawn(async move {
        c1.post(format!("{b1}/v1/tasks"))
            .json(&json!({"text":"first","wait_ms":30000}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });
    wait_dc_opens(&h, 1).await;
    let stop1 = client
        .post(format!("{base}/stop"))
        .json(&json!({"serial":"emu-target"}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(stop1["stopped"], 1);
    let body1 = tokio::time::timeout(Duration::from_secs(4), task1)
        .await
        .expect("HTTP /stop must finish active WebRTC task promptly")
        .unwrap();
    assert_eq!(body1["summary"]["stop_reason"], "stopped", "{body1}");
    let stop_again = client
        .post(format!("{base}/stop"))
        .json(&json!({"serial":"emu-target"}))
        .send()
        .await
        .unwrap();
    assert!(stop_again.status().is_success());
    assert!(client
        .get(format!("{base}/healthz"))
        .send()
        .await
        .unwrap()
        .status()
        .is_success());
    h.assert_only_busy_forward_remains();

    // 2. Ctrl+C during a second established session cancels it and any queued same-device task.
    let c2 = client.clone();
    let b2 = base.clone();
    let task2 = tokio::spawn(async move {
        c2.post(format!("{b2}/v1/tasks"))
            .json(&json!({"text":"second","wait_ms":30000}))
            .send()
            .await
            .map(|r| (r.status(), r.text()))
    });
    wait_dc_opens(&h, 2).await;
    let c3 = client.clone();
    let b3 = base.clone();
    let queued = tokio::spawn(async move {
        c3.post(format!("{b3}/v1/tasks"))
            .json(&json!({"text":"queued","wait_ms":30000}))
            .send()
            .await
            .map(|r| r.status())
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    send_signal(pid, libc::SIGINT);
    wait_exit_ok(&mut child, Duration::from_secs(4), &log_path).await;
    let res2 = tokio::time::timeout(Duration::from_secs(2), task2)
        .await
        .expect("active task must finish on Ctrl+C")
        .unwrap();
    if let Ok((status, text_fut)) = res2 {
        assert!(status.is_success(), "active task status {status}");
        let body: Value = serde_json::from_str(&text_fut.await.unwrap()).unwrap();
        let reason = body["summary"]["stop_reason"].as_str().unwrap_or_default();
        assert!(
            matches!(reason, "stopped" | "sigint"),
            "unexpected stop_reason on Ctrl+C: {body}"
        );
    }
    if let Ok(Ok(Ok(status))) = tokio::time::timeout(Duration::from_secs(2), queued).await {
        assert_eq!(status, reqwest::StatusCode::SERVICE_UNAVAILABLE);
    }
    h.assert_only_busy_forward_remains();
    let events = std::fs::read_to_string(h.state_dir.join("events.log")).unwrap();
    assert!(!events.contains("emulator-busy remove"), "{events}");
}

async fn get_sessions(client: &reqwest::Client, base: &str) -> Vec<Value> {
    client
        .get(format!("{base}/v1/sessions"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap()["sessions"]
        .as_array()
        .unwrap()
        .clone()
}

async fn post_stop(client: &reqwest::Client, base: &str, body: Value) -> u64 {
    client
        .post(format!("{base}/stop"))
        .json(&body)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap()["stopped"]
        .as_u64()
        .unwrap()
}

#[tokio::test]
async fn serve_sessions_lists_only_running_tasks_and_stop_ignores_finished_ones() {
    let Some(h) = ServeHarness::new() else { return };
    let client = authed_client();

    // 1. Live WebRTC task appears as running; after /stop it is evicted and never re-counted.
    let (mut child, pid, base, log_path) = h.spawn_serve("/webrtc");
    wait_healthz(&probe_client(), &base).await;
    assert!(get_sessions(&client, &base).await.is_empty());
    assert_eq!(post_stop(&client, &base, json!({})).await, 0);

    let c1 = client.clone();
    let b1 = base.clone();
    let task = tokio::spawn(async move {
        let resp = c1
            .post(format!("{b1}/v1/tasks"))
            .json(&json!({"text":"hold","wait_ms":30000}))
            .send()
            .await
            .unwrap();
        (resp.status(), resp.json::<Value>().await.unwrap())
    });
    wait_dc_opens(&h, 1).await;
    let live = get_sessions(&client, &base).await;
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0]["serial"], "emu-target");
    assert_eq!(live[0]["running"], true);

    assert_eq!(
        post_stop(&client, &base, json!({"serial":"emu-target"})).await,
        1
    );
    let (status, body) = tokio::time::timeout(Duration::from_secs(4), task)
        .await
        .expect("stopped task must finish promptly")
        .unwrap();
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(body["summary"]["stop_reason"], "stopped", "{body}");
    assert_eq!(body["timed_out"], false, "{body}");

    assert!(
        get_sessions(&client, &base).await.is_empty(),
        "finished session must be evicted from /v1/sessions"
    );
    assert_eq!(
        post_stop(&client, &base, json!({"serial":"emu-target"})).await,
        0,
        "finished session must not be counted as stopped"
    );
    assert_eq!(post_stop(&client, &base, json!({})).await, 0);
    h.assert_only_busy_forward_remains();

    send_signal(pid, libc::SIGTERM);
    wait_exit_ok(&mut child, Duration::from_secs(3), &log_path).await;

    // 2. Repeated failing tasks never accumulate registry entries and surface their error.
    let (mut child, pid, base, log_path) = h.spawn_serve("/forbidden");
    wait_healthz(&probe_client(), &base).await;
    for _ in 0..3 {
        let resp = client
            .post(format!("{base}/v1/tasks"))
            .json(&json!({"text":"ping","wait_ms":5000}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let body: Value = resp.json().await.unwrap();
        assert!(body["summary"].is_null(), "{body}");
        assert_eq!(body["timed_out"], false, "{body}");
        assert!(body["error"].is_string(), "{body}");
        assert!(get_sessions(&client, &base).await.is_empty());
    }
    assert_eq!(post_stop(&client, &base, json!({})).await, 0);
    h.assert_only_busy_forward_remains();

    send_signal(pid, libc::SIGTERM);
    wait_exit_ok(&mut child, Duration::from_secs(3), &log_path).await;
}

#[tokio::test]
async fn serve_wait_ms_timeout_returns_504_and_cleans_up_session() {
    let Some(h) = ServeHarness::new() else { return };
    let client = authed_client();
    let (mut child, pid, base, log_path) = h.spawn_serve("/slow");
    wait_healthz(&probe_client(), &base).await;

    let started = Instant::now();
    let resp = client
        .post(format!("{base}/v1/tasks"))
        .json(&json!({"text":"stall","wait_ms":1000}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        reqwest::StatusCode::GATEWAY_TIMEOUT,
        "timeout must be distinguishable from success"
    );
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["serial"], "emu-target", "{body}");
    assert_eq!(body["timed_out"], true, "{body}");
    assert!(body["error"].is_string(), "{body}");
    if !body["summary"].is_null() {
        assert_eq!(body["summary"]["stop_reason"], "timeout", "{body}");
    }
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "timeout + teardown must be bounded, took {:?}",
        started.elapsed()
    );

    assert!(
        get_sessions(&client, &base).await.is_empty(),
        "timed-out session must be evicted from /v1/sessions"
    );
    assert_eq!(post_stop(&client, &base, json!({})).await, 0);
    h.assert_only_busy_forward_remains();

    send_signal(pid, libc::SIGTERM);
    wait_exit_ok(&mut child, Duration::from_secs(3), &log_path).await;
}

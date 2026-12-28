//! Apple Mobile Device Service discovery and a private, per-session CoreDevice worker.
//! No listener, no HTTP endpoint and no phone screenshots on disk.
use std::{collections::VecDeque, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use anyhow::{bail, ensure, Context, Result};
use bytes::Bytes;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    process::{Child, ChildStdin, Command},
    sync::{oneshot, watch, Mutex},
    time::timeout,
};

use super::usb_protocol::{read_packet, TAG_ERR, TAG_FRAME, TAG_OK, TAG_STREAM_ERR};
use super::{IosDevice, IosScreenGeometry, IosTransport};

const LIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>MessageType</key><string>ListDevices</string>
<key>ProgName</key><string>skyphone</string>
<key>ClientVersionString</key><string>skyphone</string>
<key>kLibUSBMuxVersion</key><integer>3</integer>
</dict></plist>"#;

fn command_timeout(request: &Value) -> Duration {
    // Each shifted key requires four HID round trips plus the key dwell.
    // Reserve another 500 ms per key, bounded by the worker's command limit.
    let keys = if request[0] == "text" {
        request[1]
            .as_str()
            .map_or(0, |text| text.chars().take(200).count())
    } else {
        0
    };
    Duration::from_secs(18) + Duration::from_millis(500 * keys as u64)
}

pub async fn discover() -> Result<Vec<IosDevice>> {
    timeout(Duration::from_secs(2), async {
        let mut socket = TcpStream::connect(("127.0.0.1", 27015)).await?;
        // usbmux plist framing: byte count, version, message kind, request tag.
        for field in [16 + LIST.len() as u32, 1, 8, 1] {
            socket.write_u32_le(field).await?;
        }
        socket.write_all(LIST).await?;
        let len = socket.read_u32_le().await?;
        ensure!((16..=1_048_576).contains(&len), "Invalid usbmux reply size");
        for expected in [1, 8, 1] {
            ensure!(socket.read_u32_le().await? == expected, "Bad usbmux header");
        }
        let mut body = vec![0; len as usize - 16];
        socket.read_exact(&mut body).await?;
        parse_list(std::str::from_utf8(&body)?)
    })
    .await?
}

fn parse_list(xml: &str) -> Result<Vec<IosDevice>> {
    // Apple's XML plist has a public DOCTYPE. Parse only the plist, never external entities.
    let start = xml.find("<plist").context("Missing usbmux plist")?;
    let doc = roxmltree::Document::parse(&xml[start..])?;
    fn field<'a, 'b>(node: roxmltree::Node<'a, 'b>, name: &str) -> Option<roxmltree::Node<'a, 'b>> {
        node.children()
            .find(|n| n.has_tag_name("key") && n.text() == Some(name))?
            .next_sibling_element()
    }
    let root = doc
        .root_element()
        .first_element_child()
        .context("Empty plist")?;
    let devices = field(root, "DeviceList").context("No DeviceList")?;
    let mut result = Vec::new();
    for entry in devices.children().filter(|n| n.has_tag_name("dict")) {
        let Some(props) = field(entry, "Properties") else {
            continue;
        };
        let value = |key| field(props, key).and_then(|n| n.text()).unwrap_or("");
        let id = value("SerialNumber");
        if value("ConnectionType") != "USB"
            || !(8..=64).contains(&id.len())
            || !id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
            || result.iter().any(|d: &IosDevice| d.udid == id)
        {
            continue;
        }
        // Actual dimensions are measured from the first live frame, never inferred from the UDID.
        result.push(IosDevice {
            udid: id.to_owned(),
            name: format!("iPhone · {}", &id[id.len() - 4..]),
            model: "iPhone".into(),
            connection: "USB".into(),
            ios_version: String::new(),
            is_simulator: false,
            pairing_state: None,
            width: 0,
            height: 0,
            scale: 1.0,
        });
    }
    Ok(result)
}

const WORKER: &str = include_str!("windows_usb.py");

type PendingReply = oneshot::Sender<Result<Vec<u8>>>;

pub struct UsbFrameReceiver {
    frame_rx: watch::Receiver<Option<(u64, Bytes)>>,
    error_rx: watch::Receiver<Option<String>>,
    last_seq: u64,
}

impl UsbFrameReceiver {
    pub async fn next_frame(&mut self) -> Result<Bytes> {
        loop {
            if let Some((seq, bytes)) = self.frame_rx.borrow_and_update().as_ref() {
                if *seq > self.last_seq {
                    self.last_seq = *seq;
                    return Ok(bytes.clone());
                }
            }
            if let Some(err) = self.error_rx.borrow().as_ref() {
                bail!("{err}");
            }
            tokio::select! {
                res = self.frame_rx.changed() => {
                    if res.is_err() {
                        if let Some(err) = self.error_rx.borrow().as_ref() {
                            bail!("{err}");
                        }
                        bail!("iPhone USB: worker disconnected");
                    }
                }
                res = self.error_rx.changed() => {
                    if let Some(err) = self.error_rx.borrow().as_ref() {
                        bail!("{err}");
                    }
                    if res.is_err() {
                        bail!("iPhone USB: worker disconnected");
                    }
                }
            }
        }
    }
}

pub struct UsbTransport {
    child: Mutex<Option<Child>>,
    // Taking stdin out while a command is in flight ensures a cancelled or timed-out
    // command closes this session rather than desynchronizing subsequent replies,
    // while unsolicited pushed video frames keep flowing concurrently on stdout.
    stdin: Mutex<Option<ChildStdin>>,
    pending: Arc<Mutex<VecDeque<PendingReply>>>,
    frame_tx: watch::Sender<Option<(u64, Bytes)>>,
    error_tx: watch::Sender<Option<String>>,
    reader_task: tokio::task::JoinHandle<()>,
    geometry: IosScreenGeometry,
}

impl Drop for UsbTransport {
    fn drop(&mut self) {
        // EOF interrupts the active command. Give it a chance to release keys
        // and contacts before the kill_on_drop fallback terminates the worker.
        self.stdin.get_mut().take();
        self.reader_task.abort();
        if let (Some(mut child), Ok(rt)) = (
            self.child.get_mut().take(),
            tokio::runtime::Handle::try_current(),
        ) {
            rt.spawn(async move {
                let _ = timeout(Duration::from_secs(2), child.wait()).await;
            });
        }
    }
}

async fn fail_pending(pending: &Mutex<VecDeque<PendingReply>>, msg: &str) {
    let mut q = pending.lock().await;
    while let Some(tx) = q.pop_front() {
        let _ = tx.send(Err(anyhow::anyhow!("{msg}")));
    }
}

impl UsbTransport {
    pub async fn connect(udid: &str, max_edge: u32) -> Result<Arc<Self>> {
        let python = match std::env::var_os("SKYPHONE_IOS_PYTHON") {
            Some(p) => PathBuf::from(p),
            None => std::env::current_exe()?
                .parent()
                .context("Missing application directory")?
                .join("runtime"),
        };
        let python = if python.is_dir() {
            let standalone = python.join("python.exe");
            if standalone.is_file() {
                standalone
            } else {
                python.join("Scripts/python.exe")
            }
        } else {
            python
        };
        ensure!(
            python.is_absolute() && python.is_file(),
            "iPhone USB: set SKYPHONE_IOS_PYTHON or run scripts/windows-ios/build.ps1 (docs/windows-iphone-usb.md)"
        );
        let mut child = Command::new(python)
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .args(["-I", "-B", "-u", "-c", WORKER, udid, &max_edge.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("iPhone USB: cannot start worker")?;
        let mut stderr = child.stderr.take().context("Missing USB diagnostic pipe")?;
        tokio::spawn(async move {
            // Bound both allocation and logging, but always drain the pipe.
            let mut buf = [0u8; 1024];
            let mut budget = 8192;
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                if budget > 0 {
                    let count = n.min(budget);
                    let message = String::from_utf8_lossy(&buf[..count]);
                    let message = message.trim();
                    if !message.is_empty() {
                        tracing::warn!(target: "skyphone::ios", "USB worker: {message:?}");
                    }
                    budget -= count;
                }
            }
        });
        let stdin = child.stdin.take().context("Missing USB input pipe")?;
        let stdout = child.stdout.take().context("Missing USB output pipe")?;

        let pending: Arc<Mutex<VecDeque<PendingReply>>> = Arc::new(Mutex::new(VecDeque::new()));
        let (frame_tx, _frame_rx) = watch::channel(None);
        let (error_tx, _error_rx) = watch::channel(None);

        let reader_pending = Arc::clone(&pending);
        let reader_frames = frame_tx.clone();
        let reader_errors = error_tx.clone();
        let reader_task = tokio::spawn(async move {
            let mut reader = BufReader::with_capacity(128 * 1024, stdout);
            let mut seq = 0u64;
            loop {
                let (tag, data) = match read_packet(&mut reader).await {
                    Ok(packet) => packet,
                    Err(e) => {
                        let msg = format!("iPhone USB: {e}");
                        reader_errors.send_replace(Some(msg.clone()));
                        fail_pending(&reader_pending, &msg).await;
                        return;
                    }
                };
                match tag {
                    TAG_OK => {
                        if let Some(tx) = reader_pending.lock().await.pop_front() {
                            let _ = tx.send(Ok(data));
                        }
                    }
                    TAG_ERR => {
                        let msg = format!("iPhone USB: {}", String::from_utf8_lossy(&data));
                        if let Some(tx) = reader_pending.lock().await.pop_front() {
                            let _ = tx.send(Err(anyhow::anyhow!("{msg}")));
                        } else {
                            let _ = reader_errors.send_replace(Some(msg));
                        }
                    }
                    TAG_FRAME => {
                        if data.starts_with(&[0xff, 0xd8]) {
                            seq = seq.saturating_add(1);
                            let _ = reader_frames.send_replace(Some((seq, Bytes::from(data))));
                        }
                    }
                    TAG_STREAM_ERR => {
                        let msg = format!("iPhone USB: {}", String::from_utf8_lossy(&data));
                        let _ = reader_errors.send_replace(Some(msg.clone()));
                        fail_pending(&reader_pending, &msg).await;
                        return;
                    }
                    _ => unreachable!("read_packet validated the tag"),
                }
            }
        });

        let transport = Self {
            child: Mutex::new(Some(child)),
            stdin: Mutex::new(Some(stdin)),
            pending,
            frame_tx,
            error_tx,
            reader_task,
            geometry: IosScreenGeometry::portrait(1, 1, 1.0),
        };

        let data = transport
            .call_with_timeout(
                json!(["screen"]),
                Duration::from_secs(35),
                "iPhone USB: unlock and trust this PC",
            )
            .await?;
        let [w, h]: [u32; 2] = serde_json::from_slice(&data)?;
        ensure!(
            w > 1 && h > 1 && w <= 16384 && h <= 16384,
            "Invalid iPhone resolution"
        );
        // The Indigo worker takes native pixels, not UIKit points.
        let mut transport = transport;
        transport.geometry = IosScreenGeometry::portrait(w, h, 1.0);
        Ok(Arc::new(transport))
    }

    pub fn geometry(&self) -> IosScreenGeometry {
        self.geometry
    }

    pub fn subscribe_frames(&self) -> UsbFrameReceiver {
        UsbFrameReceiver {
            frame_rx: self.frame_tx.subscribe(),
            error_rx: self.error_tx.subscribe(),
            last_seq: 0,
        }
    }

    async fn call_with_timeout(
        &self,
        request: Value,
        limit: Duration,
        timeout_msg: &'static str,
    ) -> Result<Vec<u8>> {
        if let Some(err) = self.error_tx.borrow().as_ref() {
            bail!("{err}");
        }
        let mut slot = self.stdin.lock().await;
        if let Some(err) = self.error_tx.borrow().as_ref() {
            bail!("{err}");
        }
        let mut input = slot.take().context("iPhone USB: session closed")?;
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.push_back(tx);
        let mut line = serde_json::to_vec(&request)?;
        line.push(b'\n');
        let write_res = async {
            input.write_all(&line).await?;
            input.flush().await
        }
        .await;
        if let Err(e) = write_res {
            let _ = self.pending.lock().await.pop_back();
            if let Some(err) = self.error_tx.borrow().as_ref() {
                bail!("{err}");
            }
            return Err(e).context("iPhone USB: worker disconnected");
        }
        let reply = timeout(limit, rx)
            .await
            .context(timeout_msg)?
            .context("iPhone USB: worker disconnected")?;
        *slot = Some(input);
        reply
    }

    async fn call(&self, request: Value) -> Result<Vec<u8>> {
        let limit = command_timeout(&request);
        self.call_with_timeout(request, limit, "iPhone USB: no response")
            .await
    }

    pub async fn frame(&self) -> Result<Vec<u8>> {
        if let Some((_, bytes)) = self.frame_tx.borrow().as_ref() {
            return Ok(bytes.to_vec());
        }
        let mut rx = self.subscribe_frames();
        let bytes = timeout(Duration::from_secs(18), rx.next_frame())
            .await
            .context("iPhone USB: no response")??;
        Ok(bytes.to_vec())
    }
}

#[async_trait::async_trait]
impl IosTransport for UsbTransport {
    async fn screenshot_jpeg(&self, _: &str) -> Result<Vec<u8>> {
        self.frame().await
    }
    async fn wda_actions(&self, _: &str, actions: Value) -> Result<()> {
        self.call(json!(["gesture", actions])).await?;
        Ok(())
    }
    async fn homescreen(&self, _: &str) -> Result<()> {
        self.call(json!(["home"])).await?;
        Ok(())
    }
    async fn send_keys(&self, _: &str, text: &str) -> Result<()> {
        self.call(json!(["text", text])).await?;
        Ok(())
    }
    async fn launch_app(&self, _: &str, bundle_id: &str) -> Result<String> {
        self.call(json!(["launch", bundle_id])).await?;
        Ok(format!("Launched {bundle_id}"))
    }
    async fn set_clipboard(&self, _: &str, _: &str) -> Result<()> {
        bail!("Clipboard sharing disabled for iPhone USB")
    }
    async fn get_clipboard(&self, _: &str) -> Result<Option<String>> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_text_has_a_bounded_per_key_budget() {
        assert_eq!(command_timeout(&json!(["home"])), Duration::from_secs(18));
        assert_eq!(
            command_timeout(&json!(["text", "A".repeat(200)])),
            Duration::from_secs(118)
        );
        assert_eq!(
            command_timeout(&json!(["text", "A".repeat(1000)])),
            Duration::from_secs(118)
        );
    }
    #[test]
    fn only_usb_devices_once() {
        let device = "<dict><key>Properties</key><dict><key>SerialNumber</key><string>01234567-89abcdef</string><key>ConnectionType</key><string>USB</string></dict></dict>";
        let wifi = device
            .replace("USB", "Network")
            .replace("89abcdef", "ffffffff");
        let xml = format!("<!DOCTYPE plist><plist><dict><key>DeviceList</key><array>{wifi}{device}{device}</array></dict></plist>");
        let found = parse_list(&xml).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].udid, "01234567-89abcdef");
        assert!(parse_list("junk").is_err());
    }
}

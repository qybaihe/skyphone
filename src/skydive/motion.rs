//! Local Android scroll feedback. Never block the video sender on decoding.
//! Keep luminance samples in memory only, excluding status and navigation bars.
use super::events::{
    is_executable_op, is_preview_op, unix_millis_f64, CommandResult, CommandUpdate,
    ComputerCommand, Coord, ServerEvent,
};
use crate::scrcpy::control::ActionExecutor;
use futures_util::future::BoxFuture;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::{watch, Mutex};
use tokio::time::{sleep, Instant};

const COLS: usize = 40;
const ROWS: usize = 56;
const QUIET: Duration = Duration::from_millis(155);
const WAIT: Duration = Duration::from_millis(760);

#[derive(Clone)]
struct Frame {
    epoch: (u64, u64),
    luma: [u8; COLS * ROWS],
}

impl Frame {
    // Require distributed changes. Ignore a small spinner, cursor or ticking clock.
    fn changed(&self, other: &Self) -> bool {
        let mut pixels = 0;
        let mut columns = 0u64;
        let mut rows = 0u64;
        for (i, (a, b)) in self.luma.iter().zip(other.luma.iter()).enumerate() {
            if a.abs_diff(*b) > 20 {
                pixels += 1;
                columns |= 1 << (i % COLS);
                rows |= 1 << (i / COLS);
            }
        }
        pixels >= 44 && columns.count_ones() >= 7 && rows.count_ones() >= 8
    }
}

// Sequence belongs to the capture, independent of the backing pixel buffer.
#[derive(Clone)]
struct Sample {
    sequence: u64,
    frame: Arc<Frame>,
}

type Image = Option<Sample>;

#[derive(Default)]
pub(super) struct Monitor {
    latest: watch::Sender<Image>,
}

impl Monitor {
    pub fn reset(&self) {
        self.latest.send_replace(None);
    }

    /// The worker belongs to one scrcpy stream. A full queue invalidates the
    /// reference picture until the next keyframe instead of slowing capture.
    #[cfg(feature = "visual-scroll")]
    pub fn decoder(&self, generation: u64) -> impl FnMut(bytes::Bytes, bool, u64) + Send + 'static {
        use openh264::{decoder::Decoder, formats::YUVSource};
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(bytes::Bytes, bool, u64)>(6);
        let latest = self.latest.clone();
        let _ = std::thread::Builder::new()
            .name("scroll-frames".into())
            .spawn(move || {
                let mut decoder = None;
                let mut epoch = 0;
                let mut sequence = 0;
                while let Some((data, key, rotation)) = rx.blocking_recv() {
                    if latest.receiver_count() == 0 {
                        decoder = None;
                        continue;
                    }
                    if epoch != rotation {
                        decoder = None;
                        epoch = rotation;
                    }
                    if decoder.is_none() && key {
                        decoder = Decoder::new().ok();
                    }
                    let Some(d) = decoder.as_mut() else { continue };
                    match d.decode(&data) {
                        Ok(Some(yuv)) => {
                            let (w, h) = yuv.dimensions();
                            let stride = yuv.strides().0;
                            let y = yuv.y();
                            if w < COLS || h < ROWS || stride < w || y.len() < h * stride {
                                continue;
                            }
                            let mut frame = Frame {
                                epoch: (generation, rotation),
                                luma: [0; COLS * ROWS],
                            };
                            for (i, v) in frame.luma.iter_mut().enumerate() {
                                let row = (i / COLS + 6) * h / (ROWS + 12);
                                let col = (i % COLS + 2) * w / (COLS + 4);
                                *v = y[row * stride + col];
                            }
                            sequence += 1;
                            latest.send_replace(Some(Sample {
                                sequence,
                                frame: Arc::new(frame),
                            }));
                        }
                        Ok(None) => {}
                        Err(_) => {
                            decoder = None;
                            latest.send_replace(None);
                        }
                    }
                }
            });
        let mut synced = false;
        move |data: bytes::Bytes, key: bool, rotation: u64| {
            if !synced && !key {
                return;
            }
            synced = tx.try_send((data, key, rotation)).is_ok();
        }
    }

    pub fn subscribe(&self) -> Feedback {
        Feedback {
            frames: self.latest.subscribe(),
            blocked: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    Moved,
    Unchanged,
    Busy,
    Stale,
    Unavailable,
}

fn value(v: &Option<Coord>) -> f64 {
    match v {
        Some(
            Coord::Scalar(n) | Coord::Absolute { absolute: n } | Coord::Relative { relative: n },
        ) => *n,
        None => 0.0,
    }
}

fn direction(dx: f64, dy: f64) -> (bool, bool) {
    let horizontal = dx.abs() > dy.abs();
    (horizontal, if horizontal { dx > 0.0 } else { dy > 0.0 })
}

#[derive(Clone)]
struct Blocked {
    direction: (bool, bool),
    frame: Arc<Frame>,
    until: Instant,
}

#[derive(Clone)]
pub(super) struct Feedback {
    frames: watch::Receiver<Image>,
    blocked: Option<Blocked>,
}

impl Feedback {
    fn frame(&self) -> Image {
        self.frames.borrow().clone()
    }

    async fn settle(&self, start: &Sample) -> Progress {
        let began = Instant::now();
        let mut anchor = start.frame.clone();
        let mut changed_at = began;
        let mut latest = start.sequence;
        loop {
            sleep(Duration::from_millis(38)).await;
            let Some(now) = self.frame() else {
                return Progress::Unavailable;
            };
            if start.frame.epoch != now.frame.epoch {
                return Progress::Unavailable;
            }
            if now.sequence > latest {
                latest = now.sequence;
                if anchor.changed(&now.frame) {
                    anchor = now.frame;
                    changed_at = Instant::now();
                }
            }
            let quiet = changed_at.elapsed() >= QUIET;
            if quiet && start.frame.changed(&anchor) {
                return Progress::Moved;
            }
            if began.elapsed() >= WAIT {
                return if latest == start.sequence {
                    Progress::Stale
                } else if quiet {
                    Progress::Unchanged
                } else {
                    Progress::Busy
                };
            }
        }
    }

    fn suppress(&self, dir: (bool, bool), now: &Image) -> bool {
        let (Some(blocked), Some(frame)) = (&self.blocked, now) else {
            return false;
        };
        blocked.direction == dir
            && blocked.until > Instant::now()
            && blocked.frame.epoch == frame.frame.epoch
            && !blocked.frame.changed(&frame.frame)
    }

    /// Only scroll commands may be retried. Never replay a drag, fling or tap.
    pub async fn execute(
        &mut self,
        executor: &Mutex<ActionExecutor>,
        cmd: &ComputerCommand,
    ) -> Result<(), String> {
        let ComputerCommand::Scroll { dx, dy, .. } = cmd else {
            return Err("execution_failed".into());
        };
        let (dx, dy) = (value(dx), value(dy));
        let dir = direction(dx, dy);
        let mut ex = executor.lock().await;
        let start = self.frame();
        if self.suppress(dir, &start) {
            return Err("execution_failed".into());
        }
        self.blocked = None;
        let snap = ex.snapshot();
        let control = ex.control_handle();
        ex.execute_command(cmd).await?;
        drop(ex);
        if !control
            .finish_motion()
            .await
            .map_err(|_| "execution_failed".to_owned())?
        {
            return Ok(());
        }

        // Default builds and codecs without a decoder only pace the gesture.
        let Some(start) = start else { return Ok(()) };
        let progress = self.settle(&start).await;
        tracing::info!("[scroll] feedback={progress:?}");
        if progress == Progress::Stale {
            return self.block(dir, &start.frame);
        }
        let fraction = (dx.abs() / snap.wire_w as f64).max(dy.abs() / snap.wire_h as f64);
        if progress != Progress::Unchanged || fraction < 0.12 {
            return Ok(());
        }
        let scale = (0.22 / fraction).min(0.5);
        let short = ComputerCommand::Scroll {
            dx: Some(Coord::Scalar(dx * scale)),
            dy: Some(Coord::Scalar(dy * scale)),
            x: None,
            y: None,
        };
        let mut ex = executor.lock().await;
        let Some(before) = self.frame() else {
            return Ok(());
        };
        if ex.snapshot().rotation_epoch != snap.rotation_epoch
            || start.frame.epoch != before.frame.epoch
            || start.frame.changed(&before.frame)
        {
            return Ok(());
        }
        ex.execute_command(&short).await?;
        drop(ex);
        if !control
            .finish_motion()
            .await
            .map_err(|_| "execution_failed".to_owned())?
        {
            return Ok(());
        }
        let progress = self.settle(&before).await;
        tracing::info!("[scroll] reduced retry feedback={progress:?}");
        if matches!(progress, Progress::Unchanged | Progress::Stale) {
            return self.block(dir, &before.frame);
        }
        Ok(())
    }

    fn block(&mut self, direction: (bool, bool), frame: &Arc<Frame>) -> Result<(), String> {
        self.blocked = Some(Blocked {
            direction,
            frame: frame.clone(),
            until: Instant::now() + Duration::from_secs(4),
        });
        Err("execution_failed".into())
    }
}

// Keep the gesture future in the session, not in a detached task. Any branch
// of the bridge select (shutdown, deadline, watchdog, reconnect) stays live.
// Dropping the session drops the wait and prevents an outstanding retry.
type Outcome = Result<(), String>;

struct Pending {
    work: BoxFuture<'static, (Feedback, Outcome)>,
    batch: ServerEvent,
    results: Vec<CommandResult>,
    started: std::time::Instant,
}

#[derive(Default)]
pub(super) struct Resume {
    pub preview: Option<serde_json::Value>,
    pub results: Vec<CommandResult>,
    pub completed: Option<(std::time::Instant, Outcome)>,
}

pub(super) struct Inbox {
    rx: UnboundedReceiver<String>,
    feedback: Feedback,
    pending: Option<Pending>,
    queued: VecDeque<(ServerEvent, Resume)>,
}

pub(super) fn terminal(updates: &[CommandUpdate]) -> bool {
    updates.iter().any(|u| {
        is_executable_op(&u.op)
            && matches!(u.command, ComputerCommand::Stop | ComputerCommand::Hangup)
    })
}

impl Inbox {
    pub fn new(rx: UnboundedReceiver<String>, feedback: Feedback) -> Self {
        Self {
            rx,
            feedback,
            pending: None,
            queued: VecDeque::new(),
        }
    }

    pub fn start_scroll(
        &mut self,
        executor: Arc<Mutex<ActionExecutor>>,
        batch_seq: Option<u64>,
        scroll: CommandUpdate,
        remaining: impl Iterator<Item = CommandUpdate>,
        results: Vec<CommandResult>,
    ) {
        let mut feedback = self.feedback.clone();
        let cmd = scroll.command.clone();
        let updates = std::iter::once(scroll).chain(remaining).collect();
        self.pending = Some(Pending {
            work: Box::pin(async move {
                let outcome = feedback.execute(&executor, &cmd).await;
                (feedback, outcome)
            }),
            batch: ServerEvent::ComputerCommands { batch_seq, updates },
            results,
            started: std::time::Instant::now(),
        });
    }

    // The ready-command parser discards streamed label updates. Pass those
    // through once on receipt, never a second time when a scroll resumes.
    fn parse(raw: &str) -> Result<(ServerEvent, Resume), serde_json::Error> {
        let wire: serde_json::Value = serde_json::from_str(raw)?;
        let preview = wire["updates"]
            .as_array()
            .filter(|items| {
                items
                    .iter()
                    .any(|item| item["op"].as_str().is_some_and(is_preview_op))
            })
            .map(|_| wire.clone());
        Ok((
            ServerEvent::from_value(wire),
            Resume {
                preview,
                ..Resume::default()
            },
        ))
    }

    // Preserve command order and acknowledge each command once. Telemetry
    // can pass through while a gesture settles. A stop or a new request
    // invalidates the remaining actions from the previous instruction.
    pub async fn next(&mut self) -> Result<Option<(ServerEvent, Resume)>, serde_json::Error> {
        loop {
            let Some(pending) = &mut self.pending else {
                if let Some(queued) = self.queued.pop_front() {
                    return Ok(Some(queued));
                }
                return self.rx.recv().await.as_deref().map(Self::parse).transpose();
            };
            tokio::select! {
                biased;
                raw = self.rx.recv() => {
                    let Some(raw) = raw else { return Ok(None) };
                    let (event, resume) = Self::parse(&raw)?;
                    match &event {
                        ServerEvent::ComputerCommands { updates, .. } if updates.is_empty() => {
                            return Ok(Some((event, resume)));
                        }
                        ServerEvent::ComputerCommands { updates, .. } if !terminal(updates) => {
                            self.queued.push_back((event, resume));
                        }
                        ServerEvent::ComputerCommands { .. } | ServerEvent::InputAccepted(_) | ServerEvent::SafetyStarted(_) => {
                            let pending = self.pending.take().unwrap();
                            let mut results = pending.results;
                            for batch in std::iter::once(pending.batch).chain(self.queued.drain(..).map(|(event, _)| event)) {
                                if let ServerEvent::ComputerCommands {updates, ..} = batch {
                                    results.extend(updates.into_iter().filter(|u| is_executable_op(&u.op))
                                        .map(|u| CommandResult::failed(u.command_id, unix_millis_f64(), "execution_failed")));
                                }
                            }
                            self.queued.push_back((event, resume));
                            let cancelled = ServerEvent::ComputerCommands { batch_seq: None, updates: vec![] };
                            return Ok(Some((cancelled, Resume { results, ..Resume::default() })));
                        }
                        _ => return Ok(Some((event, resume))),
                    }
                }
                (feedback, outcome) = &mut pending.work => {
                    self.feedback = feedback;
                    let p = self.pending.take().unwrap();
                    return Ok(Some((p.batch, Resume { results: p.results, completed: Some((p.started, outcome)), ..Resume::default() })));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(level: u8) -> Arc<Frame> {
        Arc::new(Frame {
            epoch: (1, 1),
            luma: [level; COLS * ROWS],
        })
    }
    fn sample(sequence: u64, level: u8) -> Image {
        Some(Sample {
            sequence,
            frame: frame(level),
        })
    }
    #[test]
    fn spinner_and_codec_noise_are_not_a_page_transition() {
        let a = frame(28);
        let mut b = (*frame(30)).clone();
        for row in 15..20 {
            b.luma[row * COLS + 9..row * COLS + 15].fill(240);
        }
        assert!(!a.changed(&b));
        assert!(a.changed(&frame(196)));
    }
    #[test]
    fn cooldown_only_blocks_unchanged_same_direction() {
        let monitor = Monitor::default();
        let mut f = monitor.subscribe();
        let dir = direction(0., 350.);
        f.blocked = Some(Blocked {
            direction: dir,
            frame: frame(28),
            until: Instant::now() + WAIT,
        });
        assert!(f.suppress(dir, &sample(1, 29)));
        assert!(!f.suppress(direction(0., -30.), &sample(1, 28)));
        assert!(!f.suppress(direction(80., 0.), &sample(1, 28)));
        assert!(!f.suppress(dir, &sample(1, 155)));
        assert!(!f.suppress(dir, &None));
    }

    #[tokio::test]
    async fn late_content_cancels_retry_and_rotation_invalidates_history() {
        let m = Monitor::default();
        let f = m.subscribe();
        let first = sample(1, 45);
        m.latest.send_replace(first.clone());
        let (p, _) = tokio::join!(f.settle(first.as_ref().unwrap()), async {
            sleep(Duration::from_millis(240)).await;
            m.latest.send_replace(sample(2, 110));
        });
        assert_eq!(p, Progress::Moved);
        let mut rotated = (*frame(45)).clone();
        rotated.epoch.1 += 1;
        m.latest.send_replace(Some(Sample {
            sequence: 3,
            frame: Arc::new(rotated),
        }));
        assert_eq!(
            f.settle(first.as_ref().unwrap()).await,
            Progress::Unavailable
        );
    }

    #[tokio::test]
    async fn stale_frame_is_not_permission_to_retry() {
        let m = Monitor::default();
        let f = m.subscribe();
        let still = sample(1, 64);
        m.latest.send_replace(still.clone());
        assert_eq!(f.settle(still.as_ref().unwrap()).await, Progress::Stale);
        let mut next = still.clone().unwrap();
        next.sequence += 1;
        m.latest.send_replace(Some(next));
        assert_eq!(f.settle(still.as_ref().unwrap()).await, Progress::Unchanged);
    }

    // Drive the actual ActionExecutor and scrcpy writer through a loopback
    // socket. The peer consumes the same 32-byte touch packets as the device.
    async fn control() -> (Arc<Mutex<ActionExecutor>>, tokio::net::TcpStream) {
        use crate::geometry::{GeometrySnapshot, GeometryTracker};
        use crate::scrcpy::control::ControlHandle;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        let (rd, wr) = client.into_split();
        let geometry = GeometryTracker::new(GeometrySnapshot::passthrough(480, 1056));
        let executor = ActionExecutor::new(ControlHandle::new(rd, wr, true), geometry);
        (Arc::new(Mutex::new(executor)), server)
    }

    fn scroll() -> CommandUpdate {
        serde_json::from_str(r#"{"op":"ready","command_id":"a","command":{"type":"computer.scroll","x":1,"y":1020,"dy":800}}"#).unwrap()
    }

    async fn read_scroll(server: &mut tokio::net::TcpStream) -> u32 {
        use crate::scrcpy::control::{ACTION_DOWN, ACTION_UP, TYPE_INJECT_TOUCH_EVENT};
        use tokio::io::AsyncReadExt;
        let mut down = None;
        loop {
            let mut packet = [0u8; 32];
            server.read_exact(&mut packet).await.unwrap();
            assert_eq!(packet[0], TYPE_INJECT_TOUCH_EVENT);
            let x = u32::from_be_bytes(packet[10..14].try_into().unwrap());
            let y = u32::from_be_bytes(packet[14..18].try_into().unwrap());
            assert!((29..=451).contains(&x) && (85..=971).contains(&y));
            if packet[1] == ACTION_DOWN {
                assert!(down.replace(y).is_none());
            } else if packet[1] == ACTION_UP {
                return down.unwrap() - y;
            }
        }
    }

    #[tokio::test]
    async fn scroll_queued_behind_long_sleep_skips_feedback_and_still_runs_once() {
        let (ex, mut phone) = control().await;
        let m = Monitor::default();
        m.latest.send_replace(sample(1, 60));
        let mut f = m.subscribe();
        ex.lock()
            .await
            .execute(&ComputerCommand::Sleep { ms: Some(2100.) })
            .unwrap();

        // Without a new sample, waiting for visual feedback would incorrectly
        // fail this queued scroll and suppress the next one.
        let result = f.execute(&ex, &scroll().command).await;
        let distance = tokio::time::timeout(Duration::from_secs(4), read_scroll(&mut phone))
            .await
            .unwrap();
        assert_eq!(distance, 581);
        assert_eq!(result, Ok(()));
        assert!(f.blocked.is_none());
        assert!(phone.try_read(&mut [0; 1]).is_err());
    }

    #[tokio::test]
    async fn streamed_label_preview_passes_through_during_a_scroll() {
        let m = Monitor::default();
        let (ex, _phone) = control().await;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut inbox = Inbox::new(rx, m.subscribe());
        inbox.start_scroll(ex, Some(1), scroll(), std::iter::empty(), vec![]);
        let preview = serde_json::json!({
            "type":"computer.commands",
            "updates":[{"op":"delta","command_id":"label","field":"text","append":"next"}]
        });
        tx.send(preview.to_string()).unwrap();
        let (event, draft) = inbox.next().await.unwrap().unwrap();
        assert_eq!(draft.preview.as_ref(), Some(&preview));
        assert!(
            matches!(event, ServerEvent::ComputerCommands { updates, .. } if updates.is_empty())
        );
        let (_, resumed) = inbox.next().await.unwrap().unwrap();
        assert!(resumed.preview.is_none());
        assert!(resumed.completed.unwrap().1.is_ok());
    }

    #[tokio::test]
    async fn stop_during_settle_cancels_retry_and_queued_scroll() {
        let (ex, mut phone) = control().await;
        let m = Monitor::default();
        m.latest.send_replace(sample(1, 60));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut inbox = Inbox::new(rx, m.subscribe());
        inbox.start_scroll(ex, Some(1), scroll(), std::iter::empty(), vec![]);
        let device = async {
            assert_eq!(read_scroll(&mut phone).await, 581);
            m.latest.send_replace(sample(2, 60));
            sleep(Duration::from_millis(60)).await;
            tx.send(r#"{"type":"computer.commands","updates":[{"op":"ready","command_id":"b","command":{"type":"computer.scroll","dy":600}}]}"#.into()).unwrap();
            tx.send(r#"{"type":"computer.commands","updates":[{"op":"ready","command_id":"c","command":{"type":"computer.stop"}}]}"#.into()).unwrap();
            Instant::now()
        };
        let (incoming, sent) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(inbox.next(), device)
        })
        .await
        .unwrap();
        let (_, cancelled) = incoming.unwrap().unwrap();
        assert_eq!(cancelled.results.len(), 2);
        assert!(cancelled.results.iter().all(|r| r.status == "failed"));
        let (stop, _) = inbox.next().await.unwrap().unwrap();
        assert!(
            matches!(stop, ServerEvent::ComputerCommands { updates, .. } if terminal(&updates))
        );
        assert!(sent.elapsed() < Duration::from_millis(400));
        assert!(inbox.pending.is_none());
    }

    #[tokio::test]
    async fn unchanged_samples_retry_once_then_block_until_content_changes() {
        let (ex, mut phone) = control().await;
        let m = Monitor::default();
        let mut f = m.subscribe();
        let mut reused = sample(1, 60).unwrap();
        m.latest.send_replace(Some(reused.clone()));
        let device = async {
            for expected in [581, 232] {
                assert_eq!(read_scroll(&mut phone).await, expected);
                reused.sequence += 1;
                m.latest.send_replace(Some(reused.clone()));
            }
        };
        let cmd = scroll().command;
        let (result, _) = tokio::time::timeout(Duration::from_secs(6), async {
            tokio::join!(f.execute(&ex, &cmd), device)
        })
        .await
        .unwrap();
        assert!(result.is_err());
        assert!(f.execute(&ex, &cmd).await.is_err());
        m.latest.send_replace(sample(4, 150));
        assert!(!f.suppress(direction(0., 800.), &f.frame()));
    }

    #[tokio::test]
    async fn missing_decoder_skips_feedback_but_stale_capture_blocks_escalation() {
        let (ex, mut phone) = control().await;
        let m = Monitor::default();
        let mut f = m.subscribe();
        let cmd = scroll().command;
        assert!(f.execute(&ex, &cmd).await.is_ok());
        assert_eq!(read_scroll(&mut phone).await, 581);
        m.latest.send_replace(sample(1, 60));
        assert!(f.execute(&ex, &cmd).await.is_err());
        assert_eq!(read_scroll(&mut phone).await, 581);
        assert!(f.suppress(direction(0., 800.), &f.frame()));
        assert!(phone.try_read(&mut [0; 1]).is_err());
    }
}

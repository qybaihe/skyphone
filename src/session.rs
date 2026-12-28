use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch, Mutex};

use crate::geometry::GeometryTracker;
use crate::scrcpy::control::ControlHandle;
use crate::skydive::SessionSummary;

/// Shared handle to a running per-device session (Skydive WebRTC + scrcpy).
pub struct ActiveSession {
    pub serial: String,
    pub instruction_tx: mpsc::UnboundedSender<String>,
    pub control_rx: watch::Receiver<Option<ControlHandle>>,
    pub geometry: Arc<GeometryTracker>,
    pub stop_tx: watch::Sender<bool>,
    pub summary: Arc<Mutex<SessionSummary>>,
    finished: AtomicBool,
}

impl ActiveSession {
    pub fn new(
        serial: String,
        instruction_tx: mpsc::UnboundedSender<String>,
        control_rx: watch::Receiver<Option<ControlHandle>>,
        geometry: Arc<GeometryTracker>,
        stop_tx: watch::Sender<bool>,
        summary: Arc<Mutex<SessionSummary>>,
    ) -> Self {
        Self {
            serial,
            instruction_tx,
            control_rx,
            geometry,
            stop_tx,
            summary,
            finished: AtomicBool::new(false),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    pub fn is_running(&self) -> bool {
        !self.is_finished() && !*self.stop_tx.borrow()
    }

    pub fn mark_finished(&self) {
        self.finished.store(true, Ordering::Release);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStatus {
    pub serial: String,
    pub running: bool,
    pub session_id: Option<String>,
    pub video_width: u32,
    pub video_height: u32,
    pub actions_executed: u64,
    pub frames_received: u64,
    pub stop_reason: String,
}

/// Concurrent registry keyed by device serial; each entry owns isolated scrcpy scid/port and WebRTC session.
#[derive(Clone, Default)]
pub struct SessionRegistry {
    sessions: Arc<Mutex<HashMap<String, Arc<ActiveSession>>>>,
}

impl SessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn insert(&self, serial: &str, session: Arc<ActiveSession>) {
        self.sessions
            .lock()
            .await
            .insert(serial.to_owned(), session);
    }

    pub async fn get(&self, serial: &str) -> Option<Arc<ActiveSession>> {
        self.sessions.lock().await.get(serial).cloned()
    }

    /// Evicts `session` only if it is still the registered entry for `serial`, so a
    /// finishing task never removes a newer session started on the same device.
    pub async fn remove_if_current(&self, serial: &str, session: &Arc<ActiveSession>) -> bool {
        let mut sessions = self.sessions.lock().await;
        if sessions
            .get(serial)
            .is_some_and(|cur| Arc::ptr_eq(cur, session))
        {
            sessions.remove(serial);
            return true;
        }
        false
    }

    /// Lists live sessions only; entries whose task has ended are skipped even if
    /// eviction has not run yet.
    pub async fn list(&self) -> Vec<SessionStatus> {
        let entries: Vec<Arc<ActiveSession>> =
            self.sessions.lock().await.values().cloned().collect();
        let mut out = Vec::with_capacity(entries.len());
        for s in entries {
            if s.is_finished() {
                continue;
            }
            let sum = s.summary.lock().await.clone();
            out.push(SessionStatus {
                serial: s.serial.clone(),
                running: true,
                session_id: sum.session_id,
                video_width: sum.video_width,
                video_height: sum.video_height,
                actions_executed: sum.actions_executed,
                frames_received: sum.frames_received,
                stop_reason: sum.stop_reason,
            });
        }
        out
    }

    /// Signals stop to live sessions that have not been signalled yet and returns how many
    /// were newly stopped. Finished or already-stopping entries are never counted.
    pub async fn stop(&self, serial: Option<&str>) -> usize {
        let entries: Vec<Arc<ActiveSession>> = match serial {
            Some(id) => self
                .sessions
                .lock()
                .await
                .get(id)
                .cloned()
                .into_iter()
                .collect(),
            None => self.sessions.lock().await.values().cloned().collect(),
        };
        let mut count = 0;
        for s in entries {
            if !s.is_running() {
                continue;
            }
            s.stop_tx.send_replace(true);
            count += 1;
        }
        count
    }
}

/// Binds a registry entry to the task driving its session. Call [`SessionLease::finish`]
/// with the terminal summary on every exit path; if the task is dropped or aborted before
/// that, `Drop` still signals stop, records `"aborted"`, and evicts the entry.
pub(crate) struct SessionLease {
    registry: SessionRegistry,
    session: Arc<ActiveSession>,
    finished: bool,
}

impl SessionLease {
    pub(crate) fn new(registry: SessionRegistry, session: Arc<ActiveSession>) -> Self {
        Self {
            registry,
            session,
            finished: false,
        }
    }

    pub(crate) async fn finish(mut self, summary: SessionSummary) {
        *self.session.summary.lock().await = summary;
        self.session.mark_finished();
        self.registry
            .remove_if_current(&self.session.serial, &self.session)
            .await;
        self.finished = true;
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.session.stop_tx.send_replace(true);
        if let Ok(mut sum) = self.session.summary.try_lock() {
            if sum.stop_reason.is_empty() {
                sum.stop_reason = "aborted".to_owned();
            }
        }
        self.session.mark_finished();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let registry = self.registry.clone();
            let session = Arc::clone(&self.session);
            handle.spawn(async move {
                registry.remove_if_current(&session.serial, &session).await;
            });
        }
    }
}

/// Aborts the spawned task when dropped so early returns, errors, and unwinds never leak
/// background audio/video tasks past the session that owns them.
pub(crate) struct AbortOnDrop(pub(crate) tokio::task::JoinHandle<()>);

impl AbortOnDrop {
    pub(crate) fn abort(&self) {
        self.0.abort();
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::GeometrySnapshot;
    use crate::scrcpy::scid_arg;
    use std::collections::HashSet;

    fn test_session(serial: &str) -> Arc<ActiveSession> {
        let (itx, _irx) = mpsc::unbounded_channel();
        let (stx, _srx) = watch::channel(false);
        let (_ctx, crx) = watch::channel(None);
        Arc::new(ActiveSession::new(
            serial.to_owned(),
            itx,
            crx,
            GeometryTracker::new(GeometrySnapshot::passthrough(480, 1056)),
            stx,
            Arc::new(Mutex::new(SessionSummary::default())),
        ))
    }

    #[tokio::test]
    async fn multi_device_sessions_are_isolated_and_stop_independently() {
        let reg = SessionRegistry::new();
        for serial in ["usb-device-A", "192.168.1.20:5555"] {
            reg.insert(serial, test_session(serial)).await;
        }
        assert_eq!(reg.list().await.len(), 2);
        assert_eq!(reg.stop(Some("usb-device-A")).await, 1);
        assert!(*reg.get("usb-device-A").await.unwrap().stop_tx.borrow());
        assert!(!*reg.get("192.168.1.20:5555").await.unwrap().stop_tx.borrow());

        // scid socket isolation: independent 31-bit ids map to distinct localabstract sockets.
        let mut sockets = HashSet::new();
        for scid in [0x0001_0001u32, 0x7fff_ffff, 0x1234_abcd] {
            sockets.insert(crate::scrcpy::socket_name(scid));
            assert_eq!(scid_arg(scid), format!("scid={scid:08x}"));
        }
        assert_eq!(sockets.len(), 3);
    }

    #[tokio::test]
    async fn finished_lease_records_summary_evicts_entry_and_is_not_counted_by_stop() {
        let reg = SessionRegistry::new();
        for i in 0..25 {
            let serial = format!("emu-{i}");
            let session = test_session(&serial);
            reg.insert(&serial, Arc::clone(&session)).await;
            assert_eq!(reg.list().await.len(), 1);
            let summary = SessionSummary {
                session_id: Some(format!("srv-{i}")),
                video_width: 480,
                video_height: 1056,
                frames_received: 120 + i,
                actions_executed: 3,
                stop_reason: "computer_stop".to_owned(),
            };
            SessionLease::new(reg.clone(), Arc::clone(&session))
                .finish(summary.clone())
                .await;

            assert!(session.is_finished());
            assert!(!session.is_running());
            assert!(reg.get(&serial).await.is_none());
            assert!(reg.list().await.is_empty());
            assert_eq!(reg.stop(None).await, 0);
            assert_eq!(reg.stop(Some(&serial)).await, 0);
            let recorded = session.summary.lock().await.clone();
            assert_eq!(recorded.stop_reason, "computer_stop");
            assert_eq!(recorded.frames_received, 120 + i);
            assert_eq!(recorded.actions_executed, 3);
        }
    }

    #[tokio::test]
    async fn finished_but_not_yet_evicted_session_is_hidden_and_not_counted() {
        let reg = SessionRegistry::new();
        let session = test_session("emu-1");
        reg.insert("emu-1", Arc::clone(&session)).await;
        session.mark_finished();

        assert!(reg.list().await.is_empty());
        assert_eq!(reg.stop(Some("emu-1")).await, 0);
        assert!(!*session.stop_tx.borrow());
    }

    #[tokio::test]
    async fn repeated_stop_does_not_double_count_stopping_session() {
        let reg = SessionRegistry::new();
        let session = test_session("emu-1");
        reg.insert("emu-1", Arc::clone(&session)).await;

        assert_eq!(reg.stop(Some("emu-1")).await, 1);
        assert_eq!(reg.stop(Some("emu-1")).await, 0);
        assert_eq!(reg.stop(None).await, 0);
    }

    #[tokio::test]
    async fn stale_lease_does_not_evict_newer_session_on_same_serial() {
        let reg = SessionRegistry::new();
        let old = test_session("emu-1");
        reg.insert("emu-1", Arc::clone(&old)).await;
        let old_lease = SessionLease::new(reg.clone(), Arc::clone(&old));

        let new = test_session("emu-1");
        reg.insert("emu-1", Arc::clone(&new)).await;

        old_lease.finish(SessionSummary::default()).await;
        let current = reg.get("emu-1").await.expect("newer session must remain");
        assert!(Arc::ptr_eq(&current, &new));
        assert_eq!(reg.list().await.len(), 1);
        assert_eq!(reg.stop(Some("emu-1")).await, 1);
    }

    #[tokio::test]
    async fn aborted_task_drops_lease_and_evicts_registry_entry() {
        let reg = SessionRegistry::new();
        let session = test_session("emu-1");
        reg.insert("emu-1", Arc::clone(&session)).await;
        let lease = SessionLease::new(reg.clone(), Arc::clone(&session));

        let task = tokio::spawn(async move {
            let _lease = lease;
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        task.abort();
        let _ = task.await;

        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while reg.get("emu-1").await.is_some() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("aborted session must be evicted from registry");
        assert!(session.is_finished());
        assert!(*session.stop_tx.borrow());
        assert_eq!(session.summary.lock().await.stop_reason, "aborted");
        assert!(reg.list().await.is_empty());
        assert_eq!(reg.stop(None).await, 0);
    }

    #[tokio::test]
    async fn abort_on_drop_cancels_spawned_task() {
        use std::sync::atomic::{AtomicBool, Ordering};

        struct Flag(Arc<AtomicBool>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Flag(Arc::clone(&cancelled));
        let guard = AbortOnDrop(tokio::spawn(async move {
            let _flag = flag;
            std::future::pending::<()>().await;
        }));
        tokio::task::yield_now().await;
        drop(guard);
        for _ in 0..50 {
            if cancelled.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(cancelled.load(Ordering::SeqCst));
    }
}

//! A single idle resource for the sequential stdio loop. Only the timer task
//! owns a parked stream, so expiry cannot tear down an in-flight gesture.
use std::future::Future;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{timeout_at, Instant};

pub(super) struct IdleSlot<T> {
    timeout: Duration,
    parked: Option<Parked<T>>,
}

struct Parked<T> {
    serial: String,
    claim: oneshot::Sender<()>,
    worker: JoinHandle<Option<T>>,
}

impl<T: Send + 'static> Default for IdleSlot<T> {
    fn default() -> Self {
        Self::new(Duration::ZERO)
    }
}

impl<T: Send + 'static> IdleSlot<T> {
    pub(super) fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            parked: None,
        }
    }

    pub(super) async fn put<F: Future<Output = ()> + Send + 'static>(
        &mut self,
        serial: &str,
        value: T,
        cleanup: impl FnOnce(T) -> F + Send + 'static,
    ) {
        self.clear(None).await;
        if self.timeout.is_zero() {
            cleanup(value).await;
            return;
        }
        let deadline = Instant::now() + self.timeout;
        let (claim, rx) = oneshot::channel();
        let worker = tokio::spawn(async move {
            if matches!(timeout_at(deadline, rx).await, Ok(Ok(()))) && Instant::now() < deadline {
                return Some(value);
            }
            cleanup(value).await;
            None
        });
        self.parked = Some(Parked {
            serial: serial.to_owned(),
            claim,
            worker,
        });
    }

    pub(super) async fn take(&mut self, serial: &str) -> Option<T> {
        let parked = self.parked.take()?;
        if parked.serial == serial {
            let _ = parked.claim.send(());
        } else {
            drop(parked.claim);
        }
        parked.worker.await.ok().flatten()
    }

    pub(super) async fn clear(&mut self, serial: Option<&str>) -> bool {
        let Some(parked) = self
            .parked
            .take_if(|p| serial.is_none_or(|s| p.serial == s))
        else {
            return false;
        };
        let active = !parked.claim.is_closed();
        drop(parked.claim);
        let _ = parked.worker.await;
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn default_is_one_shot() {
        let mut slot = IdleSlot::default();
        let (tx, mut rx) = oneshot::channel();
        slot.put("a", 1, |v| async move { tx.send(v).unwrap() })
            .await;
        assert_eq!(rx.try_recv().unwrap(), 1);
        assert!(slot.take("a").await.is_none());
    }

    #[tokio::test]
    async fn reuse_only_on_same_device_and_cleanup_on_switch() {
        let mut slot = IdleSlot::new(Duration::from_secs(30));
        slot.put("a", 1, |_| async {
            panic!("claimed stream was cleaned up")
        })
        .await;
        assert!(!slot.clear(Some("b")).await);
        let value = slot.take("a").await.unwrap();
        let (tx, rx) = oneshot::channel();
        slot.put("a", value, |v| async move { tx.send(v).unwrap() })
            .await;
        assert!(slot.take("b").await.is_none());
        assert_eq!(rx.await.unwrap(), 1);
    }

    #[tokio::test]
    async fn expires_without_another_request() {
        let mut slot = IdleSlot::new(Duration::from_millis(10));
        let (tx, rx) = oneshot::channel();
        slot.put("a", 1, |v| async move { tx.send(v).unwrap() })
            .await;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), rx)
                .await
                .unwrap()
                .unwrap(),
            1
        );
        assert!(slot.take("a").await.is_none());
    }

    #[tokio::test]
    async fn stop_and_shutdown_wait_for_cleanup() {
        let mut slot = IdleSlot::new(Duration::from_secs(30));
        for serial in [Some("a"), None] {
            let (tx, mut rx) = oneshot::channel();
            slot.put("a", 1, |v| async move { tx.send(v).unwrap() })
                .await;
            assert!(slot.clear(serial).await);
            assert_eq!(rx.try_recv().unwrap(), 1);
            assert!(!slot.clear(None).await);
        }
    }
}

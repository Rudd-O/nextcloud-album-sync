//! Cancellation plumbing shared between the UI thread and the sync worker.
//!
//! Closing the window must interrupt *all* tasks promptly — including a
//! download whose TCP connection has stalled (a plain `AtomicBool` would only
//! be noticed between chunks, i.e. up to one idle-timeout later). A
//! [`tokio::sync::watch`] channel wakes every waiting download future the
//! instant `cancel()` is called.

use tokio::sync::watch;

/// UI/main-thread side: call [`CancelSender::cancel`] to abort a running sync.
#[derive(Clone)]
pub struct CancelSender(watch::Sender<bool>);

/// Worker-thread side: cheap to clone, poll, and await.
#[derive(Clone)]
pub struct CancelReceiver(watch::Receiver<bool>);

/// Creates a fresh cancellation channel.
pub fn cancel_channel() -> (CancelSender, CancelReceiver) {
    let (tx, rx) = watch::channel(false);
    (CancelSender(tx), CancelReceiver(rx))
}

impl CancelSender {
    /// Signals cancellation; wakes all [`CancelReceiver::cancelled`] futures.
    pub fn cancel(&self) {
        // Error only when there are no receivers left — nothing to wake.
        let _ = self.0.send(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    /// Another receiver for the worker side.
    pub fn subscribe(&self) -> CancelReceiver {
        CancelReceiver(self.0.subscribe())
    }
}

impl CancelReceiver {
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    /// Resolves as soon as cancellation is signalled.
    ///
    /// If every [`CancelSender`] has been dropped (the app is shutting down),
    /// this also resolves — from the worker's point of view a vanished UI
    /// means "stop".
    pub async fn cancelled(&self) {
        let mut rx = self.0.clone();
        if *rx.borrow_and_update() {
            return;
        }
        loop {
            // `changed()` errors when all senders are gone.
            if rx.changed().await.is_err() {
                return;
            }
            if *rx.borrow_and_update() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn cancel_wakes_waiter() {
        let (tx, rx) = cancel_channel();
        // Cancel from another task shortly after the waiter starts waiting.
        let canceller = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            tx.cancel();
        });
        rx.cancelled().await; // must resolve via the cancel above
        canceller.await.unwrap();
        assert!(rx.is_cancelled());
    }

    #[tokio::test]
    async fn cancel_before_wait_returns_immediately() {
        let (tx, rx) = cancel_channel();
        tx.cancel();
        rx.cancelled().await; // must not hang
        assert!(rx.is_cancelled());
    }

    #[tokio::test]
    async fn dropped_sender_resolves_waiter() {
        let (tx, rx) = cancel_channel();
        drop(tx);
        rx.cancelled().await; // must not hang
    }
}

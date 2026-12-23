//! The connections on the server's socket still under way, counted so the
//! server ends, or hands over to a new build (src/mux/upgrade.rs), only once
//! their commands are answered: each is answered by a task of its own, which
//! the process ending would cut off.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long a server ending waits for the answers under way, so a peer that
/// reads nothing doesn't hold it.
const ANSWER_WAIT: Duration = Duration::from_secs(2);

/// A connection under way, counted until it is answered or attached.
pub(super) struct Busy(Arc<AtomicUsize>);

impl Busy {
    pub(super) fn new(count: &Arc<AtomicUsize>) -> Busy {
        count.fetch_add(1, Ordering::SeqCst);
        Busy(count.clone())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Waits until every connection under way is answered, for up to
/// `ANSWER_WAIT`.
pub(super) async fn answered(count: &AtomicUsize) {
    let deadline = Instant::now() + ANSWER_WAIT;
    while count.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_server_ending_waits_for_an_answer_under_way() {
        let count = Arc::new(AtomicUsize::new(0));
        let busy = Busy::new(&count);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(busy);
        });
        answered(&count).await;
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_peer_that_never_reads_its_answer_holds_it_only_so_long() {
        let count = Arc::new(AtomicUsize::new(0));
        let _busy = Busy::new(&count);
        let began = Instant::now();
        answered(&count).await;
        assert!(began.elapsed() >= ANSWER_WAIT);
    }
}

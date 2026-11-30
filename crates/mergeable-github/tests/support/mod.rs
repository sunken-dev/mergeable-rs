//! Helpers shared by the integration tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jiff::Timestamp;
use mergeable_core::clock::Clock;
use tokio::time::Instant;
use wiremock::MockServer;

/// How far [`drive`] moves paused time at once.
const STEP: Duration = Duration::from_secs(1);
/// How long wiremock's request count must stay the same, in real time, before [`drive`] moves
/// paused time on.
const SETTLE: Duration = Duration::from_millis(100);
/// Paused time after which [`drive`] gives up on a future that does not end.
const LIMIT: Duration = Duration::from_hours(1);

/// A clock that follows paused time from a whole second, so that the app's clock and tokio's
/// timers agree.
#[derive(Debug)]
pub struct VirtualClock {
    origin: Timestamp,
    start: Instant,
}

impl VirtualClock {
    pub fn at_second(second: i64) -> Arc<Self> {
        Arc::new(Self {
            origin: Timestamp::from_second(second).unwrap(),
            start: Instant::now(),
        })
    }
}

impl Clock for VirtualClock {
    fn now(&self) -> Timestamp {
        self.origin.checked_add(self.start.elapsed()).unwrap()
    }
}

/// Runs `future` to its end under a [`ClockHold`], moving paused time on by one second each
/// time wiremock's request count has settled. Returns the output and, for each request
/// `server` received, the paused time since the start at which it arrived.
///
/// Every wait of the client must end on a whole second for the arrival times to be exact.
pub async fn drive<T: Send + 'static>(
    server: &MockServer,
    future: impl Future<Output = T> + Send + 'static,
) -> (T, Vec<Duration>) {
    let _hold = ClockHold::start();
    let start = Instant::now();
    let task = tokio::spawn(future);
    let mut arrivals = Vec::new();
    loop {
        let count = settled_count(server).await;
        arrivals.resize(count, start.elapsed());
        if task.is_finished() {
            break;
        }
        assert!(
            start.elapsed() < LIMIT,
            "the request did not end within {LIMIT:?}"
        );
        tokio::time::advance(STEP).await;
    }
    (task.await.unwrap(), arrivals)
}

/// Wiremock's request count once it has not changed for [`SETTLE`].
async fn settled_count(server: &MockServer) -> usize {
    let mut count = server.received_requests().await.unwrap().len();
    loop {
        tokio::task::spawn_blocking(|| std::thread::sleep(SETTLE))
            .await
            .unwrap();
        let now = server.received_requests().await.unwrap().len();
        if now == count {
            return count;
        }
        count = now;
    }
}

/// Keeps paused time from auto-advancing while it lives.
///
/// Paused time jumps to the next timer whenever the runtime has nothing to do, including while a
/// request waits for wiremock, which answers from its own thread: the client's 300 s timeouts
/// would then fire before the answer arrives. Tokio keeps the clock still while a blocking task
/// runs, so this guard runs one until it is dropped; `tokio::time::advance` still moves the clock.
pub struct ClockHold {
    stop: Arc<AtomicBool>,
}

impl ClockHold {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::clone(&stop);
        tokio::task::spawn_blocking(move || {
            while !running.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Self { stop }
    }
}

impl Drop for ClockHold {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

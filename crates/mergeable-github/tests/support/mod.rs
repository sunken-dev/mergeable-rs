//! Helpers shared by the integration tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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

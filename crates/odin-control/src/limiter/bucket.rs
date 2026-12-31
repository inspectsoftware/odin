use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::{Mutex, watch};
use tokio::time::{Instant, timeout_at};

const CREDIT: Duration = Duration::from_millis(30);
const SLICES_PER_SECOND: u64 = 20;
const LEAST_SLICE: u64 = 1024;
const MOST_SLICE: u64 = 64 * 1024;

pub struct Bucket {
    rate: watch::Sender<Option<u64>>,
    paid_until: Mutex<Instant>,
    passed: AtomicU64,
}

impl Bucket {
    pub fn new(rate: Option<u64>) -> Self {
        Self { rate: watch::Sender::new(rate), paid_until: Mutex::new(Instant::now()), passed: AtomicU64::new(0) }
    }

    pub fn set(&self, rate: Option<u64>) {
        self.rate.send_if_modified(|known| std::mem::replace(known, rate) != rate);
    }

    pub fn passed(&self) -> u64 {
        self.passed.load(Ordering::Relaxed)
    }

    pub fn slice(&self) -> usize {
        self.rate.borrow().map_or(MOST_SLICE, |rate| (rate / SLICES_PER_SECOND).clamp(LEAST_SLICE, MOST_SLICE)) as usize
    }

    pub async fn take(&self, bytes: usize) {
        let mut paid_until = self.paid_until.lock().await;
        let mut rates = self.rate.subscribe();
        loop {
            let rate = *rates.borrow_and_update();
            let Some(rate) = rate else { break };
            let price = Duration::from_secs_f64(bytes as f64 / rate.max(1) as f64);
            let now = Instant::now();
            let ready = (*paid_until).max(now.checked_sub(CREDIT).unwrap_or(now)) + price;
            if ready <= now || timeout_at(ready, rates.changed()).await.is_err() {
                *paid_until = ready;
                break;
            }
        }
        self.passed.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

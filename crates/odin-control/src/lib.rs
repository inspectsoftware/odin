pub mod graphics;
pub mod hang;
pub mod job;
pub mod limiter;
pub mod pages;
pub mod process;
pub mod protect;
pub mod proxy;
pub mod quality;
pub mod quiet;
pub mod screen;
pub mod tidy;
pub mod usage;

use serde::{Deserialize, Serialize};

pub const REFUSED: &str = "Windows does not allow it for this process.";
pub const UNUSABLE_PROXY: &str = "The proxy set in Windows is of a kind that the limiter cannot use.";
pub const MEMORY_FULL: &str = "Odin is over the limit, and no other tab may be put to sleep. Close a tab or raise the limit.";

pub const TEXTS: &[&str] = &[REFUSED, UNUSABLE_PROXY, MEMORY_FULL, "Odin itself", "Graphics", "Network", "Sound", "Helper process"];

const KILOBYTE: u64 = 1024;
const MEGABYTE: u64 = 1024 * KILOBYTE;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Limits {
    pub ram: bool,
    #[serde(alias = "ramMb")]
    pub ram_mb: u64,
    pub cpu: bool,
    #[serde(alias = "cpuPercent")]
    pub cpu_percent: u8,
    pub net: bool,
    #[serde(alias = "netDown")]
    pub net_down: u64,
    #[serde(alias = "netUp")]
    pub net_up: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { ram: false, ram_mb: 2048, cpu: false, cpu_percent: 40, net: false, net_down: 2048, net_up: 512 }
    }
}

impl Limits {
    pub fn memory(&self) -> Option<u64> {
        self.ram.then(|| self.ram_mb.clamp(256, 1 << 20) * MEGABYTE)
    }

    pub fn processor(&self) -> Option<f64> {
        self.cpu.then(|| f64::from(self.cpu_percent.clamp(1, 100)))
    }

    pub fn network(&self) -> Option<limiter::Speed> {
        let bytes = |kilobytes: u64| kilobytes.clamp(8, 1 << 22) * KILOBYTE;
        self.net.then(|| limiter::Speed { down: bytes(self.net_down), up: bytes(self.net_up) })
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_off_until_it_is_turned_on() {
        let limits = Limits::default();
        assert_eq!((limits.memory(), limits.processor(), limits.network()), (None, None, None));
    }

    #[test]
    fn senseless_sizes_are_brought_into_range() {
        let limits: Limits = serde_json::from_str(r#"{"ram":true,"ramMb":1,"cpu":true,"cpuPercent":0,"net":true,"netDown":0,"net_up":18446744073709551615}"#).unwrap();
        assert_eq!(limits.memory(), Some(256 * MEGABYTE));
        assert_eq!(limits.processor(), Some(1.0));
        assert_eq!(limits.network(), Some(limiter::Speed { down: 8 * KILOBYTE, up: (1 << 22) * KILOBYTE }));
    }
}

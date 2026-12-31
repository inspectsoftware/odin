use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::downloads::DownloadedFile;
use crate::overview::Visit;

static COUNT: AtomicU32 = AtomicU32::new(0);

pub struct Ground(pub PathBuf);

impl Ground {
    pub fn new() -> Self {
        let name = format!("odin-cleaner-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(std::fs::canonicalize(folder).unwrap())
    }

    pub fn write(&self, path: &str, bytes: usize) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![7; bytes]).unwrap();
        path
    }

    pub fn junction(&self, from: &str, to: &Path) -> PathBuf {
        let from = self.0.join(from);
        std::fs::create_dir_all(from.parent().unwrap()).unwrap();
        let plain = |path: &Path| path.to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
        let made = Command::new("cmd").args(["/d", "/c", "mklink", "/J", &plain(&from), &plain(to)]).output().unwrap();
        assert!(made.status.success());
        from
    }
}

impl Drop for Ground {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn file(n: u32, time: i64, bytes: u64) -> DownloadedFile {
    DownloadedFile { id: n.to_string(), path: format!(r"C:\nowhere\{n}.bin").into(), stamp: format!("0:0:{n}"), time, bytes }
}

pub fn visit(url: &str, time: i64, bytes: u64) -> Visit {
    Visit { url: url.into(), time, bytes }
}

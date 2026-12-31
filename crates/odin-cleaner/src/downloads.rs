use std::collections::BTreeSet;
use std::io::{ErrorKind, Result};
use std::path::{Component, Path, PathBuf, Prefix};

use crate::bin::Bin;
use crate::held::Held;
use crate::total;
use crate::watch::Watch;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadedFile {
    pub id: String,
    pub path: PathBuf,
    pub stamp: String,
    pub time: i64,
    pub bytes: u64,
}

impl DownloadedFile {
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    RecycleBin,
    Forever,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removed {
    pub gone: Vec<DownloadedFile>,
    pub failed: u64,
}

impl Removed {
    pub fn bytes(&self) -> u64 {
        total(self.gone.iter().map(|file| file.bytes))
    }
}

fn is_file_address(path: &Path) -> bool {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return false;
    };
    let on_disk = matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..));
    let plain = |part: Component| matches!(part, Component::Normal(name) if !name.to_string_lossy().contains(':'));
    on_disk && parts.next() == Some(Component::RootDir) && path.file_name().is_some() && parts.all(plain)
}

fn the_file(held: Held, stamp: Option<&str>) -> Result<Held> {
    if held.is_regular_file() && stamp.is_none_or(|stamp| held.stamp() == stamp) {
        Ok(held)
    } else {
        Err(ErrorKind::PermissionDenied.into())
    }
}

fn look(path: &Path, stamp: Option<&str>) -> Result<Held> {
    if !is_file_address(path) {
        return Err(ErrorKind::InvalidFilename.into());
    }
    the_file(Held::look(path)?, stamp)
}

pub fn stamp_of(path: &Path) -> Option<String> {
    look(path, None).ok().map(|held| held.stamp())
}

pub fn untouched(mut files: Vec<DownloadedFile>, watch: &Watch) -> Vec<DownloadedFile> {
    let mut seen = BTreeSet::new();
    files.retain(|file| {
        let is_there = !watch.is_cancelled() && look(&file.path, Some(&file.stamp)).is_ok();
        is_there && seen.insert(file.stamp.clone())
    });
    files.sort_by_key(|file| std::cmp::Reverse(file.time));
    files
}

fn delete(file: &DownloadedFile) -> Result<()> {
    look(&file.path, Some(&file.stamp))?;
    the_file(Held::alone(&file.path)?, Some(&file.stamp))?.delete()
}

fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

fn recycle(bin: &Bin, file: &DownloadedFile) -> Result<()> {
    look(&file.path, Some(&file.stamp))?;
    bin.take(&file.path)?;
    if is_gone(&file.path) { Ok(()) } else { Err(ErrorKind::ResourceBusy.into()) }
}

fn remove_each(files: &[DownloadedFile], watch: &Watch, remove: impl Fn(&DownloadedFile) -> Result<()>) -> Removed {
    let mut removed = Removed::default();
    for file in files {
        if watch.is_cancelled() {
            break;
        }
        if remove(file).is_ok() {
            watch.passed(file.bytes);
            removed.gone.push(file.clone());
        } else {
            removed.failed += 1;
        }
    }
    removed
}

pub fn remove_downloads(files: &[DownloadedFile], removal: Removal, watch: &Watch) -> Removed {
    let into_bin = || Bin::open().ok().map(|bin| remove_each(files, watch, |file| recycle(&bin, file)));
    let removed = match removal {
        Removal::Forever => Some(remove_each(files, watch, delete)),
        Removal::RecycleBin if files.is_empty() => Some(Removed::default()),
        Removal::RecycleBin => std::thread::scope(|scope| {
            let worker = std::thread::Builder::new().name("recycle bin".into()).spawn_scoped(scope, into_bin);
            worker.ok().and_then(|worker| worker.join().ok()).flatten()
        }),
    };
    removed.unwrap_or_else(|| Removed { gone: Vec::new(), failed: files.len() as u64 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Ground;
    use std::fs::OpenOptions;
    use std::io::Write;

    fn downloaded(path: &Path, time: i64) -> DownloadedFile {
        let an_hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        OpenOptions::new().write(true).open(path).unwrap().set_modified(an_hour_ago).unwrap();
        let bytes = std::fs::metadata(path).unwrap().len();
        DownloadedFile { id: time.to_string(), path: path.to_owned(), stamp: stamp_of(path).unwrap(), time, bytes }
    }

    #[test]
    fn only_untouched_downloads_are_offered() {
        let ground = Ground::new();
        let [one, two, edited, replaced, gone] = [1, 2, 3, 4, 5].map(|n| {
            let path = ground.write(&format!("{n}.bin"), 100);
            (downloaded(&path, n), path)
        });
        OpenOptions::new().append(true).open(&edited.1).unwrap().write_all(b"mine").unwrap();
        std::fs::remove_file(&replaced.1).unwrap();
        ground.write("4.bin", 100);
        std::fs::remove_file(&gone.1).unwrap();
        let again = DownloadedFile { id: "again".into(), ..one.0.clone() };
        let damaged = DownloadedFile { stamp: String::new(), ..one.0.clone() };
        let records = vec![damaged, one.0.clone(), two.0.clone(), edited.0, replaced.0, gone.0, again];
        assert_eq!(untouched(records.clone(), &Watch::default()), [two.0, one.0]);
        let watch = Watch::default();
        watch.cancel();
        assert!(untouched(records, &watch).is_empty());
    }

    #[test]
    fn deleting_checks_once_more() {
        let ground = Ground::new();
        let files = [1, 2, 3].map(|n| downloaded(&ground.write(&format!("{n}.bin"), 100), n));
        std::fs::write(&files[1].path, "changed a moment ago").unwrap();
        let reader = std::fs::File::open(&files[2].path).unwrap();
        let watch = Watch::default();
        let removed = remove_downloads(&files, Removal::Forever, &watch);
        assert_eq!((removed.gone.as_slice(), removed.failed, removed.bytes()), (&files[..1], 2, 100));
        assert!(!files[0].path.exists() && files[1].path.exists() && files[2].path.exists());
        assert_eq!((watch.files(), watch.bytes()), (1, 100));
        drop(reader);
        watch.cancel();
        assert_eq!(remove_downloads(&files, Removal::Forever, &watch), Removed::default());
        assert!(files[2].path.exists());
    }

    #[test]
    fn links_folders_and_strange_addresses_are_never_files() {
        let ground = Ground::new();
        let file = ground.write("outside/file.bin", 10);
        let link = ground.junction("link", &ground.0.join("outside"));
        for path in [&link, &ground.0, &ground.0.join("missing"), Path::new("file.bin"), Path::new(""), Path::new(r"C:\"), Path::new(r"\\.\PhysicalDrive0")] {
            assert_eq!(stamp_of(path), None, "{}", path.display());
        }
        let plain = PathBuf::from(file.to_str().unwrap().trim_start_matches(r"\\?\"));
        assert!(stamp_of(&plain).is_some());
        for ending in [":stream", r"\..\file.bin", "\0"] {
            let mut odd = plain.clone().into_os_string();
            odd.push(ending);
            assert_eq!(stamp_of(Path::new(&odd)), None);
        }
        if std::os::windows::fs::symlink_file(&file, ground.0.join("symlink")).is_ok() {
            assert_eq!(stamp_of(&ground.0.join("symlink")), None);
        }
    }

    #[test]
    fn a_long_path_is_deleted_too() {
        let ground = Ground::new();
        let path = ground.write(&format!("{0}/{0}/{0}/file.bin", "x".repeat(120)), 10);
        let plain = PathBuf::from(path.to_str().unwrap().trim_start_matches(r"\\?\"));
        assert_eq!(remove_downloads(&[downloaded(&plain, 1)], Removal::Forever, &Watch::default()).gone.len(), 1);
        assert!(!path.exists());
    }

    #[test]
    fn changed_files_do_not_even_reach_the_bin() {
        let ground = Ground::new();
        let file = downloaded(&ground.write("file.bin", 10), 1);
        std::fs::write(&file.path, "changed").unwrap();
        let removed = remove_downloads(std::slice::from_ref(&file), Removal::RecycleBin, &Watch::default());
        assert_eq!((removed.gone.len(), removed.failed), (0, 1));
        assert!(file.path.exists());
        assert_eq!(remove_downloads(&[], Removal::RecycleBin, &Watch::default()), Removed::default());
    }

    #[test]
    #[ignore = "puts a small file into the real Recycle Bin"]
    fn a_file_reaches_the_real_bin() {
        let ground = Ground::new();
        let path = ground.write("odin test file.bin", 10);
        let plain = PathBuf::from(path.to_str().unwrap().trim_start_matches(r"\\?\"));
        let removed = remove_downloads(&[downloaded(&plain, 1)], Removal::RecycleBin, &Watch::default());
        assert_eq!((removed.gone.len(), removed.failed), (1, 0));
        assert!(!path.exists());
    }
}

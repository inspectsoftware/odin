use std::fs::Metadata;
use std::io::{ErrorKind, Result};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

use crate::held::Held;
use crate::kind::Kind;
use crate::plan::Order;
use crate::sites::Scope;
use crate::watch::Watch;

#[derive(Clone, Debug)]
pub struct Folder {
    pub kind: Kind,
    pub path: PathBuf,
    pub only: Option<fn(&str) -> bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub files: u64,
    pub bytes: u64,
    pub left: u64,
}

#[derive(Clone, Debug)]
pub struct Folders {
    profile: PathBuf,
    parts: Vec<Folder>,
}

enum Found {
    Nothing,
    Foreign,
    File(PathBuf),
    Folder(PathBuf),
}

pub fn is_crash_dump(name: &str) -> bool {
    name.len() > 4 && name.ends_with(".dmp")
}

pub fn is_crash_report(name: &str) -> bool {
    const FORM: &[u8] = b"0000-00-00 00-00-00 ";
    let Some((time, rest)) = name.split_at_checked(FORM.len()) else {
        return false;
    };
    let timed = time.bytes().zip(FORM).all(|(is, form)| if *form == b'0' { is.is_ascii_digit() } else { is == *form });
    let Some(rest) = rest.strip_suffix(".txt").filter(|_| timed) else {
        return false;
    };
    let (what, number) = rest.split_once(' ').unwrap_or((rest, "2"));
    let is_word = !what.is_empty() && what.bytes().all(|letter| letter.is_ascii_lowercase() || letter == b'-');
    is_word && !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
}

fn is_inside(path: &Path) -> bool {
    let plain = |part: Component| matches!(part, Component::Normal(name) if !name.to_string_lossy().contains(':'));
    path.components().next().is_some() && path.components().all(plain)
}

fn folded(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn is_link(data: &Metadata) -> bool {
    data.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn walk(root: PathBuf, watch: &Watch, mut found: impl FnMut(&Path, &Metadata)) -> Vec<PathBuf> {
    let mut folders = vec![root];
    let mut next = 0;
    while next < folders.len() && !watch.is_cancelled() {
        let entries: Vec<_> = std::fs::read_dir(&folders[next]).into_iter().flatten().flatten().collect();
        next += 1;
        for entry in entries {
            if watch.is_cancelled() {
                break;
            }
            let Ok(data) = entry.metadata() else { continue };
            if data.is_dir() && !is_link(&data) {
                folders.push(entry.path());
            } else {
                found(&entry.path(), &data);
            }
        }
    }
    folders
}

fn hold(place: &Path) -> Result<Held> {
    let held = Held::alone(place)?;
    if held.is_reparse_point() || held.place()? != place {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(held)
}

fn remove_file(place: &Path) -> Result<u64> {
    let held = hold(place)?;
    if held.is_folder() {
        return Err(ErrorKind::IsADirectory.into());
    }
    let bytes = held.bytes_freed();
    held.delete().map(|()| bytes)
}

fn remove_folder(place: &Path) -> Result<()> {
    let held = hold(place)?;
    if !held.is_folder() {
        return Err(ErrorKind::NotADirectory.into());
    }
    held.delete()
}

impl Folder {
    fn wants(&self, path: &Path) -> bool {
        self.only.is_none_or(|only| path.file_name().and_then(|name| name.to_str()).is_some_and(only))
    }
}

impl Swept {
    fn take(&mut self, place: &Path, watch: &Watch) {
        match remove_file(place) {
            Ok(bytes) => {
                self.files += 1;
                self.bytes += bytes;
                watch.passed(bytes);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => self.left += 1,
        }
    }

    fn with(self, other: Self) -> Self {
        Self { files: self.files + other.files, bytes: self.bytes + other.bytes, left: self.left + other.left }
    }
}

impl Folders {
    pub fn new(profile: &Path, parts: Vec<Folder>) -> Result<Self> {
        let overlap = |one: &Folder, other: &Folder| {
            let shared = one.only.is_some() && other.only.is_some();
            !shared && Path::new(&folded(&one.path)).starts_with(folded(&other.path))
        };
        let nested = parts.iter().enumerate().any(|(at, part)| parts.iter().enumerate().any(|(other, folder)| at != other && overlap(part, folder)));
        if !profile.is_absolute() || nested || !parts.iter().all(|part| is_inside(&part.path)) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let profile = std::fs::canonicalize(profile)?;
        if profile.parent().is_none() || !profile.is_dir() {
            return Err(ErrorKind::InvalidInput.into());
        }
        Ok(Self { profile, parts })
    }

    fn find(&self, part: &Folder) -> Found {
        let expected = self.profile.join(part.path.components().collect::<PathBuf>());
        let held = match Held::look(&expected) {
            Ok(held) => held,
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Found::Nothing,
            Err(_) => return Found::Foreign,
        };
        match held.place() {
            Ok(place) if !held.is_reparse_point() && folded(&place) == folded(&expected) => {
                if held.is_folder() {
                    Found::Folder(place)
                } else {
                    Found::File(place)
                }
            }
            _ => Found::Foreign,
        }
    }

    pub fn weigh(&self, kind: Kind, watch: &Watch) -> u64 {
        let mut bytes = 0;
        for part in self.parts.iter().filter(|part| part.kind == kind) {
            let mut add = |path: &Path, size: u64| {
                if part.wants(path) {
                    bytes += size;
                    watch.passed(size);
                }
            };
            match self.find(part) {
                Found::File(place) => add(&place, Held::look(&place).map_or(0, |held| held.bytes())),
                Found::Folder(place) => {
                    walk(place, watch, |path, data| {
                        if !is_link(data) {
                            add(path, data.len());
                        }
                    });
                }
                Found::Nothing | Found::Foreign => {}
            }
        }
        bytes
    }

    fn empty(&self, kind: Kind, watch: &Watch) -> Swept {
        let mut swept = Swept::default();
        for part in self.parts.iter().filter(|part| part.kind == kind) {
            if watch.is_cancelled() {
                break;
            }
            match self.find(part) {
                Found::Nothing => {}
                Found::Foreign => swept.left += 1,
                Found::File(place) if part.wants(&place) => swept.take(&place, watch),
                Found::File(_) => {}
                Found::Folder(place) => {
                    let folders = walk(place, watch, |path, _| {
                        if part.wants(path) {
                            swept.take(path, watch);
                        }
                    });
                    if part.only.is_none() && !watch.is_cancelled() {
                        for folder in folders.iter().skip(1).rev() {
                            let _ = remove_folder(folder);
                        }
                    }
                }
            }
        }
        swept
    }

    pub fn carry_out(&self, order: &Order, watch: &Watch) -> Option<Swept> {
        let empty = |kind| self.empty(kind, watch);
        match order {
            Order::EmptyCache => Some(empty(Kind::Cache)),
            Order::ForgetIcons => Some(empty(Kind::Icons)),
            Order::DeleteLogs => Some(empty(Kind::Logs)),
            Order::ForgetSites { cookies, storage, scope: Scope::All } => {
                let cookies = if *cookies { empty(Kind::Cookies) } else { Swept::default() };
                Some(if *storage { cookies.with(empty(Kind::Sites)) } else { cookies })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sites::keep;
    use crate::testing::Ground;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    fn cache(path: &str) -> Vec<Folder> {
        vec![Folder { kind: Kind::Cache, path: path.into(), only: None }]
    }

    fn sweep(ground: &Ground, parts: Vec<Folder>) -> Swept {
        let folders = Folders::new(&ground.0.join("profile"), parts).unwrap();
        folders.carry_out(&Order::EmptyCache, &Watch::default()).unwrap()
    }

    #[test]
    fn only_the_listed_folder_is_emptied() {
        let ground = Ground::new();
        ground.write("profile/cache/a.bin", 100);
        ground.write("profile/cache/deep/er/b.bin", 200);
        let kept = [ground.write("profile/odin.sqlite", 10), ground.write("profile/cache2/c.bin", 10), ground.write("cache/d.bin", 10)];
        let folders = Folders::new(&ground.0.join("profile"), cache("Cache")).unwrap();
        let watch = Watch::default();
        assert_eq!(folders.weigh(Kind::Cache, &watch), 300);
        assert_eq!((watch.files(), watch.bytes()), (2, 300));
        assert_eq!(folders.weigh(Kind::Sites, &watch), 0);
        assert_eq!(folders.carry_out(&Order::EmptyCache, &watch), Some(Swept { files: 2, bytes: 300, left: 0 }));
        assert_eq!(std::fs::read_dir(ground.0.join("profile/cache")).unwrap().count(), 0);
        assert!(kept.iter().all(|path| path.exists()));
        assert_eq!(sweep(&ground, cache("missing/folder")), Swept::default());
        assert_eq!(sweep(&ground, cache("odin.sqlite/under")), Swept::default());
    }

    #[test]
    fn a_junction_inside_is_neither_followed_nor_removed() {
        let ground = Ground::new();
        let outside = [ground.write("outside/precious.txt", 50), ground.write("outside/more/precious.txt", 50)];
        ground.write("profile/cache/a.bin", 100);
        let links = [ground.junction("profile/cache/link", &ground.0.join("outside")), ground.junction("profile/cache/deep/link", &ground.0.join("outside"))];
        let loop_back = ground.junction("profile/cache/loop", &ground.0.join("profile"));
        let folders = Folders::new(&ground.0.join("profile"), cache("cache")).unwrap();
        assert_eq!(folders.weigh(Kind::Cache, &Watch::default()), 100);
        assert_eq!(sweep(&ground, cache("cache")), Swept { files: 1, bytes: 100, left: 3 });
        assert!(outside.iter().chain(&links).chain([&loop_back]).all(|path| path.exists()));
    }

    #[test]
    fn a_listed_folder_that_leads_elsewhere_is_left_alone() {
        let ground = Ground::new();
        let precious = ground.write("outside/cache/precious.txt", 50);
        ground.write("profile/real/a.bin", 1);
        ground.junction("profile/direct", &ground.0.join("outside/cache"));
        ground.junction("profile/through", &ground.0.join("outside"));
        ground.junction("profile/other", &ground.0.join("profile/real"));
        for path in ["direct", "through/cache", "through\\cache", "other", "through/cache/precious.txt"] {
            assert_eq!(sweep(&ground, cache(path)), Swept { left: 1, ..Swept::default() }, "{path}");
            let folders = Folders::new(&ground.0.join("profile"), cache(path)).unwrap();
            assert_eq!(folders.weigh(Kind::Cache, &Watch::default()), 0, "{path}");
        }
        assert!(precious.exists() && ground.0.join("profile/real/a.bin").exists());
    }

    #[test]
    fn a_folder_swapped_for_a_junction_at_the_last_moment_protects_the_outside() {
        let ground = Ground::new();
        let precious = ground.write("outside/precious.txt", 50);
        std::fs::create_dir_all(ground.0.join("outside/empty")).unwrap();
        ground.junction("profile/cache/deep", &ground.0.join("outside"));
        let through = ground.0.join("profile/cache/deep");
        assert_eq!(remove_file(&through.join("precious.txt")).unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(remove_folder(&through.join("empty")).unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert!(remove_file(&through).is_err() && remove_folder(&through).is_err());
        assert!(precious.exists() && ground.0.join("outside/empty").exists() && through.exists());
    }

    #[test]
    fn a_profile_reached_through_a_junction_works() {
        let ground = Ground::new();
        ground.write("moved/cache/a.bin", 10);
        ground.junction("profile", &ground.0.join("moved"));
        assert_eq!(sweep(&ground, cache("cache")).files, 1);
        assert!(ground.0.join("moved/cache").exists());
    }

    #[test]
    fn files_in_use_and_protected_files_stay() {
        let ground = Ground::new();
        let used = ground.write("profile/cache/used.bin", 10);
        let shared = ground.write("profile/cache/deep/shared.bin", 10);
        let guarded = ground.write("profile/cache/read-only.bin", 10);
        ground.write("profile/cache/free.bin", 10);
        let mut rights = std::fs::metadata(&guarded).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&guarded, rights.clone()).unwrap();
        let locked = OpenOptions::new().read(true).share_mode(0).open(&used).unwrap();
        let open = std::fs::File::open(&shared).unwrap();
        assert_eq!(sweep(&ground, cache("cache")), Swept { files: 1, bytes: 10, left: 3 });
        assert!(used.exists() && shared.exists() && guarded.exists());
        drop((locked, open));
        assert_eq!(sweep(&ground, cache("cache")).files, 2);
        assert!(guarded.exists() && !shared.parent().unwrap().exists());
        #[expect(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        std::fs::set_permissions(&guarded, rights).unwrap();
    }

    #[test]
    fn long_paths_and_odd_names_are_handled() {
        let ground = Ground::new();
        let mut path = ground.0.join("profile").join("cache");
        for n in 0..12 {
            path.push(format!("{n}-{}", "x".repeat(60)));
        }
        std::fs::create_dir_all(&path).unwrap();
        assert!(path.as_os_str().len() > 700);
        for name in ["a.bin", "con", "ends with dot.", " space ", "ravens \u{1F426}"] {
            std::fs::write(path.join(name), [1; 10]).unwrap();
        }
        let near = ground.write("profile/cache/ends with dot", 10);
        let folders = Folders::new(&ground.0.join("profile"), cache("cache")).unwrap();
        assert_eq!(folders.weigh(Kind::Cache, &Watch::default()), 60);
        assert_eq!(sweep(&ground, cache("cache")), Swept { files: 6, bytes: 60, left: 0 });
        assert!(!near.exists());
        assert_eq!(std::fs::read_dir(ground.0.join("profile/cache")).unwrap().count(), 0);
    }

    #[test]
    fn a_second_name_of_an_outside_file_frees_nothing_and_hurts_nothing() {
        let ground = Ground::new();
        let outside = ground.write("outside/file.bin", 500);
        std::fs::create_dir_all(ground.0.join("profile/cache")).unwrap();
        std::fs::hard_link(&outside, ground.0.join("profile/cache/file.bin")).unwrap();
        assert_eq!(sweep(&ground, cache("cache")), Swept { files: 1, bytes: 0, left: 0 });
        assert_eq!(std::fs::read(&outside).unwrap().len(), 500);
    }

    #[test]
    fn places_outside_of_the_profile_are_refused() {
        let ground = Ground::new();
        ground.write("profile/a", 1);
        let profile = ground.0.join("profile");
        for path in ["", ".", "..", "../outside", "a/../..", "C:\\Windows", "C:x", "\\Windows", "/", "\\\\server\\share", "a:stream", "\\\\?\\C:\\x", "./a"] {
            assert!(Folders::new(&profile, cache(path)).is_err(), "{path}");
        }
        for bad in ["", "profile", "C:\\", "C:", "\\"] {
            assert!(Folders::new(Path::new(bad), cache("cache")).is_err(), "{bad}");
        }
        assert!(Folders::new(&profile.join("a"), cache("cache")).is_err());
        assert!(Folders::new(&profile.join("missing"), cache("cache")).is_err());
        for (one, other) in [("engine", "Engine/cache"), ("cache", "CACHE"), ("a/b/c", "a/b")] {
            let part = |path: &str, only| Folder { kind: Kind::Cache, path: path.into(), only };
            assert!(Folders::new(&profile, vec![part(one, None), part(other, None)]).is_err());
            assert!(Folders::new(&profile, vec![part(one, Some(is_crash_dump)), part(other, None)]).is_err());
            assert!(Folders::new(&profile, vec![part(one, Some(is_crash_dump)), part(other, Some(is_crash_report))]).is_ok());
        }
    }

    #[test]
    fn only_reports_and_dumps_leave_the_folder_of_crashes() {
        let ground = Ground::new();
        let part = |path: &str, only: fn(&str) -> bool| Folder { kind: Kind::Logs, path: path.into(), only: Some(only) };
        let gone = [
            ground.write("profile/logs/2026-12-31 04-24-10 page-crashed.txt", 10),
            ground.write("profile/logs/2026-12-31 04-24-10 page-crashed 2.txt", 10),
            ground.write("profile/dumps/deep/x.dmp", 10),
        ];
        let kept = [
            ground.write("profile/logs/my notes.txt", 10),
            ground.write("profile/logs/2026-12-31 04-24-10 page crashed.txt", 10),
            ground.write("profile/logs/2026-12-31 04-24-10 page-crashed.txt.bak", 10),
            ground.write("profile/logs/2026-12-31.txt", 10),
            ground.write("profile/dumps/deep/settings.dat", 10),
            ground.write("profile/dumps/.dmp", 10),
        ];
        std::fs::create_dir_all(ground.0.join("profile/dumps/empty")).unwrap();
        let folders = Folders::new(&ground.0.join("profile"), vec![part("logs", is_crash_report), part("dumps", is_crash_dump)]).unwrap();
        assert_eq!(folders.weigh(Kind::Logs, &Watch::default()), 30);
        assert_eq!(folders.carry_out(&Order::DeleteLogs, &Watch::default()), Some(Swept { files: 3, bytes: 30, left: 0 }));
        assert!(gone.iter().all(|path| !path.exists()) && kept.iter().all(|path| path.exists()));
        assert!(ground.0.join("profile/dumps/empty").exists());
        assert!(!is_crash_report("") && !is_crash_report("ééééééééééééééé.txt") && !is_crash_report("2026-12-31 04-24-10 .txt"));
    }

    #[test]
    fn site_data_goes_as_a_whole_only_when_no_site_is_kept() {
        let ground = Ground::new();
        let cookies = ground.write("profile/engine/cookies.json", 10);
        let storage = ground.write("profile/engine/storage/a.db", 20);
        let part = |kind, path: &str| Folder { kind, path: path.into(), only: None };
        let parts = vec![part(Kind::Cookies, "engine/cookies.json"), part(Kind::Sites, "engine/storage")];
        let folders = Folders::new(&ground.0.join("profile"), parts).unwrap();
        let watch = Watch::default();
        let order = |cookies, storage, scope| Order::ForgetSites { cookies, storage, scope };
        let kept = keep(&[], "kept.com", true).unwrap().1;
        assert_eq!(folders.carry_out(&order(true, true, Scope::new(None, &kept, [])), &watch), None);
        assert_eq!(folders.carry_out(&order(true, true, Scope::new(Some(0), &[], [])), &watch), None);
        assert_eq!(folders.carry_out(&Order::ForgetHistory { since: None }, &watch), None);
        assert_eq!(folders.carry_out(&order(false, false, Scope::All), &watch), Some(Swept::default()));
        assert!(cookies.exists() && storage.exists());
        assert_eq!(folders.carry_out(&order(true, false, Scope::All), &watch), Some(Swept { files: 1, bytes: 10, left: 0 }));
        assert!(!cookies.exists() && storage.exists());
        assert_eq!(folders.carry_out(&order(true, true, Scope::All), &watch), Some(Swept { files: 1, bytes: 20, left: 0 }));
    }

    #[test]
    fn cancelling_stops_the_cleaning() {
        let ground = Ground::new();
        let path = ground.write("profile/cache/a.bin", 10);
        std::fs::create_dir_all(ground.0.join("profile/cache/empty")).unwrap();
        let folders = Folders::new(&ground.0.join("profile"), cache("cache")).unwrap();
        let watch = Watch::default();
        watch.cancel();
        assert_eq!(folders.carry_out(&Order::EmptyCache, &watch), Some(Swept::default()));
        assert!(path.exists() && ground.0.join("profile/cache/empty").exists());
    }
}

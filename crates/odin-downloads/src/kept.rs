use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

const LARGEST: u64 = 16 * 1024 * 1024;
const TRIES: usize = 5;

pub(crate) struct Kept {
    path: PathBuf,
    readable: bool,
}

fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..TRIES {
        match act() {
            Err(error) if error.kind() != ErrorKind::NotFound => thread::sleep(Duration::from_millis(25)),
            done => return done,
        }
    }
    act()
}

impl Kept {
    pub fn open<T: DeserializeOwned>(path: PathBuf) -> (Self, Option<T>) {
        let read = patiently(|| {
            let mut bytes = Vec::new();
            File::open(&path)?.take(LARGEST + 1).read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        let (found, readable) = match read {
            Ok(bytes) => {
                let found = (bytes.len() as u64 <= LARGEST).then(|| serde_json::from_slice(&bytes).ok()).flatten();
                let aside = found.is_some() || patiently(|| fs::rename(&path, path.with_extension("damaged"))).is_ok();
                (found, aside)
            }
            Err(error) => (None, error.kind() == ErrorKind::NotFound),
        };
        (Self { path, readable }, found)
    }

    pub fn save<T: Serialize>(&self, value: &T) -> io::Result<()> {
        if !self.readable {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let bytes = serde_json::to_vec(value)?;
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let fresh = self.path.with_extension("new");
        let mut file = File::create(&fresh)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        patiently(|| fs::rename(&fresh, &self.path))
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_list_that_cannot_be_read_is_not_written_over() {
        let folder = Folder::new("held");
        let path = folder.join("list.json");
        Kept::open::<Vec<u32>>(path.clone()).0.save(&[1, 2]).unwrap();
        let held = File::options().read(true).share_mode(0).open(&path).unwrap();
        let (kept, found) = Kept::open::<Vec<u32>>(path.clone());
        assert_eq!(found, None);
        drop(held);
        assert!(kept.save(&[3]).is_err());
        assert_eq!(Kept::open::<Vec<u32>>(path).1, Some(vec![1, 2]));
        assert_eq!(folder.names(), ["list.json"]);
    }
}

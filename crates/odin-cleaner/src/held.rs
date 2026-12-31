use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo,
    GetFileInformationByHandle, GetFinalPathNameByHandleW, SetFileInformationByHandle,
};

const LONGEST_PATH: usize = 32_768;
const UNIX_EPOCH: i128 = 116_444_736_000_000_000;

pub(crate) struct Held {
    file: File,
    facts: BY_HANDLE_FILE_INFORMATION,
}

fn wide(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

impl Held {
    fn open(path: &Path, access: u32, share: u32) -> Result<Self> {
        let file = OpenOptions::new()
            .access_mode(access)
            .share_mode(share)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let mut facts = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut facts) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(Self { file, facts })
    }

    pub fn look(path: &Path) -> Result<Self> {
        Self::open(path, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
    }

    pub fn alone(path: &Path) -> Result<Self> {
        Self::open(path, FILE_READ_ATTRIBUTES | DELETE, 0)
    }

    pub fn is_reparse_point(&self) -> bool {
        self.facts.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    pub fn is_folder(&self) -> bool {
        self.facts.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0
    }

    pub fn is_regular_file(&self) -> bool {
        self.file.metadata().is_ok_and(|data| data.is_file())
    }

    pub fn bytes(&self) -> u64 {
        wide(self.facts.nFileSizeHigh, self.facts.nFileSizeLow)
    }

    pub fn bytes_freed(&self) -> u64 {
        if self.facts.nNumberOfLinks > 1 { 0 } else { self.bytes() }
    }

    pub fn stamp(&self) -> String {
        let written = wide(self.facts.ftLastWriteTime.dwHighDateTime, self.facts.ftLastWriteTime.dwLowDateTime);
        let nanoseconds = (i128::from(written) - UNIX_EPOCH) * 100;
        format!("{nanoseconds}:{}:{}", self.facts.dwVolumeSerialNumber, wide(self.facts.nFileIndexHigh, self.facts.nFileIndexLow))
    }

    pub fn place(&self) -> Result<PathBuf> {
        let mut name = vec![0_u16; 512];
        loop {
            let length = unsafe { GetFinalPathNameByHandleW(self.file.as_raw_handle(), name.as_mut_ptr(), name.len() as u32, 0) } as usize;
            match length {
                0 => return Err(Error::last_os_error()),
                _ if length < name.len() => return Ok(OsString::from_wide(&name[..length]).into()),
                _ if length <= LONGEST_PATH && name.len() < LONGEST_PATH => name.resize(LONGEST_PATH, 0),
                _ => return Err(ErrorKind::InvalidFilename.into()),
            }
        }
    }

    pub fn delete(self) -> Result<()> {
        let order = FILE_DISPOSITION_INFO { DeleteFile: true };
        let done = unsafe {
            SetFileInformationByHandle(self.file.as_raw_handle(), FileDispositionInfo, (&raw const order).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32)
        };
        if done == 0 { Err(Error::last_os_error()) } else { Ok(()) }
    }
}

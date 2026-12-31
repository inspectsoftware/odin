use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::{Command, ExitCode};

use odin_downloads::Trouble;

use crate::system;

const FILE: &str = "--open-file";
const LINK: &str = "--open-link";
const MISSING: u8 = 2;
const CANNOT_OPEN: u8 = 3;

pub fn serve(mut arguments: impl Iterator<Item = OsString>) -> Option<ExitCode> {
    let (order, target) = (arguments.next()?, arguments.next()?);
    let opened = match order.to_str()? {
        FILE => odin_downloads::open_file(Path::new(&target)),
        LINK => odin_downloads::open_link(target.to_str()?),
        _ => return None,
    };
    Some(match opened {
        Ok(()) => ExitCode::SUCCESS,
        Err(Trouble::Missing) => MISSING.into(),
        Err(Trouble::CannotOpen) => CANNOT_OPEN.into(),
    })
}

fn open(order: &str, target: &OsStr) -> Result<(), Trouble> {
    let program = std::env::current_exe().map_err(|_| Trouble::CannotOpen)?;
    let mut helper = Command::new(program);
    helper.arg(order).arg(target);
    system::let_others_come_forward();
    let ended = system::start_apart(helper).and_then(|mut helper| helper.wait()).map_err(|_| Trouble::CannotOpen)?;
    match ended.code() {
        Some(0) => Ok(()),
        Some(code) if code == i32::from(MISSING) => Err(Trouble::Missing),
        _ => Err(Trouble::CannotOpen),
    }
}

pub fn open_file(path: &Path) -> Result<(), Trouble> {
    open(FILE, path.as_os_str())
}

pub fn open_link(url: &str) -> Result<(), Trouble> {
    open(LINK, url.as_ref())
}

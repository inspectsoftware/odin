use std::path::{Path, PathBuf};

use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, Result};

use crate::com::Com;

pub const TASKS: [(&str, &str); 4] = [
    ("--new-tab", "New tab"),
    ("--new-window", "New window"),
    ("--new-private", "New private window"),
    ("--clean", "Clear history"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub title: String,
    pub arguments: String,
    pub icon: PathBuf,
}

fn link(program: &Path, task: &Task) -> Result<IShellLinkW> {
    let title = HSTRING::from(&task.title);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program))?;
        link.SetArguments(&HSTRING::from(&task.arguments))?;
        link.SetIconLocation(&HSTRING::from(task.icon.as_path()), 0)?;
        link.SetDescription(&title)?;
        let properties: IPropertyStore = link.cast()?;
        properties.SetValue(&PKEY_Title, &PROPVARIANT::from(task.title.as_str()))?;
        properties.Commit()?;
        Ok(link)
    }
}

fn links(program: &Path, tasks: &[Task]) -> Result<IObjectCollection> {
    unsafe {
        let all: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for task in tasks {
            all.AddObject(&link(program, task)?)?;
        }
        Ok(all)
    }
}

pub fn set_tasks(app_id: Option<&str>, tasks: &[Task]) -> Result<()> {
    let _com = Com::enter(COINIT_APARTMENTTHREADED);
    let tasks = links(&std::env::current_exe()?, tasks)?;
    unsafe {
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        if let Some(id) = app_id {
            list.SetAppID(&HSTRING::from(id))?;
        }
        let mut slots = 0;
        let _removed: IObjectArray = list.BeginList(&mut slots)?;
        if tasks.GetCount()? > 0 {
            list.AddUserTasks(&tasks)?;
        }
        list.CommitList()
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn a_task_becomes_a_link_to_the_program() {
        let _com = Com::enter(COINIT_APARTMENTTHREADED);
        let program = std::env::current_exe().unwrap();
        let tasks =
            TASKS.map(|(arguments, title)| Task { title: title.into(), arguments: arguments.into(), icon: program.clone() });
        let all = links(&program, &tasks).unwrap();
        assert_eq!(unsafe { all.GetCount() }.unwrap(), 4);
        for (index, task) in (0..).zip(&tasks) {
            let link: IShellLinkW = unsafe { all.GetAt(index) }.unwrap();
            let (mut arguments, mut icon, mut place) = ([0; 260], [0; 1024], 7);
            unsafe { link.GetArguments(&mut arguments) }.unwrap();
            unsafe { link.GetIconLocation(&mut icon, &mut place) }.unwrap();
            let read = |text: &[u16]| String::from_utf16_lossy(text.split(|sign| *sign == 0).next().unwrap());
            assert_eq!((read(&arguments), read(&icon), place), (task.arguments.clone(), program.display().to_string(), 0));
            let title = unsafe { link.cast::<IPropertyStore>().unwrap().GetValue(&PKEY_Title) }.unwrap();
            assert_eq!(title.to_string(), task.title);
        }
    }

    #[test]
    fn strange_tasks_are_no_reason_to_panic() {
        let _com = Com::enter(COINIT_APARTMENTTHREADED);
        for text in ["", "\0", &"я".repeat(100_000)] {
            let task = Task { title: text.into(), arguments: text.into(), icon: text.into() };
            let _ = link(Path::new(text), &task);
        }
    }
}

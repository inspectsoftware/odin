use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::address::{host_of, is_page};
use crate::clock::{Words, day_name, now};
use crate::spaces::{Workspaces, cut};
use crate::tabs::Tab;
use crate::transfer::{self, TABS};
use crate::{file, spaces};

const VERSION: u32 = 1;
const BYTES: u64 = 200_000_000;
const EARLIER: usize = 50;
pub const NAME: usize = 80;
pub const TITLE: usize = 300;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Space {
    pub name: String,
    pub icon: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct KeptTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub workspace: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct KeptWindow {
    pub workspaces: Vec<Space>,
    pub workspace: usize,
    pub active: usize,
    pub tabs: Vec<KeptTab>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Window,
    All,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct TabSet {
    pub id: u64,
    pub name: String,
    pub time: u64,
    pub scope: Scope,
    pub windows: Vec<KeptWindow>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Group<'a> {
    pub window: usize,
    pub workspace: &'a str,
    pub tabs: Vec<&'a KeptTab>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NothingToSave,
    NotWritten,
    TooBig,
    Unreadable,
    Foreign,
    NoPages,
    TooManyTabs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    Fine,
    CopyUsed,
    StartedAgain,
    Unusable,
}

#[derive(Default, Deserialize, Serialize)]
struct Book {
    version: u32,
    saved: Vec<TabSet>,
    earlier: Vec<TabSet>,
}

pub struct Kept {
    file: PathBuf,
    book: Book,
    usable: bool,
    worth_a_copy: bool,
    unwritten: bool,
}

pub struct Search(Vec<String>);

enum Look {
    Fine(Book),
    Missing,
    Damaged,
    Unusable,
}

impl Opened {
    #[cfg(test)]
    pub const ALL: [Self; 4] = [Self::Fine, Self::CopyUsed, Self::StartedAgain, Self::Unusable];

    pub fn text(self) -> Option<&'static str> {
        match self {
            Self::Fine => None,
            Self::CopyUsed => Some("The list of saved tabs could not be read. Odin opened its last copy."),
            Self::StartedAgain => Some("The list of saved tabs was damaged. Odin kept the damaged file and started a new list."),
            Self::Unusable => Some("The list of saved tabs could not be opened, so changes to it will not be kept."),
        }
    }
}

impl Trouble {
    #[cfg(test)]
    pub const ALL: [Self; 7] =
        [Self::NothingToSave, Self::NotWritten, Self::TooBig, Self::Unreadable, Self::Foreign, Self::NoPages, Self::TooManyTabs];

    pub fn text(self) -> &'static str {
        match self {
            Self::NothingToSave => "There is nothing to save: open a page first.",
            Self::NotWritten => "The file could not be written.",
            Self::TooBig => "This file is too big to be a list of tabs.",
            Self::Unreadable => "This file could not be read.",
            Self::Foreign => "This file was not exported from Odin.",
            Self::NoPages => "There are no web pages in this file.",
            Self::TooManyTabs => "There are more than {n} tabs in this file.",
        }
    }

    pub fn message(self, t: fn(&'static str) -> &'static str) -> String {
        t(self.text()).replace("{n}", &TABS.to_string())
    }
}

impl KeptTab {
    pub fn workspace_id(&self) -> u32 {
        u32::try_from(self.workspace).unwrap_or(0).saturating_add(1)
    }
}

impl KeptWindow {
    pub fn of<T: Tab>(workspaces: &Workspaces, tabs: &[T], active: u64, t: fn(&'static str) -> &'static str) -> Option<Self> {
        let place = |id| workspaces.place(id).unwrap_or(0);
        let kept: Vec<&T> = tabs.iter().filter(|tab| is_page(tab.address())).collect();
        let window = Self {
            workspaces: workspaces.list().iter().map(|one| Space { name: one.shown(t).into(), icon: one.icon.clone() }).collect(),
            workspace: place(workspaces.current()),
            active: kept.iter().position(|tab| tab.id() == active).unwrap_or(0),
            tabs: kept
                .into_iter()
                .map(|tab| KeptTab {
                    url: tab.address().into(),
                    title: cut(tab.title(), TITLE),
                    pinned: tab.pinned(),
                    workspace: place(tab.workspace()),
                })
                .collect(),
        };
        (!window.tabs.is_empty()).then_some(window)
    }

    pub fn workspaces(&self) -> Workspaces {
        Workspaces::from_names(self.workspaces.iter().map(|space| (space.name.clone(), space.icon.clone())), self.workspace)
    }

    fn mend(&mut self) {
        self.tabs.retain(|tab| is_page(&tab.url));
        if self.workspaces.is_empty() {
            self.workspaces.push(Space { name: spaces::UNNAMED.into(), icon: spaces::icon_or_plain("") });
        }
        for tab in &mut self.tabs {
            tab.workspace = within(tab.workspace, self.workspaces.len());
        }
        self.workspace = within(self.workspace, self.workspaces.len());
        self.active = within(self.active, self.tabs.len());
    }
}

pub fn within(place: usize, length: usize) -> usize {
    if place < length { place } else { 0 }
}

impl TabSet {
    pub fn tabs(&self) -> impl Iterator<Item = &KeptTab> {
        self.windows.iter().flat_map(|window| &window.tabs)
    }

    pub fn sites(&self, most: usize) -> Vec<String> {
        let mut sites = Vec::new();
        for host in self.tabs().filter_map(|tab| host_of(&tab.url)) {
            if sites.len() == most {
                break;
            }
            if !sites.contains(&host) {
                sites.push(host);
            }
        }
        sites
    }

    pub fn groups(&self) -> Vec<Group<'_>> {
        let mut groups = Vec::new();
        for (index, window) in self.windows.iter().enumerate() {
            for (place, space) in window.workspaces.iter().enumerate() {
                let tabs: Vec<_> = window.tabs.iter().filter(|tab| tab.workspace == place).collect();
                if !tabs.is_empty() {
                    groups.push(Group { window: index, workspace: &space.name, tabs });
                }
            }
        }
        groups
    }

    fn same_pages(&self, windows: &[KeptWindow]) -> bool {
        self.windows.len() == windows.len()
            && self.windows.iter().zip(windows).all(|(a, b)| a.tabs.iter().map(|tab| &tab.url).eq(b.tabs.iter().map(|tab| &tab.url)))
    }

    pub fn export_name(&self, words: Words) -> String {
        let name = if self.name.is_empty() { day_name(self.time, words) } else { self.name.clone() };
        transfer::file_name(&name)
    }

    pub fn export(&self, path: &Path) -> Result<(), Trouble> {
        fs::write(path, transfer::export(self)).map_err(|_| Trouble::NotWritten)
    }
}

impl Search {
    pub fn new(text: &str) -> Self {
        Self(text.to_lowercase().split_whitespace().map(str::to_owned).collect())
    }

    pub fn fits(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.0.iter().all(|word| text.contains(word))
    }

    pub fn fits_tab(&self, tab: &KeptTab) -> bool {
        self.fits(&format!("{} {}", tab.title, tab.url))
    }

    pub fn fits_set(&self, title: &str, set: &TabSet) -> bool {
        self.fits(title) || set.tabs().any(|tab| self.fits_tab(tab))
    }
}

fn look(path: &Path) -> Look {
    let bytes = match file::read(path, BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Look::Missing,
        Err(_) => return Look::Unusable,
    };
    #[derive(Deserialize)]
    struct Age {
        version: u32,
    }
    match serde_json::from_slice::<Age>(&bytes) {
        Ok(Age { version }) if version > VERSION => Look::Unusable,
        Ok(_) => serde_json::from_slice(&bytes).map_or(Look::Damaged, |book| Look::Fine(mended(book))),
        Err(_) => Look::Damaged,
    }
}

fn mended(mut book: Book) -> Book {
    for list in [&mut book.saved, &mut book.earlier] {
        for set in list.iter_mut() {
            set.windows.iter_mut().for_each(KeptWindow::mend);
            set.windows.retain(|window| !window.tabs.is_empty());
        }
        list.retain(|set| !set.windows.is_empty());
    }
    book
}

impl Kept {
    pub fn open(folder: &Path) -> (Self, Opened) {
        let file = folder.join("saved-tabs.json");
        let found = match look(&file) {
            Look::Damaged if file::set_aside(&file).is_err() => Look::Unusable,
            found => found,
        };
        let (book, opened) = match found {
            Look::Fine(book) => (book, Opened::Fine),
            Look::Unusable => (Book::default(), Opened::Unusable),
            Look::Missing | Look::Damaged => match (look(&file::beside(&file, ".bak")), found) {
                (Look::Fine(book), _) => (book, Opened::CopyUsed),
                (_, Look::Damaged) => (Book::default(), Opened::StartedAgain),
                _ => (Book::default(), Opened::Fine),
            },
        };
        (Self { file, book, usable: opened != Opened::Unusable, worth_a_copy: opened == Opened::Fine, unwritten: false }, opened)
    }

    pub fn saved(&self) -> &[TabSet] {
        &self.book.saved
    }

    pub fn earlier(&self) -> &[TabSet] {
        &self.book.earlier
    }

    pub fn get(&self, id: u64) -> Option<&TabSet> {
        self.book.saved.iter().chain(&self.book.earlier).find(|set| set.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut TabSet> {
        self.book.saved.iter_mut().chain(&mut self.book.earlier).find(|set| set.id == id)
    }

    fn free_id(&self) -> u64 {
        let mut id = now();
        while self.get(id).is_some() {
            id += 1;
        }
        id
    }

    pub fn write(&mut self) -> Result<(), Trouble> {
        if self.usable && self.worth_a_copy {
            let _ = fs::copy(&self.file, file::beside(&self.file, ".bak"));
        }
        self.write_without_copy()
    }

    pub fn write_the_rest(&mut self) {
        if self.unwritten {
            let _ = self.write();
        }
    }

    fn write_without_copy(&mut self) -> Result<(), Trouble> {
        self.unwritten = true;
        self.book.version = VERSION;
        let bytes = serde_json::to_vec(&self.book).ok().filter(|bytes| self.usable && bytes.len() as u64 <= BYTES);
        bytes.and_then(|bytes| file::write(&self.file, &bytes).ok()).ok_or(Trouble::NotWritten)?;
        self.worth_a_copy = true;
        self.unwritten = false;
        Ok(())
    }

    fn write_for_good(&mut self) -> Result<(), Trouble> {
        if !self.usable {
            return Err(Trouble::NotWritten);
        }
        self.worth_a_copy = false;
        let written = self.write_without_copy();
        match fs::remove_file(file::beside(&self.file, ".bak")) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(Trouble::NotWritten),
            _ => written,
        }
    }

    pub(crate) fn add(&mut self, set: TabSet) -> Result<u64, Trouble> {
        let id = self.free_id();
        self.book.saved.insert(0, TabSet { id, ..set });
        self.write().map(|()| id)
    }

    pub fn save(&mut self, windows: Vec<KeptWindow>, name: &str, scope: Scope, words: Words) -> Result<u64, Trouble> {
        if windows.is_empty() {
            return Err(Trouble::NothingToSave);
        }
        let time = now();
        self.add(TabSet { id: 0, name: named(name, time, words), time, scope, windows })
    }

    pub fn rename(&mut self, id: u64, name: &str) -> Result<(), Trouble> {
        let name = cut(name, NAME);
        match self.get_mut(id) {
            Some(set) if !name.is_empty() => set.name = name,
            _ => return Ok(()),
        }
        self.write()
    }

    pub fn replace(&mut self, id: u64, windows: Vec<KeptWindow>) -> Result<(), Trouble> {
        if windows.is_empty() {
            return Err(Trouble::NothingToSave);
        }
        let Some(set) = self.get_mut(id) else {
            return Ok(());
        };
        set.windows = windows;
        set.time = now();
        self.write()
    }

    pub fn keep(&mut self, id: u64, name: &str, words: Words) -> Result<(), Trouble> {
        let Some(place) = self.book.earlier.iter().position(|set| set.id == id) else {
            return Ok(());
        };
        let set = self.book.earlier.remove(place);
        self.book.saved.insert(0, TabSet { name: named(name, now(), words), ..set });
        self.write()
    }

    pub fn remove(&mut self, id: u64) -> Result<(), Trouble> {
        if self.get(id).is_none() {
            return Ok(());
        }
        self.book.saved.retain(|set| set.id != id);
        self.book.earlier.retain(|set| set.id != id);
        self.write_for_good()
    }

    pub fn put_away(&mut self, windows: Vec<KeptWindow>, time: u64, most: usize) -> Result<(), Trouble> {
        if windows.is_empty() {
            return Ok(());
        }
        let id = self.free_id();
        self.book.earlier.retain(|set| !set.same_pages(&windows));
        self.book.earlier.insert(0, TabSet { id, name: String::new(), time, scope: Scope::All, windows });
        self.book.earlier.truncate(most.min(EARLIER));
        self.write()
    }

    pub fn keep_earlier(&mut self, most: usize) -> Result<(), Trouble> {
        if self.book.earlier.len() <= most.min(EARLIER) {
            return Ok(());
        }
        self.book.earlier.truncate(most.min(EARLIER));
        self.write_for_good()
    }

    pub fn forget_earlier(&mut self) -> Result<(), Trouble> {
        self.book.earlier.clear();
        self.write_for_good()
    }

    pub fn import(&mut self, path: &Path, words: Words) -> Result<u64, Trouble> {
        self.add(transfer::import(path, words)?)
    }
}

pub fn named(name: &str, time: u64, words: Words) -> String {
    let name = cut(name, NAME);
    if name.is_empty() { day_name(time, words) } else { name }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::file::Folder;
    use crate::tabs::tests::page;

    pub const WORDS: Words = Words { language: "en", clock_24h: true, t: |text| text };

    pub fn window(addresses: &[&str]) -> Vec<KeptWindow> {
        let tabs: Vec<_> = addresses.iter().zip(1..).map(|(address, id)| page(id, 1, address)).collect();
        KeptWindow::of(&Workspaces::default(), &tabs, 1, |text| text).into_iter().collect()
    }

    #[test]
    fn a_window_is_packed_without_pages_of_odin() {
        let mut spaces = Workspaces::default();
        let mut tabs = vec![page(1, 1, "odin://settings"), page(2, 2, "https://a.example/"), page(3, 9, "file:///C:/a.html"), page(4, 1, "about:blank"), page(5, 1, "")];
        tabs[1].title = "ж".repeat(400);
        spaces.tab_shown(&tabs[1]);
        let kept = KeptWindow::of(&spaces, &tabs, 3, |text| if text == "Work" { "Работа" } else { text }).unwrap();
        assert_eq!((kept.workspace, kept.active, kept.tabs.len()), (1, 1, 2));
        assert_eq!((kept.tabs[0].workspace, kept.tabs[1].workspace), (1, 0));
        assert_eq!(kept.tabs[0].title.chars().count(), TITLE);
        assert_eq!(kept.workspaces[1], Space { name: "Работа".into(), icon: "briefcase".into() });
        let again = kept.workspaces();
        assert_eq!((again.current(), again.list().len(), kept.tabs[0].workspace_id()), (2, 2, 2));
        assert_eq!(KeptWindow::of(&spaces, &tabs[..1], 1, |text| text), None);
    }

    #[test]
    fn sets_live_through_a_restart() {
        let folder = Folder::new("sets");
        let (mut kept, opened) = Kept::open(&folder.0);
        assert_eq!(opened, Opened::Fine);
        assert_eq!(kept.save(Vec::new(), "x", Scope::Window, WORDS), Err(Trouble::NothingToSave));
        let first = kept.save(window(&["https://a.example/"]), "  Research ", Scope::Window, WORDS).unwrap();
        let second = kept.save(window(&["https://b.example/"]), "", Scope::All, WORDS).unwrap();
        assert_ne!(first, second);
        kept.rename(first, "Trip").unwrap();
        kept.rename(first, "  ").unwrap();
        kept.rename(404, "x").unwrap();
        kept.replace(first, window(&["https://a.example/", "https://c.example/"])).unwrap();
        let (kept, opened) = Kept::open(&folder.0);
        assert_eq!(opened, Opened::Fine);
        assert_eq!(kept.saved().iter().map(|set| set.id).collect::<Vec<_>>(), [second, first]);
        assert_eq!((kept.get(first).unwrap().name.as_str(), kept.get(first).unwrap().tabs().count()), ("Trip", 2));
        assert!(!kept.get(second).unwrap().name.is_empty());
    }

    #[test]
    fn earlier_sessions_are_few_and_different() {
        let folder = Folder::new("earlier");
        let (mut kept, _) = Kept::open(&folder.0);
        for (time, address) in ["https://a.example/", "https://b.example/", "https://a.example/", "https://c.example/"].iter().enumerate() {
            kept.put_away(window(&[address]), time as u64, 10).unwrap();
        }
        assert_eq!(kept.earlier().iter().map(|set| set.time).collect::<Vec<_>>(), [3, 2, 1]);
        let id = kept.earlier()[1].id;
        kept.keep(id, "Good one", WORDS).unwrap();
        assert_eq!((kept.saved()[0].id, kept.earlier().len()), (id, 2));
        kept.keep_earlier(1).unwrap();
        assert_eq!(kept.earlier().len(), 1);
        kept.write().unwrap();
        kept.forget_earlier().unwrap();
        assert_eq!((kept.earlier().len(), kept.saved().len()), (0, 1));
        assert_eq!(folder.names(), ["saved-tabs.json"]);
    }

    #[test]
    fn what_is_deleted_leaves_no_copy() {
        let folder = Folder::new("deleted");
        let (mut kept, _) = Kept::open(&folder.0);
        let id = kept.save(window(&["https://secret.example/"]), "a", Scope::Window, WORDS).unwrap();
        kept.save(window(&["https://b.example/"]), "b", Scope::Window, WORDS).unwrap();
        assert_eq!(folder.names(), ["saved-tabs.json", "saved-tabs.json.bak"]);
        kept.remove(id).unwrap();
        assert_eq!(folder.names(), ["saved-tabs.json"]);
        assert!(!fs::read_to_string(folder.0.join("saved-tabs.json")).unwrap().contains("secret"));
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_the_copy_is_used() {
        let folder = Folder::new("damaged");
        let file = folder.0.join("saved-tabs.json");
        let (mut kept, _) = Kept::open(&folder.0);
        kept.save(window(&["https://a.example/"]), "a", Scope::Window, WORDS).unwrap();
        kept.save(window(&["https://b.example/"]), "b", Scope::Window, WORDS).unwrap();
        fs::write(&file, [0_u8; 4096]).unwrap();
        let (mut kept, opened) = Kept::open(&folder.0);
        assert_eq!((opened, kept.saved().len()), (Opened::CopyUsed, 1));
        assert!(folder.names().iter().any(|name| name.contains(".damaged-")));
        kept.save(window(&["https://c.example/"]), "c", Scope::Window, WORDS).unwrap();
        assert_eq!(Kept::open(&folder.0).0.saved().len(), 2);

        fs::write(&file, "{}").unwrap();
        fs::write(folder.0.join("saved-tabs.json.bak"), "[").unwrap();
        assert_eq!(Kept::open(&folder.0).1, Opened::StartedAgain);
    }

    #[test]
    fn what_could_not_be_written_is_written_at_the_end() {
        let folder = Folder::new("late");
        let file = folder.0.join("saved-tabs.json");
        let (mut kept, _) = Kept::open(&folder.0);
        fs::create_dir(&file).unwrap();
        assert_eq!(kept.save(window(&["https://a.example/"]), "a", Scope::Window, WORDS), Err(Trouble::NotWritten));
        assert_eq!(kept.rename(404, "x"), Ok(()));
        fs::remove_dir(&file).unwrap();
        kept.write_the_rest();
        assert_eq!(Kept::open(&folder.0).0.saved().len(), 1);
    }

    #[test]
    fn a_file_of_a_newer_odin_is_left_alone() {
        let folder = Folder::new("newer");
        let file = folder.0.join("saved-tabs.json");
        fs::write(&file, r#"{"version":2,"other":true}"#).unwrap();
        let (mut kept, opened) = Kept::open(&folder.0);
        assert_eq!(opened, Opened::Unusable);
        assert_eq!(kept.save(window(&["https://a.example/"]), "a", Scope::Window, WORDS), Err(Trouble::NotWritten));
        assert_eq!(kept.forget_earlier(), Err(Trouble::NotWritten));
        assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"version":2,"other":true}"#);
        assert_eq!(folder.names(), ["saved-tabs.json"]);
    }

    #[test]
    fn places_that_do_not_exist_are_mended() {
        let folder = Folder::new("mended");
        let tab = |url: &str| format!(r#"{{"url":"{url}","title":"","pinned":false,"workspace":99}}"#);
        let set = |tabs: &str| format!(r#"{{"id":1,"name":"","time":1,"scope":"all","windows":[{{"workspaces":[],"workspace":7,"active":9,"tabs":[{tabs}]}}]}}"#);
        let text = format!(r#"{{"version":1,"saved":[{},{}],"earlier":[]}}"#, set(&[tab("https://a.example/"), tab("javascript:alert(1)")].join(",")), set(&tab("odin://settings")));
        fs::write(folder.0.join("saved-tabs.json"), text).unwrap();
        let (kept, opened) = Kept::open(&folder.0);
        assert_eq!((opened, kept.saved().len()), (Opened::Fine, 1));
        let set = &kept.saved()[0];
        assert_eq!(set.groups(), [Group { window: 0, workspace: "Workspace", tabs: vec![&set.windows[0].tabs[0]] }]);
        assert_eq!((set.windows[0].active, set.sites(5)), (0, vec!["a.example".to_owned()]));
    }

    #[test]
    fn a_set_is_found_by_its_name_or_by_a_page() {
        let set = TabSet { id: 1, name: "Trip".into(), time: 0, scope: Scope::Window, windows: window(&["https://fjord.example/"]) };
        let found = |text: &str| Search::new(text).fits_set(&set.name, &set);
        assert!(found("") && found("TRIP") && found("example  page"));
        assert!(!found("trip fjord") && !found("zzz"));
    }
}

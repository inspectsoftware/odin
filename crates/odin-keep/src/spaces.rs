use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::tabs::{Tab, in_workspace, wrap};

const READY: [(u32, &str, &str); 2] = [(1, "Personal", "house"), (2, "Work", "briefcase")];
pub const UNNAMED: &str = "Workspace";
const PLAIN_ICON: &str = "folder";
const NAME: usize = 40;
const HIGHEST: u32 = u32::MAX / 2;

#[cfg(test)]
pub const TEXTS: [&str; 3] = [READY[0].1, READY[1].1, UNNAMED];

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Workspace {
    pub id: u32,
    pub name: String,
    pub icon: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Tab(u64),
    NewTab(u32),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Removal {
    pub close: Vec<u64>,
    pub next: Option<Next>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(from = "Saved")]
pub struct Workspaces {
    list: Vec<Workspace>,
    current: u32,
    newest: u32,
    #[serde(skip)]
    last: HashMap<u32, u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Saved {
    list: Vec<Workspace>,
    current: u32,
    newest: u32,
}

impl From<Saved> for Workspaces {
    fn from(saved: Saved) -> Self {
        let mut known = HashSet::new();
        let list: Vec<Workspace> = saved
            .list
            .into_iter()
            .filter(|workspace| workspace.id <= HIGHEST && known.insert(workspace.id))
            .map(|workspace| Workspace { id: workspace.id, name: name_or(&workspace.name, UNNAMED), icon: icon_or_plain(&workspace.icon) })
            .collect();
        let Some(first) = list.first().map(|workspace| workspace.id) else {
            return Self::default();
        };
        Self {
            current: if known.contains(&saved.current) { saved.current } else { first },
            newest: list.iter().map(|workspace| workspace.id).fold(saved.newest.min(HIGHEST), u32::max),
            list,
            last: HashMap::new(),
        }
    }
}

impl Default for Workspaces {
    fn default() -> Self {
        let list = READY.map(|(id, name, icon)| Workspace { id, name: name.into(), icon: icon.into() });
        Self { list: list.into(), current: 1, newest: 2, last: HashMap::new() }
    }
}

pub fn cut(text: &str, length: usize) -> String {
    text.trim().chars().take(length).collect()
}

pub fn name_or(name: &str, other: &str) -> String {
    let name = cut(name, NAME);
    if name.is_empty() { other.into() } else { name }
}

pub fn icon_or_plain(icon: &str) -> String {
    let fine = (1..=40).contains(&icon.len()) && icon.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'));
    if fine { icon } else { PLAIN_ICON }.into()
}

impl Workspace {
    pub fn shown(&self, t: fn(&'static str) -> &'static str) -> &str {
        READY.iter().find(|(id, name, _)| *id == self.id && *name == self.name).map_or(&self.name, |(_, name, _)| t(name))
    }
}

impl Workspaces {
    pub fn list(&self) -> &[Workspace] {
        &self.list
    }

    pub fn current(&self) -> u32 {
        self.current
    }

    pub fn place(&self, id: u32) -> Option<usize> {
        self.list.iter().position(|workspace| workspace.id == id)
    }

    pub fn known_or_current(&self, id: u32) -> u32 {
        if self.place(id).is_some() { id } else { self.current }
    }

    pub fn tab_shown<T: Tab>(&mut self, tab: &T) {
        if self.place(tab.workspace()).is_some() {
            self.current = tab.workspace();
            self.last.insert(self.current, tab.id());
        }
    }

    pub fn select<T: Tab>(&mut self, id: u32, tabs: &[T]) -> Option<Next> {
        if id == self.current || self.place(id).is_none() {
            return None;
        }
        Some(self.enter(id, tabs))
    }

    fn enter<T: Tab>(&mut self, id: u32, tabs: &[T]) -> Next {
        self.current = id;
        let last = self.last.get(&id);
        in_workspace(tabs, id)
            .find(|tab| Some(&tab.id()) == last)
            .or_else(|| in_workspace(tabs, id).next())
            .map_or(Next::NewTab(id), |tab| Next::Tab(tab.id()))
    }

    pub fn step<T: Tab>(&mut self, by: isize, tabs: &[T]) -> Option<Next> {
        let to = self.list[wrap(self.place(self.current)?, by, self.list.len())].id;
        self.select(to, tabs)
    }

    pub fn create(&mut self, name: &str, icon: &str, t: fn(&'static str) -> &'static str) -> Next {
        self.newest = self.newest.saturating_add(1);
        self.list.push(Workspace { id: self.newest, name: name_or(name, t(UNNAMED)), icon: icon_or_plain(icon) });
        self.current = self.newest;
        Next::NewTab(self.newest)
    }

    pub fn change(&mut self, id: u32, name: &str, icon: &str, t: fn(&'static str) -> &'static str) {
        if let Some(workspace) = self.list.iter_mut().find(|workspace| workspace.id == id) {
            let name = name_or(name, t(UNNAMED));
            if name != workspace.shown(t) {
                workspace.name = name;
            }
            workspace.icon = icon_or_plain(icon);
        }
    }

    pub fn remove<T: Tab>(&mut self, id: u32, tabs: &[T]) -> Option<Removal> {
        let place = self.place(id).filter(|_| self.list.len() > 1)?;
        self.list.remove(place);
        self.last.remove(&id);
        let next = (self.current == id).then(|| self.enter(self.list[0].id, tabs));
        Some(Removal { close: in_workspace(tabs, id).map(T::id).collect(), next })
    }

    pub fn move_tab<T: Tab>(&self, tabs: &mut [T], id: u64, to: u32, active: u64) -> Option<Next> {
        self.place(to)?;
        let tab = tabs.iter_mut().find(|tab| tab.id() == id && tab.workspace() != to)?;
        let from = tab.workspace();
        tab.set_workspace(to);
        (id == active).then(|| in_workspace(tabs, from).next().map_or(Next::NewTab(from), |tab| Next::Tab(tab.id())))
    }

    pub(crate) fn from_names(names: impl Iterator<Item = (String, String)>, current: usize) -> Self {
        let list: Vec<Workspace> = names.zip(1..=HIGHEST).map(|((name, icon), id)| Workspace { id, name, icon }).collect();
        Saved { current: list.get(current).map_or(0, |workspace| workspace.id), newest: 0, list }.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::tests::page;

    fn same(text: &'static str) -> &'static str {
        text
    }

    fn russian(text: &'static str) -> &'static str {
        if text == "Personal" { "Личное" } else { text }
    }

    #[test]
    fn a_workspace_remembers_its_tab() {
        let mut spaces = Workspaces::default();
        let tabs = [page(1, 1, ""), page(2, 1, ""), page(3, 2, "")];
        spaces.tab_shown(&tabs[1]);
        assert_eq!(spaces.step(1, &tabs), Some(Next::Tab(3)));
        assert_eq!(spaces.step(1, &tabs), Some(Next::Tab(2)));
        assert_eq!(spaces.step(-1, &tabs), Some(Next::Tab(3)));
        assert_eq!(spaces.select(2, &tabs), None);
        assert_eq!(spaces.select(9, &tabs), None);
        assert_eq!(spaces.create("  Trip to Norway ", "../x", same), Next::NewTab(3));
        assert_eq!(spaces.list()[2], Workspace { id: 3, name: "Trip to Norway".into(), icon: "folder".into() });
        assert_eq!(spaces.select(1, &tabs[..1]), Some(Next::Tab(1)));
    }

    #[test]
    fn the_last_workspace_stays_and_ids_are_not_used_again() {
        let mut spaces = Workspaces::default();
        let tabs = [page(1, 1, ""), page(2, 2, ""), page(3, 1, "")];
        assert_eq!(spaces.remove(1, &tabs), Some(Removal { close: vec![1, 3], next: Some(Next::Tab(2)) }));
        assert_eq!(spaces.remove(2, &tabs), None);
        assert_eq!(spaces.create("", "book", same), Next::NewTab(3));
        assert_eq!(spaces.remove(3, &tabs).unwrap().next, Some(Next::Tab(2)));
        let mut spaces: Workspaces = serde_json::from_str(&serde_json::to_string(&spaces).unwrap()).unwrap();
        assert_eq!(spaces.create("", "book", same), Next::NewTab(4));
        assert_eq!(spaces.known_or_current(3), 4);
    }

    #[test]
    fn own_names_follow_the_language_until_the_user_renames() {
        let mut spaces = Workspaces::default();
        assert_eq!(spaces.list()[0].shown(russian), "Личное");
        spaces.change(1, "Личное", "star", russian);
        assert_eq!(spaces.list()[0], Workspace { id: 1, name: "Personal".into(), icon: "star".into() });
        spaces.change(1, "Дом", "star", russian);
        assert_eq!(spaces.list()[0].shown(russian), "Дом");
        spaces.change(77, "x", "x", russian);
    }

    #[test]
    fn a_tab_moves_and_the_old_workspace_goes_on() {
        let spaces = Workspaces::default();
        let mut tabs = [page(1, 1, ""), page(2, 1, "")];
        assert_eq!(spaces.move_tab(&mut tabs, 1, 2, 2), None);
        assert_eq!(tabs[0].workspace, 2);
        assert_eq!(spaces.move_tab(&mut tabs, 2, 5, 2), None);
        assert_eq!(tabs[1].workspace, 1);
        assert_eq!(spaces.move_tab(&mut tabs, 2, 2, 2), Some(Next::NewTab(1)));
    }

    #[test]
    fn damaged_workspaces_are_mended() {
        let read = |text: &str| serde_json::from_str::<Workspaces>(text).unwrap();
        assert_eq!(read("{}").list().len(), 2);
        let spaces = read(r#"{"list":[{"id":5,"name":" ","icon":"<b>"},{"id":5,"name":"Twin","icon":"x"},{"id":4294967295,"name":"Far","icon":"x"}],"current":9}"#);
        assert_eq!(spaces.list(), [Workspace { id: 5, name: "Workspace".into(), icon: "folder".into() }]);
        assert_eq!(spaces.current(), 5);
    }
}

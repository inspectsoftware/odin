use std::cmp::Reverse;
use std::collections::HashSet;

use crate::address::site_of;
use crate::spaces::Next;

pub trait Tab {
    fn id(&self) -> u64;
    fn workspace(&self) -> u32;
    fn pinned(&self) -> bool;
    fn address(&self) -> &str;
    fn title(&self) -> &str;
    fn set_workspace(&mut self, workspace: u32);
    fn set_pinned(&mut self, pinned: bool);
}

fn place<T: Tab>(tabs: &[T], id: u64) -> Option<usize> {
    tabs.iter().position(|tab| tab.id() == id)
}

pub fn in_workspace<T: Tab>(tabs: &[T], workspace: u32) -> impl Iterator<Item = &T> {
    tabs.iter().filter(move |tab| tab.workspace() == workspace)
}

pub fn pinned_first<T: Tab>(tabs: &mut [T]) {
    tabs.sort_by_key(|tab| Reverse(tab.pinned()));
}

pub fn toggle_pin<T: Tab>(tabs: &mut [T], id: u64) {
    if let Some(index) = place(tabs, id) {
        let pinned = tabs[index].pinned();
        tabs[index].set_pinned(!pinned);
        pinned_first(tabs);
    }
}

pub fn move_before<T: Tab>(tabs: &mut Vec<T>, id: u64, before: Option<u64>) {
    if before == Some(id) {
        return;
    }
    if let Some(from) = place(tabs, id) {
        let tab = tabs.remove(from);
        let to = before.and_then(|before| place(tabs, before)).unwrap_or(tabs.len());
        tabs.insert(to, tab);
        pinned_first(tabs);
    }
}

pub fn sort_by_site<T: Tab>(tabs: &mut [T]) {
    tabs.sort_by_cached_key(|tab| (Reverse(tab.pinned()), site_of(tab.address()), tab.title().to_lowercase()));
}

fn loose<T: Tab>(tabs: &[T], from: usize, except: usize) -> Vec<u64> {
    in_workspace(&tabs[from..], tabs[except].workspace()).filter(|tab| tab.id() != tabs[except].id() && !tab.pinned()).map(T::id).collect()
}

pub fn others<T: Tab>(tabs: &[T], id: u64) -> Vec<u64> {
    place(tabs, id).map_or_else(Vec::new, |index| loose(tabs, 0, index))
}

pub fn following<T: Tab>(tabs: &[T], id: u64) -> Vec<u64> {
    place(tabs, id).map_or_else(Vec::new, |index| loose(tabs, index, index))
}

pub fn duplicates<T: Tab>(tabs: &[T], workspace: u32, active: u64) -> Vec<u64> {
    let mut own: Vec<&T> = in_workspace(tabs, workspace).collect();
    own.sort_by_key(|tab| tab.id() != active);
    let mut seen = HashSet::new();
    own.into_iter().filter(|tab| !seen.insert(tab.address()) && !tab.pinned()).map(T::id).collect()
}

pub fn step<T: Tab>(tabs: &[T], workspace: u32, active: u64, by: isize) -> Option<u64> {
    let own: Vec<u64> = in_workspace(tabs, workspace).map(T::id).collect();
    let from = own.iter().position(|id| *id == active).unwrap_or(0);
    (!own.is_empty()).then(|| own[wrap(from, by, own.len())])
}

pub fn wrap(from: usize, by: isize, length: usize) -> usize {
    (from as isize).wrapping_add(by % length as isize).rem_euclid(length as isize) as usize
}

pub fn nth<T: Tab>(tabs: &[T], workspace: u32, digit: usize) -> Option<u64> {
    let mut own = in_workspace(tabs, workspace).map(T::id);
    if digit == 9 { own.last() } else { own.nth(digit.checked_sub(1)?) }
}

pub fn after_closing<T: Tab>(tabs: &[T], id: u64) -> Option<Next> {
    let index = place(tabs, id)?;
    let workspace = tabs[index].workspace();
    let near = in_workspace(&tabs[index + 1..], workspace).next().or_else(|| in_workspace(&tabs[..index], workspace).last());
    Some(near.map_or(Next::NewTab(workspace), |tab| Next::Tab(tab.id())))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[derive(Clone, Debug)]
    pub struct Page {
        pub id: u64,
        pub workspace: u32,
        pub pinned: bool,
        pub address: String,
        pub title: String,
    }

    impl Tab for Page {
        fn id(&self) -> u64 {
            self.id
        }
        fn workspace(&self) -> u32 {
            self.workspace
        }
        fn pinned(&self) -> bool {
            self.pinned
        }
        fn address(&self) -> &str {
            &self.address
        }
        fn title(&self) -> &str {
            &self.title
        }
        fn set_workspace(&mut self, workspace: u32) {
            self.workspace = workspace;
        }
        fn set_pinned(&mut self, pinned: bool) {
            self.pinned = pinned;
        }
    }

    pub fn page(id: u64, workspace: u32, address: &str) -> Page {
        Page { id, workspace, pinned: false, address: address.into(), title: format!("Page {id}") }
    }

    fn ids(tabs: &[Page]) -> Vec<u64> {
        tabs.iter().map(|tab| tab.id).collect()
    }

    fn some() -> Vec<Page> {
        vec![
            page(1, 1, "https://b.example/"),
            page(2, 2, "https://b.example/"),
            page(3, 1, "https://www.a.example/x"),
            page(4, 1, "https://b.example/"),
            page(5, 1, "https://a.example/"),
        ]
    }

    #[test]
    fn pinned_tabs_stay_in_front() {
        let mut tabs = some();
        toggle_pin(&mut tabs, 4);
        assert_eq!(ids(&tabs), [4, 1, 2, 3, 5]);
        move_before(&mut tabs, 4, None);
        assert_eq!(ids(&tabs), [4, 1, 2, 3, 5]);
        move_before(&mut tabs, 5, Some(2));
        assert_eq!(ids(&tabs), [4, 1, 5, 2, 3]);
        move_before(&mut tabs, 1, Some(99));
        move_before(&mut tabs, 99, Some(1));
        move_before(&mut tabs, 5, Some(5));
        assert_eq!(ids(&tabs), [4, 5, 2, 3, 1]);
        toggle_pin(&mut tabs, 4);
        assert!(tabs.iter().all(|tab| !tab.pinned));
    }

    #[test]
    fn tabs_of_a_site_come_together() {
        let mut tabs = some();
        toggle_pin(&mut tabs, 5);
        sort_by_site(&mut tabs);
        assert_eq!(ids(&tabs), [5, 3, 1, 2, 4]);
    }

    #[test]
    fn many_tabs_close_at_once_but_never_pinned_or_foreign_ones() {
        let mut tabs = some();
        assert_eq!(others(&tabs, 3), [1, 4, 5]);
        assert_eq!(following(&tabs, 3), [4, 5]);
        assert_eq!(duplicates(&tabs, 1, 4), [1]);
        assert_eq!(duplicates(&tabs, 1, 5), [4]);
        assert!(duplicates(&tabs, 2, 4).is_empty());
        tabs[3].pinned = true;
        assert_eq!(others(&tabs, 3), [1, 5]);
        assert!(duplicates(&tabs, 1, 1).is_empty());
        assert!(others(&tabs, 99).is_empty() && following(&tabs, 99).is_empty());
    }

    #[test]
    fn keys_walk_through_one_workspace() {
        let tabs = some();
        assert_eq!(step(&tabs, 1, 5, 1), Some(1));
        assert_eq!(step(&tabs, 1, 1, -1), Some(5));
        assert_eq!(step(&tabs, 1, 1, isize::MIN), step(&tabs, 1, 1, isize::MIN % 4));
        assert_eq!(step(&tabs, 7, 1, 1), None);
        assert_eq!((nth(&tabs, 1, 2), nth(&tabs, 1, 9), nth(&tabs, 1, 5), nth(&tabs, 1, 0)), (Some(3), Some(5), None, None));
    }

    #[test]
    fn a_neighbour_follows_a_closed_tab() {
        let tabs = some();
        assert_eq!(after_closing(&tabs, 1), Some(Next::Tab(3)));
        assert_eq!(after_closing(&tabs, 5), Some(Next::Tab(4)));
        assert_eq!(after_closing(&tabs, 2), Some(Next::NewTab(2)));
        assert_eq!(after_closing(&tabs, 99), None);
    }
}

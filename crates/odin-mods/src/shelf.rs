use std::path::{Path, PathBuf};

use crate::package::{About, Mod, Package, Place, Trouble, is_mod_id, now_as_text};
use crate::picture::Picture;
use crate::ready;
use crate::settings::MAX_MODS;

#[derive(Clone)]
pub struct Shelf {
    dir: PathBuf,
    ready: Vec<Mod>,
    own: Vec<Mod>,
}

fn id_of_file(name: &str) -> Option<&str> {
    name.strip_prefix("m-")?.strip_suffix(".json").filter(|id| is_mod_id(id))
}

fn installed(dir: &Path) -> Vec<Mod> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| id_of_file(name).is_some()).collect();
    names.sort_unstable();
    names.truncate(MAX_MODS);
    let read = |name: &String| {
        let id = id_of_file(name)?.to_owned();
        Package::open(&dir.join(name)).ok().map(|package| Mod { id, ..package.info })
    };
    names.iter().filter_map(read).collect()
}

impl Shelf {
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let ready = ready::mods();
        let own = installed(&dir).into_iter().filter(|own| ready.iter().all(|made| made.id != own.id)).collect();
        Self { dir, ready, own }
    }

    pub fn ready_made(&self) -> &[Mod] {
        &self.ready
    }

    pub fn own(&self) -> &[Mod] {
        &self.own
    }

    pub fn find(&self, id: &str) -> Option<&Mod> {
        self.ready.iter().chain(&self.own).find(|found| found.id == id)
    }

    pub fn switched_on(&self, ids: &[String]) -> Vec<&Mod> {
        ids.iter().filter_map(|id| self.find(id)).collect()
    }

    pub fn package(&self, id: &str) -> Result<Package, Trouble> {
        let info = self.find(id).ok_or(Trouble::Gone)?;
        if info.is_ready_made() {
            return ready::package(id).ok_or(Trouble::Gone);
        }
        let mut package = Package::open(&self.file_of(id))?;
        id.clone_into(&mut package.info.id);
        Ok(package)
    }

    pub fn picture(&self, id: &str, place: Place) -> Option<Picture> {
        if self.find(id)?.size_of(place) == 0 {
            return None;
        }
        let package = self.package(id).ok()?;
        match place {
            Place::Wallpaper => package.wallpaper,
            Place::Backdrop => package.backdrop,
        }
    }

    pub fn replaced_by(&self, package: &Package) -> Option<&Mod> {
        self.own.iter().find(|own| own.id == package.info.id)
    }

    pub fn add(&mut self, mut package: Package) -> Result<String, Trouble> {
        let id = &package.info.id;
        if id.is_empty() || self.ready.iter().any(|ready| ready.id == *id) {
            package.info.id = self.free_id();
        }
        package.info.ready = None;
        let id = package.info.id.clone();
        self.put(package)?;
        Ok(id)
    }

    pub fn rename(&mut self, id: &str, about: &About) -> Result<(), Trouble> {
        self.changeable(id)?;
        let mut package = self.package(id)?;
        package.describe(about);
        self.put(package)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), Trouble> {
        self.changeable(id)?;
        match std::fs::remove_file(self.file_of(id)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(Trouble::Unwritable),
            _ => {
                self.own.retain(|own| own.id != id);
                Ok(())
            }
        }
    }

    pub fn export(&self, id: &str, path: &Path) -> Result<(), Trouble> {
        self.package(id)?.save(path)
    }

    fn file_of(&self, id: &str) -> PathBuf {
        self.dir.join(format!("m-{id}.json"))
    }

    fn free_id(&self) -> String {
        let first = format!("own-{}", now_as_text());
        let more = (2..).map(|n| format!("{first}-{n}"));
        std::iter::once(first.clone()).chain(more).find(|id| self.find(id).is_none()).unwrap_or(first)
    }

    fn changeable(&self, id: &str) -> Result<(), Trouble> {
        match self.find(id) {
            None => Err(Trouble::Gone),
            Some(found) if found.is_ready_made() => Err(Trouble::ReadyMade),
            Some(_) => Ok(()),
        }
    }

    fn put(&mut self, package: Package) -> Result<(), Trouble> {
        let place = self.own.binary_search_by(|own| own.id.cmp(&package.info.id));
        if place.is_err() && self.own.len() >= MAX_MODS {
            return Err(Trouble::TooMany);
        }
        std::fs::create_dir_all(&self.dir).map_err(|_| Trouble::Unwritable)?;
        package.save(&self.file_of(&package.info.id))?;
        match place {
            Ok(at) => self.own[at] = package.info,
            Err(at) => self.own.insert(at, package.info),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::choices::{SoundPack, TabStyle, Wallpaper};
    use crate::outfit::Appearance;
    use crate::package::Words;
    use crate::picture::tests::png;
    use crate::settings::LookSettings;

    fn about(name: &str) -> About {
        About { name: name.into(), author: "Me".into(), description: String::new() }
    }

    #[test]
    fn a_look_is_saved_renamed_exported_and_added_again() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path().join("mods"));
        assert_eq!((shelf.ready_made().len(), shelf.own().len()), (10, 0));

        let own = LookSettings { tab_style: TabStyle::Pill, wallpaper: Wallpaper::Image, ..LookSettings::default() };
        let worn = Appearance { own, ..Appearance::default() }.worn(&[]);
        let picture = Picture::from_bytes(png(2, 2, 255));
        let id = shelf.add(Package::from_look(&about("My hall"), &worn, SoundPack::Keys, picture.clone(), None)).unwrap();
        shelf.rename(&id, &about("Great hall")).unwrap();
        shelf.rename(&id, &about(" ")).unwrap();
        assert_eq!(shelf.picture(&id, Place::Wallpaper), picture);
        assert_eq!(shelf.picture(&id, Place::Backdrop), None);

        let file = folder.path().join("hall.odinmod");
        shelf.export(&id, &file).unwrap();
        let again = Shelf::open(folder.path().join("mods"));
        assert_eq!(again.own(), shelf.own());
        assert_eq!(again.find(&id).unwrap().title(), Words::Own("Great hall"));

        let package = Package::open(&file).unwrap();
        assert_eq!(shelf.replaced_by(&package).unwrap().id, id);
        shelf.remove(&id).unwrap();
        assert!(shelf.own().is_empty() && shelf.replaced_by(&package).is_none());
        assert_eq!(shelf.add(package).unwrap(), id);
        let look = &shelf.own()[0].look;
        assert_eq!((look.tab_style, look.wallpaper), (Some(TabStyle::Pill), Some(Wallpaper::Image)));
        assert_eq!(std::fs::read_dir(folder.path().join("mods")).unwrap().count(), 1);
    }

    #[test]
    fn ready_mods_can_be_exported_but_not_changed() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path());
        assert_eq!(shelf.remove("ragnarok"), Err(Trouble::ReadyMade));
        assert_eq!(shelf.rename("ragnarok", &about("Mine")), Err(Trouble::ReadyMade));
        assert_eq!(shelf.remove("nothing"), Err(Trouble::Gone));
        let file = folder.path().join("n.odinmod");
        shelf.export("niflheim", &file).unwrap();
        let id = shelf.add(Package::open(&file).unwrap()).unwrap();
        assert_ne!(id, "niflheim");
        assert_eq!(shelf.find(&id).unwrap().title(), Words::Own("Niflheim"));
        assert_eq!(shelf.picture(&id, Place::Backdrop), shelf.picture("niflheim", Place::Backdrop));
        let more = shelf.add(Package::open(&file).unwrap()).unwrap();
        assert_ne!(more, id);
    }

    #[test]
    fn damaged_and_strange_files_are_passed_over() {
        let folder = tempfile::tempdir().unwrap();
        let good = json!({ "format": 1, "look": { "gap": 3 }, "id": "other" }).to_string();
        for (name, text) in [("m-good.json", good.as_str()), ("m-bad.json", "{"), ("m-UPPER.json", &good), ("x.json", &good), ("m-ragnarok.json", &good), ("m-.json", &good)] {
            std::fs::write(folder.path().join(name), text).unwrap();
        }
        std::fs::create_dir(folder.path().join("m-folder.json")).unwrap();
        let shelf = Shelf::open(folder.path());
        assert_eq!(shelf.own().iter().map(|own| own.id.as_str()).collect::<Vec<_>>(), ["good"]);
        assert_eq!(shelf.package("good").unwrap().info().id, "good");
        assert!(shelf.find("ragnarok").unwrap().is_ready_made());
    }

    #[test]
    fn a_shelf_that_cannot_be_written_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let blocked = folder.path().join("file");
        std::fs::write(&blocked, "x").unwrap();
        let mut shelf = Shelf::open(&blocked);
        let package = Package::read(br#"{"format":1,"look":{}}"#).unwrap();
        assert_eq!(shelf.add(package), Err(Trouble::Unwritable));
        assert!(shelf.own().is_empty());
        assert_eq!(shelf.export("mimir", &folder.path().join("no/such/folder.odinmod")), Err(Trouble::Unwritable));
    }

    #[test]
    fn there_is_room_for_two_hundred_mods() {
        let folder = tempfile::tempdir().unwrap();
        for n in 0..MAX_MODS + 5 {
            std::fs::write(folder.path().join(format!("m-{n:03}.json")), r#"{"format":1,"look":{}}"#).unwrap();
        }
        let mut shelf = Shelf::open(folder.path());
        assert_eq!(shelf.own().len(), MAX_MODS);
        let package = |id: &str| Package::read(json!({ "format": 1, "id": id, "look": {} }).to_string().as_bytes()).unwrap();
        assert_eq!(shelf.add(package("new")), Err(Trouble::TooMany));
        assert_eq!(shelf.add(package("007")).as_deref(), Ok("007"));
    }
}

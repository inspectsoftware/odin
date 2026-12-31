use std::path::{Path, PathBuf};

use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Result, TransactionBehavior, params, params_from_iter};

const VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE history (url TEXT PRIMARY KEY, title TEXT NOT NULL, visits INTEGER NOT NULL, last INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX history_last ON history (last DESC);
CREATE TABLE bookmarks (url TEXT PRIMARY KEY, title TEXT NOT NULL, added INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
";

const ICONS: &str = "CREATE TABLE IF NOT EXISTS icons (host TEXT PRIMARY KEY, width INTEGER NOT NULL, pixels BLOB NOT NULL)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub url: String,
    pub title: String,
    pub day: String,
    pub time: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub url: String,
    pub title: String,
    pub bookmarked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub url: String,
    pub time: i64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Damaged,
    Unusable,
}

pub struct Store {
    db: Connection,
}

fn needle(text: &str) -> String {
    text.trim().to_lowercase()
}

fn trouble(error: rusqlite::Error) -> Trouble {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Trouble::Damaged,
        _ => Trouble::Unusable,
    }
}

fn set_aside(path: &Path) -> Option<PathBuf> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let beside = |ending: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(ending);
        PathBuf::from(name)
    };
    let aside = beside(&format!(".damaged-{now}"));
    let moved = std::fs::rename(path, &aside).is_ok();
    if moved {
        for ending in ["-wal", "-shm"] {
            let _ = std::fs::rename(beside(ending), beside(&format!(".damaged-{now}{ending}")));
        }
    }
    moved.then_some(aside)
}

pub fn chromium_cookies(file: &Path) -> Result<Vec<String>> {
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.prepare("SELECT host_key FROM cookies")?.query_map([], |row| row.get(0))?.collect()
}

pub fn forget_chromium_cookies(file: &Path, goes: impl Fn(&str) -> bool) -> Result<usize> {
    let mut db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let hosts = db.prepare("SELECT DISTINCT host_key FROM cookies")?.query_map([], |row| row.get(0))?.collect::<Result<Vec<String>>>()?;
    let change = db.transaction()?;
    let mut gone = 0;
    for host in hosts.iter().filter(|host| goes(host)) {
        gone += change.execute("DELETE FROM cookies WHERE host_key = ?1", [host])?;
    }
    change.commit()?;
    db.execute_batch("VACUUM")?;
    Ok(gone)
}

pub struct Databases {
    db: Connection,
}

impl Databases {
    pub fn open(file: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "foreign_keys", true)?;
        Ok(Self { db })
    }

    pub fn origins(&self) -> Result<Vec<String>> {
        self.db.prepare("SELECT DISTINCT origin FROM shelves")?.query_map([], |row| row.get(0))?.collect()
    }

    pub fn folders(&self, origin: &str) -> Result<Vec<PathBuf>> {
        let paths = self
            .db
            .prepare(
                "SELECT directories.path FROM directories
                 JOIN databases ON databases.id = directories.database_id
                 JOIN bottles ON bottles.id = databases.bottle_id
                 JOIN buckets ON buckets.id = bottles.bucket_id
                 JOIN shelves ON shelves.id = buckets.shelf_id
                 WHERE shelves.origin = ?1",
            )?
            .query_map([origin], |row| row.get(0))?
            .collect::<Result<Vec<String>>>()?;
        let inside = |path: &String| {
            let path = Path::new(path);
            Some(Path::new("bottles").join(path.parent()?.file_name()?).join(path.file_name()?))
        };
        Ok(paths.iter().filter_map(inside).collect())
    }

    pub fn forget(&self, origins: &[String]) -> Result<()> {
        let change = self.db.unchecked_transaction()?;
        for origin in origins {
            change.execute("DELETE FROM shelves WHERE origin = ?1", [origin])?;
        }
        change.commit()?;
        self.db.execute_batch("VACUUM")
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, Trouble> {
        let store = Connection::open(path).and_then(Self::prepare).map_err(trouble)?.ok_or(Trouble::Unusable)?;
        store.db.query_row("SELECT sum(length(value)) FROM settings", [], |_| Ok(())).map_err(trouble)?;
        Ok(store)
    }

    fn take_over(&self, damaged: &Path) -> Result<()> {
        let old = Connection::open_with_flags(damaged, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let change = self.db.unchecked_transaction()?;
        for (table, key, columns) in [("settings", "+key", 2), ("bookmarks", "url", 3), ("history", "url", 4)] {
            let Ok(mut keys) = old.prepare(&format!("SELECT {key} FROM {table}")) else {
                continue;
            };
            let mut one = old.prepare(&format!("SELECT * FROM {table} WHERE {key} = ?1"))?;
            let mut add = change.prepare(&format!("INSERT OR IGNORE INTO {table} VALUES ({})", vec!["?"; columns].join(", ")))?;
            let keys: Vec<String> = keys.query_map([], |row| row.get(0))?.map_while(Result::ok).collect();
            for key in keys {
                if let Ok(values) = one.query_row([key], |row| (0..columns).map(|at| row.get(at)).collect::<Result<Vec<Value>>>()) {
                    add.execute(params_from_iter(values))?;
                }
            }
        }
        change.commit()
    }

    pub fn open_or_replace(path: &Path) -> (Self, Option<Trouble>) {
        match Self::open(path) {
            Ok(store) => (store, None),
            Err(Trouble::Damaged) if let Some(aside) = set_aside(path) => match Self::open(path) {
                Ok(store) => {
                    let _ = store.take_over(&aside);
                    (store, Some(Trouble::Damaged))
                }
                Err(_) => (Self::in_memory(), Some(Trouble::Unusable)),
            },
            Err(_) => (Self::in_memory(), Some(Trouble::Unusable)),
        }
    }

    pub fn in_memory() -> Self {
        Connection::open_in_memory().and_then(Self::prepare).ok().flatten().expect("a store in memory opens")
    }

    fn prepare(mut db: Connection) -> Result<Option<Self>> {
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        db.create_scalar_function("holds", 2, flags, |values| {
            let words = values.get_raw(1).as_str()?;
            let text = values.get_raw(0).as_str()?.to_lowercase();
            Ok(words.split_whitespace().all(|word| text.contains(word)))
        })?;
        db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = change.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > VERSION {
            return Ok(None);
        }
        if version == 0 {
            change.execute_batch(SCHEMA)?;
            change.pragma_update(None, "user_version", VERSION)?;
        }
        change.execute(ICONS, [])?;
        change.commit()?;
        Ok(Some(Self { db }))
    }

    pub fn visit(&self, url: &str) -> Result<()> {
        self.db.prepare_cached(
            "INSERT INTO history VALUES (?1, '', 1, unixepoch()) ON CONFLICT (url) DO UPDATE SET visits = visits + 1, last = unixepoch()",
        )?.execute([url])?;
        Ok(())
    }

    pub fn set_title(&self, url: &str, title: &str) -> Result<()> {
        self.db
            .prepare_cached("UPDATE history SET title = ?2 WHERE url = ?1")?
            .execute([url, title])?;
        Ok(())
    }

    pub fn history(&self, search: &str, limit: usize) -> Result<Vec<Entry>> {
        self.entries(
            "SELECT url, title, date(last, 'unixepoch', 'localtime'), strftime('%H:%M', last, 'unixepoch', 'localtime') FROM history
             WHERE holds(url || ' ' || title, ?1) ORDER BY last DESC, url LIMIT ?2",
            search,
            limit,
        )
    }

    pub fn bookmarks(&self, search: &str, limit: usize) -> Result<Vec<Entry>> {
        self.entries(
            "SELECT url, title, date(added, 'unixepoch', 'localtime'), strftime('%H:%M', added, 'unixepoch', 'localtime') FROM bookmarks
             WHERE holds(url || ' ' || title, ?1) ORDER BY added DESC, url LIMIT ?2",
            search,
            limit,
        )
    }

    fn entries(&self, query: &str, search: &str, limit: usize) -> Result<Vec<Entry>> {
        self.db
            .prepare_cached(query)?
            .query_map(params![needle(search), limit as i64], |row| {
                Ok(Entry {
                    url: row.get(0)?,
                    title: row.get(1)?,
                    day: row.get(2)?,
                    time: row.get(3)?,
                })
            })?
            .collect()
    }

    pub fn suggest(&self, text: &str, limit: usize) -> Result<Vec<Suggestion>> {
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        self.db
            .prepare_cached(
                "SELECT url, title, max(marked), max(visits), max(last) FROM (
                    SELECT url, title, 0 AS marked, visits, last FROM history
                    UNION ALL SELECT url, title, 1, 0, 0 FROM bookmarks)
                 WHERE holds(url || ' ' || title, ?1)
                 GROUP BY url ORDER BY max(marked) DESC, max(visits) DESC, max(last) DESC, url LIMIT ?2",
            )?
            .query_map(params![needle(text), limit as i64], |row| {
                Ok(Suggestion {
                    url: row.get(0)?,
                    title: row.get(1)?,
                    bookmarked: row.get(2)?,
                })
            })?
            .collect()
    }

    pub fn forget(&self, url: &str) -> Result<()> {
        self.db.execute("DELETE FROM history WHERE url = ?1", [url])?;
        Ok(())
    }

    pub fn clear_history(&self) -> Result<()> {
        self.db.execute("DELETE FROM history", [])?;
        self.shrink()
    }

    pub fn visits(&self) -> Result<Vec<Visit>> {
        self.db
            .prepare_cached("SELECT url, last, 2 * octet_length(url) + octet_length(title) + 32 FROM history ORDER BY last DESC, url")?
            .query_map([], |row| Ok(Visit { url: row.get(0)?, time: row.get(1)?, bytes: row.get::<_, i64>(2)? as u64 }))?
            .collect()
    }

    pub fn forget_since(&self, since: i64) -> Result<usize> {
        let gone = self.db.execute("DELETE FROM history WHERE last >= ?1", [since])?;
        self.shrink()?;
        Ok(gone)
    }

    pub fn forget_pages(&self, urls: &[String]) -> Result<usize> {
        let change = self.db.unchecked_transaction()?;
        let mut gone = 0;
        for url in urls {
            gone += change.prepare_cached("DELETE FROM history WHERE url = ?1")?.execute([url])?;
        }
        change.commit()?;
        self.shrink()?;
        Ok(gone)
    }

    fn shrink(&self) -> Result<()> {
        self.db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
    }

    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        self.db
            .prepare_cached("SELECT 1 FROM bookmarks WHERE url = ?1")?
            .exists([url])
    }

    pub fn add_bookmark(&self, url: &str, title: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO bookmarks VALUES (?1, ?2, unixepoch()) ON CONFLICT (url) DO UPDATE SET title = excluded.title",
            [url, title],
        )?;
        Ok(())
    }

    pub fn change_bookmark(&self, old: &str, url: &str, title: &str) -> Result<bool> {
        if old != url && self.is_bookmarked(url)? {
            return Ok(false);
        }
        self.db.execute("UPDATE bookmarks SET url = ?2, title = ?3 WHERE url = ?1", [old, url, title])?;
        Ok(true)
    }

    pub fn import_bookmarks(&self, list: &[(String, String)]) -> Result<usize> {
        let change = self.db.unchecked_transaction()?;
        let mut added = 0;
        for (place, (url, title)) in list.iter().enumerate() {
            added += change
                .prepare_cached("INSERT OR IGNORE INTO bookmarks VALUES (?1, ?2, unixepoch() - ?3)")?
                .execute(params![url, title, place as i64])?;
        }
        change.commit()?;
        Ok(added)
    }

    pub fn remove_bookmark(&self, url: &str) -> Result<()> {
        self.db.execute("DELETE FROM bookmarks WHERE url = ?1", [url])?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.db
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| row.get(0))
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO settings VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn icon(&self, host: &str) -> Result<Option<(usize, Vec<u8>)>> {
        self.db
            .prepare_cached("SELECT width, pixels FROM icons WHERE host = ?1")?
            .query_row([host], |row| Ok((row.get::<_, i64>(0)? as usize, row.get(1)?)))
            .optional()
    }

    pub fn set_icon(&self, host: &str, width: usize, pixels: &[u8]) -> Result<()> {
        self.db
            .prepare_cached(
                "INSERT INTO icons VALUES (?1, ?2, ?3) ON CONFLICT (host) DO UPDATE SET width = excluded.width, pixels = excluded.pixels
                 WHERE pixels != excluded.pixels",
            )?
            .execute(params![host, width as i64, pixels])?;
        Ok(())
    }

    pub fn weigh_icons(&self) -> Result<(u64, u64)> {
        let sum = "SELECT count(*), coalesce(sum(length(pixels)), 0) FROM icons";
        self.db.query_row(sum, [], |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64)))
    }

    pub fn forget_icons(&self, goes: impl Fn(&str) -> bool) -> Result<()> {
        let hosts = self.db.prepare("SELECT host FROM icons")?.query_map([], |row| row.get(0))?.collect::<Result<Vec<String>>>()?;
        let change = self.db.unchecked_transaction()?;
        for host in hosts.iter().filter(|host| goes(host)) {
            change.prepare_cached("DELETE FROM icons WHERE host = ?1")?.execute([host])?;
        }
        change.commit()
    }

    pub fn now(&self) -> Result<(String, String, String)> {
        self.db.query_row(
            "SELECT strftime('%H:%M', 'now', 'localtime'), date('now', 'localtime'), date('now', 'localtime', '-1 day')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = "
CREATE TABLE sheds (id INTEGER PRIMARY KEY, storage_type TEXT NOT NULL, browsing_context TEXT);
CREATE TABLE shelves (id INTEGER PRIMARY KEY, shed_id INTEGER NOT NULL, origin TEXT NOT NULL, FOREIGN KEY (shed_id) REFERENCES sheds(id) ON DELETE CASCADE);
CREATE TABLE buckets (id INTEGER PRIMARY KEY, shelf_id INTEGER NOT NULL UNIQUE, FOREIGN KEY (shelf_id) REFERENCES shelves(id) ON DELETE CASCADE);
CREATE TABLE bottles (id INTEGER PRIMARY KEY, bucket_id INTEGER NOT NULL, identifier TEXT NOT NULL, FOREIGN KEY (bucket_id) REFERENCES buckets(id) ON DELETE CASCADE);
CREATE TABLE databases (id INTEGER PRIMARY KEY, bottle_id INTEGER NOT NULL, name TEXT NOT NULL, FOREIGN KEY (bottle_id) REFERENCES bottles(id) ON DELETE CASCADE);
CREATE TABLE directories (id INTEGER PRIMARY KEY, database_id INTEGER NOT NULL UNIQUE, path TEXT NOT NULL, FOREIGN KEY (database_id) REFERENCES databases(id) ON DELETE CASCADE);
INSERT INTO sheds VALUES (1, 'local', NULL);
INSERT INTO shelves VALUES (1, 1, 'https://a.example'), (2, 1, 'http://b.example:8000');
INSERT INTO buckets VALUES (1, 1), (2, 2);
INSERT INTO bottles VALUES (1, 1, 'idb'), (2, 2, 'idb');
INSERT INTO databases VALUES (1, 1, 'one'), (2, 1, 'two'), (3, 2, 'three');
INSERT INTO directories VALUES (1, 1, 'C:\\old place\\bottles\\1\\u-1'), (2, 2, '..\\..\\2\\u-2'), (3, 3, 'C:\\old place\\bottles\\3\\u-3');
";

    #[test]
    fn history_counts_visits_and_finds_pages() {
        let store = Store::in_memory();
        for url in ["https://a.example/", "https://b.example/", "https://a.example/"] {
            store.visit(url).unwrap();
        }
        store.set_title("https://a.example/", "Ravens 100%").unwrap();
        assert_eq!(store.history("", 10).unwrap().len(), 2);
        assert_eq!(store.history("ravens", 10).unwrap()[0].url, "https://a.example/");
        assert_eq!(store.history("100%", 10).unwrap().len(), 1);
        assert_eq!(store.history("_", 10).unwrap().len(), 0);
        store.set_title("https://b.example/", "Погода в Москве").unwrap();
        assert_eq!(store.history(" погода", 10).unwrap()[0].url, "https://b.example/");
        assert_eq!(store.suggest("МОСКВЕ", 10).unwrap()[0].url, "https://b.example/");
        assert_eq!(store.suggest("example", 10).unwrap()[0].url, "https://a.example/");
        store.forget("https://a.example/").unwrap();
        assert_eq!(store.history("", 10).unwrap().len(), 1);
        store.clear_history().unwrap();
        assert!(store.history("", 10).unwrap().is_empty());
    }

    #[test]
    fn icons_are_kept_by_host_and_forgotten() {
        let store = Store::in_memory();
        store.set_icon("a.example", 1, &[1, 2, 3, 4]).unwrap();
        store.set_icon("b.example", 1, &[5, 6, 7, 8]).unwrap();
        store.set_icon("a.example", 1, &[9, 9, 9, 9]).unwrap();
        assert_eq!(store.icon("a.example").unwrap(), Some((1, vec![9, 9, 9, 9])));
        assert_eq!(store.weigh_icons().unwrap(), (2, 8));
        store.forget_icons(|host| host == "a.example").unwrap();
        assert_eq!(store.icon("a.example").unwrap(), None);
        assert!(store.icon("b.example").unwrap().is_some());
    }

    #[test]
    fn a_part_of_the_history_can_be_forgotten() {
        let store = Store::in_memory();
        for (url, time) in [("https://old.example/", 100), ("https://edge.example/", 200), ("https://new.example/", 300)] {
            store.visit(url).unwrap();
            store.db.execute("UPDATE history SET last = ?2 WHERE url = ?1", params![url, time]).unwrap();
        }
        store.set_title("https://new.example/", "Один").unwrap();
        let visits = store.visits().unwrap();
        assert_eq!(visits.iter().map(|visit| visit.time).collect::<Vec<_>>(), [300, 200, 100]);
        assert_eq!(visits[0], Visit { url: "https://new.example/".into(), time: 300, bytes: 40 + 8 + 32 });
        assert_eq!(store.forget_since(200).unwrap(), 2);
        assert_eq!(store.visits().unwrap()[0].url, "https://old.example/");
        store.visit("https://new.example/").unwrap();
        assert_eq!(store.forget_pages(&["https://old.example/".into(), "https://never.example/".into()]).unwrap(), 1);
        assert_eq!(store.visits().unwrap().len(), 1);
    }

    #[test]
    fn bookmarks_come_first_and_only_once() {
        let store = Store::in_memory();
        store.visit("https://a.example/").unwrap();
        store.visit("https://a.example/").unwrap();
        store.visit("https://b.example/").unwrap();
        store.add_bookmark("https://b.example/", "B").unwrap();
        let found = store.suggest("example", 10).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found[0].bookmarked && found[0].url == "https://b.example/");
        assert!(store.is_bookmarked("https://b.example/").unwrap());
        store.remove_bookmark("https://b.example/").unwrap();
        assert!(!store.is_bookmarked("https://b.example/").unwrap());
        assert!(store.suggest("  ", 10).unwrap().is_empty());
    }

    #[test]
    fn every_word_of_a_search_counts() {
        let store = Store::in_memory();
        store.visit("https://a.example/norway").unwrap();
        store.set_title("https://a.example/norway", "Trip to the fjords").unwrap();
        assert_eq!(store.history("fjords  NORWAY", 10).unwrap().len(), 1);
        assert!(store.history("fjords sweden", 10).unwrap().is_empty());
    }

    #[test]
    fn bookmarks_are_changed_and_imported() {
        let store = Store::in_memory();
        store.add_bookmark("https://a.example/", "A").unwrap();
        let list = ["a", "b", "c", "b"].map(|name| (format!("https://{name}.example/"), name.to_owned()));
        assert_eq!(store.import_bookmarks(&list).unwrap(), 2);
        let titles = |store: &Store| store.bookmarks("", 10).unwrap().into_iter().map(|entry| entry.title).collect::<Vec<_>>();
        assert_eq!(titles(&store), ["A", "b", "c"]);
        assert!(!store.change_bookmark("https://b.example/", "https://c.example/", "C").unwrap());
        assert_eq!(titles(&store), ["A", "b", "c"]);
        assert!(store.change_bookmark("https://b.example/", "https://b.example/", "B").unwrap());
        assert!(store.change_bookmark("https://c.example/", "https://d.example/", "D").unwrap());
        assert_eq!(titles(&store), ["A", "B", "D"]);
    }

    #[test]
    fn cookies_of_chosen_hosts_go() {
        let path = std::env::temp_dir().join(format!("odin-cookies-{}.sqlite", std::process::id()));
        assert!(forget_chromium_cookies(&path, |_| true).is_err() && !path.exists());
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE cookies(host_key TEXT); INSERT INTO cookies VALUES ('.a.example'), ('.a.example'), ('b.example')").unwrap();
        assert_eq!(chromium_cookies(&path).unwrap(), [".a.example", ".a.example", "b.example"]);
        assert_eq!(forget_chromium_cookies(&path, |host| host == ".a.example").unwrap(), 2);
        assert_eq!(db.query_row("SELECT host_key FROM cookies", [], |row| row.get::<_, String>(0)).unwrap(), "b.example");
        drop(db);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn databases_of_chosen_sites_go() {
        let path = std::env::temp_dir().join(format!("odin-databases-{}.sqlite", std::process::id()));
        assert!(Databases::open(&path).is_err() && !path.exists());
        Connection::open(&path).unwrap().execute_batch(REGISTRY).unwrap();
        let databases = Databases::open(&path).unwrap();
        assert_eq!(databases.origins().unwrap(), ["https://a.example", "http://b.example:8000"]);
        assert_eq!(databases.folders("https://a.example").unwrap(), [Path::new("bottles/1/u-1"), Path::new("bottles/2/u-2")]);
        databases.forget(&["https://a.example".to_owned()]).unwrap();
        assert_eq!(databases.origins().unwrap(), ["http://b.example:8000"]);
        let left = databases.db.query_row("SELECT group_concat(id) FROM directories", [], |row| row.get::<_, String>(0)).unwrap();
        assert_eq!(left, "3");
        drop(databases);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_profile_survives_being_closed() {
        let path = std::env::temp_dir().join(format!("odin-profile-{}.sqlite", std::process::id()));
        Store::open(&path).unwrap().set_setting("theme", "raven").unwrap();
        let again = Store::open(&path).unwrap();
        assert_eq!(again.setting("theme").unwrap().as_deref(), Some("raven"));
        assert_eq!(again.setting("other").unwrap(), None);
        drop(again);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_session_that_cannot_be_read_is_not_taken_for_an_empty_one() {
        const PAGE: usize = 4096;
        let folder = std::env::temp_dir().join(format!("odin-half-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("odin.sqlite");
        let store = Store::open(&path).unwrap();
        store.set_setting("session", &"S".repeat(20 * PAGE)).unwrap();
        store.set_setting("settings", "mine").unwrap();
        store.add_bookmark("https://a.example/", "A").unwrap();
        drop(store);
        let mut bytes = std::fs::read(&path).unwrap();
        let page = bytes.chunks(PAGE).position(|page| page[4..].iter().all(|byte| *byte == b'S')).unwrap() * PAGE;
        bytes[page..page + 4].fill(0xFF);
        std::fs::write(&path, bytes).unwrap();
        let (store, trouble) = Store::open_or_replace(&path);
        assert_eq!(trouble, Some(Trouble::Damaged));
        assert_eq!(store.setting("session").unwrap(), None);
        assert_eq!(store.setting("settings").unwrap().as_deref(), Some("mine"));
        assert!(store.is_bookmarked("https://a.example/").unwrap());
        drop(store);
        assert_eq!(Store::open_or_replace(&path).1, None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_profile_is_kept_and_a_newer_one_is_left_alone() {
        let folder = std::env::temp_dir().join(format!("odin-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("odin.sqlite");
        std::fs::write(&path, "these are not the runes you are looking for, ".repeat(200)).unwrap();
        let (store, trouble) = Store::open_or_replace(&path);
        assert_eq!(trouble, Some(Trouble::Damaged));
        store.set_setting("theme", "raven").unwrap();
        let kept = std::fs::read_dir(&folder).unwrap().filter(|file| file.as_ref().unwrap().file_name().to_string_lossy().contains(".damaged-")).count();
        assert_eq!(kept, 1);

        store.db.pragma_update(None, "user_version", VERSION + 1).unwrap();
        drop(store);
        let (store, trouble) = Store::open_or_replace(&path);
        assert_eq!(trouble, Some(Trouble::Unusable));
        assert_eq!(store.setting("theme").unwrap(), None);
        drop(store);
        let db = Connection::open(&path).unwrap();
        assert_eq!(db.query_row("SELECT value FROM settings", [], |row| row.get::<_, String>(0)).unwrap(), "raven");
        drop(db);
        std::fs::remove_dir_all(folder).unwrap();
    }
}

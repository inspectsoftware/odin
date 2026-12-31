use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Arc;

use odin_keep::{About, Ending, Journal, Kind, TabsAfter, install_panic_hook};

const FOLDER: &str = "ODIN_KEEP_PANIC_TEST";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn journal(folder: &std::path::Path) -> Journal {
    Journal::open(folder, About { version: "1.2.3".into(), engine: "none".into() })
}

#[test]
fn a_panic_is_written_down_and_the_end_is_noticed() {
    let ending = Ending { last_seen: None, tabs: TabsAfter::OpenedAgain };
    if let Some(folder) = std::env::var_os(FOLDER) {
        let journal = Arc::new(journal(folder.as_ref()));
        assert_eq!(journal.begin(ending), None);
        install_panic_hook(journal);
        let _ = std::thread::Builder::new()
            .name("painter".into())
            .spawn(|| panic!("no picture for https://secret.example/me in C:\\Users\\Me\\x.png"))
            .map(|thread| thread.join());
        std::process::exit(7);
    }

    let folder = std::env::temp_dir().join(format!("odin-keep-panic-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_panic_is_written_down_and_the_end_is_noticed", "--nocapture"])
        .env(FOLDER, &folder)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    assert_eq!(child.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&child.stderr).contains("no picture"), "the hook before ours still runs");

    let journal = journal(&folder);
    let [error] = &journal.list()[..] else { panic!("one report") };
    assert_eq!(error.kind, Kind::OdinError);
    let text = journal.read(&error.id).unwrap();
    assert!(text.contains("no picture for <address> in <file>\r\n"), "{text}");
    assert!(text.contains("Origin:        ") && text.contains("tests/panic.rs:") && text.contains("Thread:        painter"), "{text}");
    assert!(text.contains("    at panic-") && text.contains(".exe+0x"), "{text}");
    assert!(!text.contains("secret") && !text.contains("Users"), "{text}");
    assert!(journal.begin(ending).is_some());
    journal.end();
    std::fs::remove_dir_all(folder).unwrap();
}

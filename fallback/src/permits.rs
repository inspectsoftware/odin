use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use cef::*;
use odin_link::PageId;

struct Permit {
    page: PageId,
    origin: String,
    wants: u32,
}

#[derive(Default)]
struct State {
    asked: HashMap<u64, Permit>,
    once: Vec<Permit>,
    noted: Vec<(String, u32)>,
    file: Option<PathBuf>,
}

impl State {
    fn note(&mut self, origin: &str, wants: u32, once: bool) {
        let before = self.noted.clone();
        for (known, kinds) in &mut self.noted {
            if known == origin {
                *kinds &= !wants;
            }
        }
        self.noted.retain(|(_, kinds)| *kinds != 0);
        if once {
            self.noted.push((origin.to_owned(), wants));
        }
        if self.noted != before
            && let Some(file) = &self.file
            && let Ok(text) = serde_json::to_vec(&self.noted)
        {
            let _ = std::fs::write(file, text);
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn kinds() -> [(PermissionRequestTypes, ContentSettingTypes); 5] {
    [
        (PermissionRequestTypes::CLIPBOARD, ContentSettingTypes::CLIPBOARD_READ_WRITE),
        (PermissionRequestTypes::GEOLOCATION, ContentSettingTypes::GEOLOCATION),
        (PermissionRequestTypes::NOTIFICATIONS, ContentSettingTypes::NOTIFICATIONS),
        (PermissionRequestTypes::MIDI_SYSEX, ContentSettingTypes::MIDI_SYSEX),
        (PermissionRequestTypes::MULTIPLE_DOWNLOADS, ContentSettingTypes::AUTOMATIC_DOWNLOADS),
    ]
}

fn reset(origin: &str, wants: u32) {
    let Some(context) = request_context_get_global_context() else { return };
    let origin = CefString::from(origin);
    for (request, kind) in kinds() {
        let raw: sys::cef_permission_request_types_t = request.into();
        if wants & raw as u32 != 0 {
            if kind == ContentSettingTypes::GEOLOCATION {
                context.set_website_setting(Some(&origin), Some(&origin), ContentSettingTypes::GEOLOCATION_WITH_OPTIONS, None);
            }
            context.set_content_setting(Some(&origin), Some(&origin), kind, ContentSettingValues::DEFAULT);
        }
    }
}

pub fn asked(request: u64, page: PageId, origin: String, wants: u32) {
    STATE.with(|state| state.borrow_mut().asked.insert(request, Permit { page, origin, wants }));
}

pub fn answered(request: u64, yes: bool, how: &str) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(permit) = state.asked.remove(&request).filter(|_| how != "later") else { return };
        let once = yes && how == "once";
        state.note(&permit.origin, permit.wants, once);
        if once {
            state.once.push(permit);
        }
    });
}

pub fn note_in(file: PathBuf) {
    STATE.with(|state| state.borrow_mut().file = Some(file));
}

pub fn take_back() {
    let noted = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let text = state.file.as_ref().and_then(|file| std::fs::read(file).ok()).unwrap_or_default();
        state.noted = serde_json::from_slice(&text).unwrap_or_default();
        state.noted.clone()
    });
    for (origin, wants) in noted {
        reset(&origin, wants);
    }
}

pub fn end() {
    if let Some(file) = STATE.with(|state| state.borrow_mut().file.take()) {
        let _ = std::fs::remove_file(file);
    }
}

pub fn left(page: PageId) {
    let over: Vec<Permit> = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.asked.retain(|_, permit| permit.page != page);
        let (over, still) = std::mem::take(&mut state.once).into_iter().partition(|permit| permit.page == page);
        state.once = still;
        over
    });
    for permit in over {
        reset(&permit.origin, permit.wants);
    }
}

pub fn forget(origin: &str) {
    STATE.with(|state| state.borrow_mut().once.retain(|permit| permit.origin.trim_end_matches('/') != origin));
    reset(origin, u32::MAX);
}

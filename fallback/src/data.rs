use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc as Shared;

use cef::*;
use odin_link::{News, PageId};

use crate::client::free;
use crate::wire::say;

const MESSAGE: i32 = 1 << 28;

struct Trail {
    page: PageId,
    urls: RefCell<Vec<String>>,
    place: Cell<usize>,
}

impl Drop for Trail {
    fn drop(&mut self) {
        say(News::Trail { page: self.page, urls: self.urls.take(), place: self.place.get() });
    }
}

wrap_navigation_entry_visitor! {
    struct Walk {
        trail: Shared<Trail>,
    }

    impl NavigationEntryVisitor {
        fn visit(&self, entry: Option<&mut NavigationEntry>, current: c_int, index: c_int, _total: c_int) -> c_int {
            if let Some(entry) = entry {
                self.trail.urls.borrow_mut().push(free(entry.url()));
            }
            if current == 1 {
                self.trail.place.set(index as usize);
            }
            1
        }
    }
}

pub fn trail(page: PageId) -> NavigationEntryVisitor {
    Walk::new(Shared::new(Trail { page, urls: RefCell::default(), place: Cell::default() }))
}

struct Domains(RefCell<Vec<String>>);

impl Drop for Domains {
    fn drop(&mut self) {
        say(News::CookieDomains { domains: self.0.take() });
    }
}

wrap_cookie_visitor! {
    struct Count {
        domains: Shared<Domains>,
    }

    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: c_int, _total: c_int, _delete: Option<&mut c_int>) -> c_int {
            if let Some(cookie) = cookie {
                self.domains.0.borrow_mut().push(cookie.domain.to_string());
            }
            1
        }
    }
}

wrap_cookie_visitor! {
    struct Forget {
        domains: Vec<String>,
    }

    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: c_int, _total: c_int, delete: Option<&mut c_int>) -> c_int {
            if let (Some(cookie), Some(delete)) = (cookie, delete)
                && self.domains.contains(&cookie.domain.to_string())
            {
                *delete = 1;
            }
            1
        }
    }
}

pub fn count_cookies() {
    let mut visitor = Count::new(Shared::new(Domains(RefCell::default())));
    if let Some(manager) = cookie_manager_get_global_manager(None) {
        manager.visit_all_cookies(Some(&mut visitor));
    }
}

pub fn forget_cookies(domains: Option<Vec<String>>) {
    let Some(manager) = cookie_manager_get_global_manager(None) else { return };
    match domains {
        Some(domains) => {
            manager.visit_all_cookies(Some(&mut Forget::new(domains)));
        }
        None => {
            manager.delete_cookies(None, None, None);
        }
    }
}

pub fn forget_storage(host: &BrowserHost, origins: &[String]) {
    for origin in origins {
        let message = serde_json::json!({
            "id": MESSAGE,
            "method": "Storage.clearDataForOrigin",
            "params": { "origin": origin, "storageTypes": "local_storage,indexeddb,websql,service_workers,cache_storage,file_systems,shared_storage,storage_buckets" },
        });
        host.send_dev_tools_message(Some(message.to_string().as_bytes()));
    }
}

pub fn empty_cache() {
    if let Some(context) = request_context_get_global_context() {
        context.clear_http_cache(None);
    }
}

pub fn use_proxy(server: Option<&str>) {
    let (Some(context), Some(value), Some(proxy)) = (request_context_get_global_context(), value_create(), dictionary_value_create()) else {
        return;
    };
    let mode = if server.is_some() { "fixed_servers" } else { "system" };
    proxy.set_string(Some(&"mode".into()), Some(&mode.into()));
    if let Some(server) = server {
        proxy.set_string(Some(&"server".into()), Some(&server.into()));
    }
    value.set_dictionary(Some(&mut proxy.clone()));
    context.set_preference(Some(&"proxy".into()), Some(&mut value.clone()), Some(&mut CefString::from("-")));
}

pub fn freeze(host: &BrowserHost, frozen: bool) {
    let message = serde_json::json!({
        "id": MESSAGE,
        "method": "Page.setWebLifecycleState",
        "params": { "state": if frozen { "frozen" } else { "active" } },
    });
    host.send_dev_tools_message(Some(message.to_string().as_bytes()));
}

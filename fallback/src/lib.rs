mod app;
mod client;
mod data;
mod frames;
mod pages;
mod permits;
mod shield;
mod wire;

use std::ffi::{c_int, c_void};

use cef::{App, Settings, args::Args, sys, *};
use odin_link::{News, Order};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn RunWinMain(
    _instance: *mut c_void,
    _command_line: *mut u16,
    _show: c_int,
    sandbox: *mut c_void,
    _version: *mut c_void,
) -> c_int {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let child = std::env::args().any(|argument| argument.starts_with("--type="));
    if child {
        let mut app: App = app::Program::new(true, None, None);
        return execute_process(Some(args.as_main_args()), Some(&mut app), sandbox.cast());
    }
    if !std::env::args().any(|argument| argument.trim_start_matches('-') == odin_link::LINKED) {
        return 2;
    }
    let Some((orders, news)) = wire::take() else { return 3 };
    let mut orders = std::io::BufReader::new(orders);
    let Ok(Some(Order::Setup(setup))) = odin_link::read::<Order>(&mut orders) else { return 4 };
    wire::speak(news);

    if setup.keep {
        permits::note_in(std::path::Path::new(&setup.storage).join("once.json"));
    }
    let mut app: App = app::Program::new(setup.silent, setup.cache_bytes, setup.proxy);
    let settings = Settings {
        windowless_rendering_enabled: 1,
        root_cache_path: setup.storage.as_str().into(),
        cache_path: if setup.keep { setup.storage.as_str().into() } else { Default::default() },
        persist_session_cookies: setup.keep as c_int,
        locale: setup.language.as_str().into(),
        accept_language_list: setup.accept_languages.as_str().into(),
        log_severity: LogSeverity::DISABLE,
        background_color: 0xFFFF_FFFF,
        disable_signal_handlers: 1,
        ..Default::default()
    };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), sandbox.cast()) == 0 {
        return 5;
    }
    pages::frame_rate(setup.frame_rate);
    wire::say(News::Ready { engine: format!("Chromium {}", sys::CHROME_VERSION_MAJOR) });
    wire::listen(orders);
    run_message_loop();
    pages::clear();
    shutdown();
    permits::end();
    0
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod address;
mod asks;
mod browser;
mod chromium;
mod cleaning;
mod downloads;
mod draw;
mod extensions;
mod fallback;
mod features;
mod find;
mod fonts;
mod frame;
mod keys;
mod limits;
mod page;
mod outside;
mod over;
mod palette;
mod panels;
mod player;
mod popout;
mod prefs;
mod probe;
mod ravens;
mod remote;
mod route;
mod saved;
mod settings;
mod shield;
mod sidebar;
mod sounds;
mod spaces;
mod stars;
mod start;
mod studio;
mod system;
mod theme;
mod tools;
mod updates;
mod view;
mod web;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use winit::event_loop::EventLoop;

use crate::browser::{App, Options, UserEvent};
use crate::system::Turn;

const ANSWER_WITHIN: Duration = Duration::from_secs(10);

fn profile_folder() -> PathBuf {
    if let Some(folder) = std::env::var_os("ODIN_PROFILE") {
        return folder.into();
    }
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("Odin").join("Profiles").join("default")
}

fn main() -> ExitCode {
    if let Some(done) = outside::serve(std::env::args_os().skip(1)) {
        return done;
    }
    let mut arguments = std::env::args_os().skip(1).map(|argument| argument.to_string_lossy().into_owned());
    let mut private = false;
    let mut urls = Vec::new();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--content-process" => {
                probe::run();
                if let Some(token) = arguments.next() {
                    servo::run_content_process(token);
                }
                return ExitCode::SUCCESS;
            }
            "--probe" => {
                probe::run();
                return ExitCode::SUCCESS;
            }
            "--forget-containers" => {
                servo_constellation::forget_containers();
                return ExitCode::SUCCESS;
            }
            "--sweep" => {
                system::sweep_patiently();
                return ExitCode::SUCCESS;
            }
            "--build-lists" => return shield::build_lists(arguments.next(), arguments.next()),
            "--private" | "--new-private" => private = true,
            "--after" => {
                if let Some(before) = arguments.next().and_then(|pid| pid.parse().ok()) {
                    system::wait_for(before);
                }
            }
            "--new-tab" => urls.push("odin://start".to_owned()),
            "--clean" => urls.push(browser::CLEAN.to_owned()),
            other if !other.starts_with('-') => urls.push(address::from_command_line(other)),
            _ => {}
        }
    }

    let profile = profile_folder();
    if let Err(error) = std::fs::create_dir_all(&profile) {
        eprintln!("The profile folder {} cannot be used: {error}", profile.display());
        return ExitCode::FAILURE;
    }
    let turn = if private { None } else { Some(system::take_turn(&profile, &urls)) };
    let lock = match turn {
        None => None,
        Some(Ok(Turn::Ours(file))) => Some(file),
        Some(Ok(Turn::HandedOver)) => return ExitCode::SUCCESS,
        Some(Err(error)) => {
            eprintln!("The profile in {} cannot be used: {error}", profile.display());
            return ExitCode::FAILURE;
        }
    };

    system::tie_children();
    let hidden = if private {
        match system::private_folder() {
            Ok(hidden) => Some(hidden),
            Err(error) => {
                eprintln!("A private window needs a folder of its own: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        std::thread::spawn(system::sweep);
        None
    };
    if let Some((folder, _)) = &hidden {
        unsafe {
            std::env::set_var("TMP", folder);
            std::env::set_var("TEMP", folder);
        }
    }

    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("the TLS provider is installed once");
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("the event loop starts");
    if !private {
        let proxy = event_loop.create_proxy();
        system::listen(&profile, move |urls| {
            let (taken, answer) = std::sync::mpsc::channel();
            proxy.send_event(UserEvent::Open(urls, taken)).is_ok() && answer.recv_timeout(ANSWER_WITHIN).is_ok()
        });
    }
    let test = std::env::var_os("ODIN_TEST").is_some();
    if test {
        remote::listen(event_loop.create_proxy());
    }
    let mut app = App::new(event_loop.create_proxy(), Options { profile, private, test, urls });
    let result = event_loop.run_app(&mut app);
    drop(app);
    drop(lock);
    if let Some((folder, file)) = hidden {
        drop(file);
        let _ = std::fs::remove_dir_all(folder);
    }
    if result.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

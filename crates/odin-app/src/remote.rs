use std::io::BufRead;
use std::path::PathBuf;

use serde::Deserialize;
use winit::event_loop::EventLoopProxy;

use crate::browser::UserEvent;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", tag = "do")]
pub enum Order {
    State,
    Open { text: String },
    Key { keys: String },
    Type { text: String },
    Compose { steps: Vec<String>, text: String },
    Move { x: f32, y: f32 },
    Click {
        x: f32,
        y: f32,
        #[serde(default)]
        right: bool,
        #[serde(default)]
        middle: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        times: Option<usize>,
    },
    Drag { x: f32, y: f32, to_x: f32, to_y: f32 },
    Wheel { x: f32, y: f32, by: f32 },
    Resize { width: f64, height: f64 },
    Script { code: String },
    Shot { path: PathBuf },
    Small {
        index: usize,
        #[serde(default)]
        click: Option<[f32; 2]>,
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        shot: Option<PathBuf>,
    },
    Set { settings: serde_json::Value },
    Files { paths: Vec<PathBuf> },
    Run { command: String },
    Hold { at: Option<f32> },
    Quit,
}

pub fn listen(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(order) => {
                    if proxy.send_event(UserEvent::Order(order)).is_err() {
                        return;
                    }
                }
                Err(error) => answer(&serde_json::json!({ "error": error.to_string() })),
            }
        }
        let _ = proxy.send_event(UserEvent::Order(Order::Quit));
    });
}

pub fn answer(value: &serde_json::Value) {
    println!("{value}");
}

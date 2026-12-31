use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::Value;

const GRAPHICS: [&str; 2] = ["libEGL.dll", "libGLESv2.dll"];

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("build") => match build() {
            Ok(program) => {
                println!("{}", program.display());
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("cargo xtask build    builds Odin and puts the graphics libraries next to it");
            ExitCode::FAILURE
        }
    }
}

fn build() -> Result<PathBuf, String> {
    let mut cargo = Command::new(env!("CARGO"))
        .args(["build", "--release", "-p", "odin-app", "--message-format=json-render-diagnostics"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut libraries = None;
    let mut program = None;
    for line in BufReader::new(cargo.stdout.take().expect("cargo has an output")).lines() {
        let Ok(message) = serde_json::from_str::<Value>(&line.map_err(|error| error.to_string())?) else {
            continue;
        };
        let from = message["package_id"].as_str().unwrap_or_default();
        if message["reason"] == "build-script-executed" && from.contains("mozangle") {
            let folder = Path::new(message["out_dir"].as_str().unwrap_or_default());
            if GRAPHICS.iter().all(|name| folder.join(name).is_file()) {
                libraries = Some(folder.to_owned());
            }
        }
        if message["reason"] == "compiler-artifact" && message["target"]["name"] == "odin" {
            program = message["executable"].as_str().map(PathBuf::from);
        }
    }
    if !cargo.wait().map_err(|error| error.to_string())?.success() {
        return Err("Odin was not built".into());
    }
    let program = program.ok_or("cargo did not name the program")?;
    let libraries = libraries.ok_or("the graphics libraries were not built")?;
    for name in GRAPHICS {
        std::fs::copy(libraries.join(name), program.with_file_name(name)).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(program)
}

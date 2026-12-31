use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::Value;

mod release;

const GRAPHICS: [&str; 2] = ["libEGL.dll", "libGLESv2.dll"];
const CHROMIUM: [&str; 3] = ["odin-fallback.exe", "odin-fallback.dll", "libcef.dll"];
const RUNTIME: &str = r"VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\msvcp140.dll";

fn main() -> ExitCode {
    let made = match std::env::args().nth(1).as_deref() {
        Some("build") => build(),
        Some("installer") => installer(),
        Some("update-key") => release::make_keys(),
        Some("release") => release::release(std::env::args().nth(2).map(PathBuf::from)),
        _ => Err("cargo xtask build        builds Odin and puts the graphics libraries next to it\n\
                  cargo xtask installer    builds Odin and packs it with its Chromium part into an installer\n\
                  cargo xtask update-key   makes the two keys that sign updates\n\
                  cargo xtask release      makes the installer and the signed description that Odin looks for.\n\
                                           Another key file can be named behind it."
            .into()),
    };
    match made {
        Ok(file) => {
            println!("{}", file.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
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

fn installer() -> Result<PathBuf, String> {
    let program = build()?;
    let folder = program.parent().ok_or("odin.exe lies in no folder")?;
    let chromium = folder.join("fallback");
    if let Some(name) = CHROMIUM.iter().find(|name| !chromium.join(name).is_file()) {
        return Err(format!("{} is missing. The README says how to build the Chromium part.", chromium.join(name).display()));
    }
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    write_licences(&own, "Cargo.toml", &folder.join("licences.html"))?;
    write_licences(&own, "fallback/Cargo.toml", &chromium.join("licences.html"))?;
    let runtime = visual_c_runtime()?;
    let compiler = inno_setup().ok_or("Inno Setup 7 is not installed: https://jrsoftware.org/isdl.php")?;
    let version = env!("CARGO_PKG_VERSION");
    let made = folder.join("installer");
    let script = own.join("installer/odin.iss");
    let packed = Command::new(compiler)
        .arg("/Qp")
        .arg(format!("/DVersion={version}"))
        .arg(format!("/DBuild={}", folder.display()))
        .arg(format!("/DRuntime={}", runtime.display()))
        .arg(format!("/O{}", made.display()))
        .arg(script)
        .stdout(Stdio::inherit())
        .status()
        .map_err(|error| error.to_string())?;
    if !packed.success() {
        return Err("The installer was not made".into());
    }
    Ok(made.join(format!("Odin-{version}-setup.exe")))
}

fn write_licences(own: &Path, manifest: &str, to: &Path) -> Result<(), String> {
    let written = Command::new(env!("CARGO"))
        .args(["about", "generate", "--fail", "--locked", "--config"])
        .arg(own.join("installer/about.toml"))
        .arg("--manifest-path")
        .arg(own.join(manifest))
        .arg("--output-file")
        .arg(to)
        .arg(own.join("installer/about.hbs"))
        .status()
        .map_err(|error| error.to_string())?;
    let failed = || format!("The licences of {manifest} were not written. cargo-about does that: cargo install cargo-about --locked");
    written.success().then_some(()).ok_or_else(failed)
}

fn inno_setup() -> Option<PathBuf> {
    ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|base| [Path::new(&base).join("Programs"), base.into()])
        .map(|base| base.join("Inno Setup 7").join("ISCC.exe"))
        .find(|compiler| compiler.is_file())
}

fn visual_c_runtime() -> Result<PathBuf, String> {
    let base = std::env::var_os("ProgramFiles(x86)").ok_or("ProgramFiles(x86) is not set")?;
    let found = Command::new(Path::new(&base).join("Microsoft Visual Studio/Installer/vswhere.exe"))
        .args(["-latest", "-products", "*", "-find", RUNTIME])
        .output()
        .map_err(|error| format!("vswhere: {error}"))?;
    let files = String::from_utf8_lossy(&found.stdout);
    let newest = files.lines().last().map(Path::new).and_then(Path::parent);
    newest.map(Path::to_owned).ok_or_else(|| "The Visual C++ runtime of Visual Studio was not found".into())
}

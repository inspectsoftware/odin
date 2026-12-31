use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};

const NAMES: [&str; 2] = ["main", "spare"];

fn said(what: &Path) -> impl Fn(std::io::Error) -> String {
    move |error| format!("{}: {error}", what.display())
}

fn secrets() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE").ok_or("USERPROFILE is not set")?;
    Ok(Path::new(&home).join(".odin"))
}

fn public_keys() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../odin-keep/keys")
}

fn secret_file(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("update-key-{name}.pk8"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn make_keys() -> Result<PathBuf, String> {
    make_keys_in(&secrets()?, &public_keys())
}

fn make_keys_in(secret: &Path, public: &Path) -> Result<PathBuf, String> {
    let old = NAMES.map(|name| secret_file(secret, name)).into_iter().chain(NAMES.map(|name| public.join(format!("{name}.txt")))).find(|file| file.exists());
    if let Some(old) = old {
        return Err(format!("{} exists. Installed copies of Odin only accept the keys they know, so keys are never replaced.", old.display()));
    }
    for folder in [secret, public] {
        fs::create_dir_all(folder).map_err(said(folder))?;
    }
    for name in NAMES {
        let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|error| error.to_string())?;
        let pair = Ed25519KeyPair::from_pkcs8(made.as_ref()).map_err(|error| error.to_string())?;
        let file = secret_file(secret, name);
        let mut new = fs::File::create_new(&file).map_err(said(&file))?;
        new.write_all(made.as_ref()).and_then(|()| new.sync_all()).map_err(said(&file))?;
        let file = public.join(format!("{name}.txt"));
        fs::write(&file, format!("{}\n", hex(pair.public_key().as_ref()))).map_err(said(&file))?;
    }
    Ok(secret.to_owned())
}

fn read_key(file: &Path, public: &Path) -> Result<Ed25519KeyPair, String> {
    let bytes = fs::read(file).map_err(said(file))?;
    let pair = Ed25519KeyPair::from_pkcs8(&bytes).map_err(|error| format!("{} is not a key: {error}", file.display()))?;
    let own = hex(pair.public_key().as_ref());
    let known = NAMES.iter().any(|name| fs::read_to_string(public.join(format!("{name}.txt"))).is_ok_and(|key| key.trim() == own));
    known.then_some(pair).ok_or_else(|| format!("Odin does not know the key in {}, so it would refuse the update.", file.display()))
}

fn put_together(setup: &Path, version: &str, key: &Ed25519KeyPair, folder: &Path) -> Result<(), String> {
    let name = setup.file_name().and_then(|name| name.to_str()).ok_or("the installer has no name")?;
    let bytes = fs::read(setup).map_err(said(setup))?;
    let description = serde_json::json!({ "version": version, "file": name, "size": bytes.len(), "sha256": hex(&Sha256::digest(&bytes)) }).to_string();
    let signature = key.sign(description.as_bytes());
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(said(folder))?;
    }
    fs::create_dir_all(folder).map_err(said(folder))?;
    for (name, bytes) in [(name, &bytes[..]), ("latest.json", description.as_bytes()), ("latest.json.sig", signature.as_ref())] {
        let file = folder.join(name);
        fs::write(&file, bytes).map_err(said(&file))?;
    }
    Ok(())
}

pub fn release(key: Option<PathBuf>) -> Result<PathBuf, String> {
    let file = match key {
        Some(file) => file,
        None => secret_file(&secrets()?, NAMES[0]),
    };
    let key = read_key(&file, &public_keys())?;
    let setup = crate::installer()?;
    let folder = setup.parent().and_then(Path::parent).ok_or("the installer lies in no folder")?.join("release");
    put_together(&setup, env!("CARGO_PKG_VERSION"), &key, &folder)?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("odin-xtask-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn keys_are_never_replaced() {
        let folder = Folder::new("keys");
        let (secret, public) = (folder.0.join("secret"), folder.0.join("public"));
        make_keys_in(&secret, &public).unwrap();
        let before = NAMES.map(|name| fs::read(secret_file(&secret, name)).unwrap());
        assert_ne!(before[0], before[1]);
        assert!(make_keys_in(&secret, &public).unwrap_err().contains("exists"));
        fs::remove_file(secret_file(&secret, "main")).unwrap();
        assert!(make_keys_in(&secret, &public).unwrap_err().contains("exists"));
        assert_eq!(fs::read(secret_file(&secret, "spare")).unwrap(), before[1]);
    }

    #[test]
    fn a_missing_damaged_or_unknown_key_stops_a_release() {
        let folder = Folder::new("bad-keys");
        let (secret, public) = (folder.0.join("secret"), folder.0.join("public"));
        make_keys_in(&secret, &public).unwrap();
        for name in NAMES {
            assert!(read_key(&secret_file(&secret, name), &public).is_ok());
        }
        assert!(read_key(&folder.0.join("nothing"), &public).is_err());
        fs::write(folder.0.join("damaged"), "damaged").unwrap();
        assert!(read_key(&folder.0.join("damaged"), &public).unwrap_err().contains("is not a key"));
        let (other, others) = (folder.0.join("other"), folder.0.join("others"));
        make_keys_in(&other, &others).unwrap();
        assert!(read_key(&secret_file(&other, "main"), &public).unwrap_err().contains("does not know"));
    }

    #[test]
    fn a_release_describes_and_signs_its_installer() {
        let folder = Folder::new("release");
        let (secret, public, made) = (folder.0.join("secret"), folder.0.join("public"), folder.0.join("release"));
        make_keys_in(&secret, &public).unwrap();
        let key = read_key(&secret_file(&secret, "main"), &public).unwrap();
        let setup = folder.0.join("Odin-1.2.3-setup.exe");
        fs::write(&setup, "setup").unwrap();
        fs::create_dir_all(&made).unwrap();
        fs::write(made.join("Odin-1.2.2-setup.exe"), "old").unwrap();
        put_together(&setup, "1.2.3", &key, &made).unwrap();

        let description = fs::read(made.join("latest.json")).unwrap();
        let signature = fs::read(made.join("latest.json.sig")).unwrap();
        assert_eq!(signature.len(), 64);
        UnparsedPublicKey::new(&ED25519, key.public_key().as_ref()).verify(&description, &signature).unwrap();
        let described: serde_json::Value = serde_json::from_slice(&description).unwrap();
        assert_eq!((&described["version"], &described["file"], &described["size"]), (&"1.2.3".into(), &"Odin-1.2.3-setup.exe".into(), &5.into()));
        assert_eq!(fs::read_dir(&made).unwrap().count(), 3);
    }
}

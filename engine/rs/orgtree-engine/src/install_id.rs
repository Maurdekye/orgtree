//! Which install this is: a random id of its own, in `<data>/install.json`
//! (docs/rust-engine/remote-org.md, "Which engine is it").
//!
//! The path of a data folder does not say it. Two PCs whose Windows users have
//! the same name keep their data under the same path, and every Docker
//! engine's folder is `/data`.
//!
//! The id only tells two installs apart; nothing that must last hangs on it. It
//! is made anew when the file is gone (a restored backup leaves it out) and, on
//! a desktop, when the folder or the computer is not the one the file was made
//! in: a data folder copied to another PC is another install. A standalone
//! engine keeps it, because a container has a new computer name every time.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "install.json";

#[derive(Serialize, Deserialize)]
struct Saved {
    id: String,
    #[serde(default)]
    computer: String,
    #[serde(default)]
    folder: String,
}

/// This install's id. A folder that cannot be written gets one for this run only.
#[logged]
pub fn open(root: &Path, computer: &str, standalone: bool) -> String {
    let path = root.join(FILE);
    let folder = root.to_string_lossy().to_string();
    let saved = std::fs::read(&path).ok().filter(|bytes| bytes.len() <= 4096).and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok());
    if let Some(saved) = saved {
        if uuid::Uuid::parse_str(&saved.id).is_ok() && (standalone || (saved.computer == computer && saved.folder == folder)) {
            return saved.id;
        }
        tracing::info!("this data folder was made on another computer or in another place; it gets an install id of its own");
    }
    let saved = Saved { id: uuid::Uuid::new_v4().to_string(), computer: computer.into(), folder };
    if let Err(error) = write(&path, &saved) {
        tracing::warn!(error = %error, "the install id could not be saved; it holds for this run only");
    }
    saved.id
}

#[nolog]
fn write(path: &Path, saved: &Saved) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".install-{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        file.write_all(&serde_json::to_vec(saved)?)?;
        file.sync_all()?;
        drop(file);
        crate::client_tokens::replace(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::testkit::Root;

    #[test]
    fn an_install_keeps_its_id_and_a_copy_gets_another() {
        let (root, copy) = (Root::new(), Root::new());
        let id = open(&root.0, "PC1", false);
        assert_eq!(open(&root.0, "PC1", false), id, "the next start");
        std::fs::copy(root.0.join(FILE), copy.0.join(FILE)).unwrap();
        let other = open(&copy.0, "PC1", false);
        assert_ne!(other, id, "copied to another folder");
        assert_eq!(open(&copy.0, "PC1", false), other);
        assert_ne!(open(&root.0, "PC2", false), id, "the same folder on another computer");
        std::fs::remove_file(root.0.join(FILE)).unwrap();
        assert_ne!(open(&root.0, "PC2", false), id, "a restored folder without the file");
    }

    #[test]
    fn a_standalone_engine_keeps_its_id_when_its_container_is_replaced() {
        let root = Root::new();
        let id = open(&root.0, "3f0c9a1b2c3d", true);
        assert_eq!(open(&root.0, "77aa01ff9e2b", true), id);
        std::fs::write(root.0.join(FILE), b"{ not json").unwrap();
        assert_ne!(open(&root.0, "77aa01ff9e2b", true), id, "a damaged file is replaced");
    }
}

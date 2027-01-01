//! The recovery key: made once, sealed in the data folder, shown to the user
//! alone. Without it nobody can open the backups, so it is also what is typed
//! in on another computer.
use std::path::Path;

use anyhow::{anyhow, Result};
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};

use crate::mqtt::seal;

const KEY_FILE: &str = "backup-recovery.key";
const FILE: &str = "backup-recovery.json";
const AAD: &[u8] = b"orgtree-backup-recovery-v1";
/// no letters that are taken for others: 32 of them, 5 bits each
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[nolog]
fn grouped(letters: &[char]) -> String {
    letters.chunks(5).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// Eight groups of five, 200 random bits.
#[nolog]
pub fn new() -> Result<String> {
    let mut bytes = [0u8; 40];
    SystemRandom::new().fill(&mut bytes).map_err(|_| anyhow!("no system randomness for a key"))?;
    Ok(grouped(&bytes.iter().map(|b| LETTERS[usize::from(b % 32)] as char).collect::<Vec<_>>()))
}

/// As typed by a person: any case, with or without the dashes.
#[nolog]
pub fn read(typed: &str) -> Option<String> {
    let letters: Vec<char> = typed.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect();
    (letters.len() == 40 && letters.iter().all(|c| u8::try_from(*c).is_ok_and(|b| LETTERS.contains(&b)))).then(|| grouped(&letters))
}

#[nolog]
pub fn load(secrets: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(secrets.join(FILE)).ok()?).ok()?;
    let sealed = base64::engine::general_purpose::STANDARD.decode(v["sealed"].as_str()?).ok()?;
    let key = seal::load_or_create_named(secrets, KEY_FILE).ok()?;
    String::from_utf8(seal::unseal_with_aad(&key, AAD, &sealed).ok()?).ok()
}

#[nolog]
pub fn store(secrets: &Path, recovery: &str) -> Result<()> {
    // sealed on another computer: that sealing key cannot be opened here
    let key = seal::load_or_create_named(secrets, KEY_FILE).or_else(|_| seal::replace_named(secrets, KEY_FILE)).map_err(|e| anyhow!(e))?;
    let sealed = seal::seal_with_aad(&key, AAD, recovery.as_bytes()).map_err(|e| anyhow!(e))?;
    let tmp = secrets.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, serde_json::json!({"sealed": base64::engine::general_purpose::STANDARD.encode(sealed)}).to_string())?;
    Ok(std::fs::rename(tmp, secrets.join(FILE))?)
}

/// The keys of earlier backup folders, newest last.
const EARLIER: &str = "backup-recovery-earlier.json";

#[nolog]
fn sealed_earlier(secrets: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(secrets.join(EARLIER)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

#[nolog]
pub fn earlier(secrets: &Path) -> Vec<String> {
    let Ok(key) = seal::load_or_create_named(secrets, KEY_FILE) else { return vec![] };
    sealed_earlier(secrets).iter()
        .filter_map(|v| String::from_utf8(seal::unseal_with_aad(&key, AAD, &base64::engine::general_purpose::STANDARD.decode(v.as_str()?).ok()?).ok()?).ok()).collect()
}

#[nolog]
pub fn keep_earlier(secrets: &Path, recovery: &str) -> Result<()> {
    if earlier(secrets).iter().any(|k| k == recovery) {
        return Ok(());
    }
    let key = seal::load_or_create_named(secrets, KEY_FILE).map_err(|e| anyhow!(e))?;
    let mut all = sealed_earlier(secrets);
    all.push(base64::engine::general_purpose::STANDARD.encode(seal::seal_with_aad(&key, AAD, recovery.as_bytes()).map_err(|e| anyhow!(e))?).into());
    let tmp = secrets.join(format!("{EARLIER}.tmp"));
    std::fs::write(&tmp, serde_json::Value::from(all).to_string())?;
    Ok(std::fs::rename(tmp, secrets.join(EARLIER))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_survives_the_file_and_the_typing() {
        let dir = std::env::temp_dir().join(crate::util::uid("backup-key-"));
        std::fs::create_dir_all(&dir).unwrap();
        let k = new().unwrap();
        assert_eq!(k.len(), 47);
        store(&dir, &k).unwrap();
        assert!(!std::fs::read_to_string(dir.join(FILE)).unwrap().contains(&k[..5]));
        assert_eq!(load(&dir).as_deref(), Some(k.as_str()));
        let next = new().unwrap();
        for _ in 0..2 {
            keep_earlier(&dir, &k).unwrap();
        }
        store(&dir, &next).unwrap();
        assert_eq!((earlier(&dir), load(&dir)), (vec![k.clone()], Some(next)));
        assert!(!std::fs::read_to_string(dir.join(EARLIER)).unwrap().contains(&k[..5]));
        assert_eq!(read(&format!(" {} ", k.to_lowercase().replace('-', " "))).as_deref(), Some(k.as_str()));
        assert_eq!(read(&k[1..]), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

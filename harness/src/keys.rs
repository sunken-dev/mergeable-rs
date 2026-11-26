//! RSA key the harness hands to the SUT as its GitHub App private key.
//!
//! The key is generated once and cached under `target/harness/` so that runs do
//! not pay for RSA key generation each time. It only ever signs JWTs that the
//! fake GitHub accepts; it is never committed.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use anyhow::{Context as _, bail};
use rsa::PrivateKey;
use rsa::pkcs1::{DecodeRsaPrivateKey as _, EncodeRsaPrivateKey as _, LineEnding};

const KEY_BITS: usize = 2048;

/// Path of the cached key, `<workspace>/target/harness/test-private-key.pem`.
#[must_use]
pub fn cached_key_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/harness/test-private-key.pem")
}

/// The PKCS#1 PEM of the harness test key; generated on first use. Every call
/// in a process returns the same key, and it is the key in the cache file.
///
/// # Errors
/// Fails when the cache file can be neither read as a valid key nor written.
pub fn test_private_key_pem() -> anyhow::Result<&'static str> {
    static PEM: OnceLock<String> = OnceLock::new();
    static INIT: Mutex<()> = Mutex::new(());
    if let Some(pem) = PEM.get() {
        return Ok(pem);
    }
    let _guard = INIT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(pem) = PEM.get() {
        return Ok(pem);
    }
    let pem = load_or_generate(&cached_key_path())?;
    Ok(PEM.get_or_init(|| pem))
}

/// Returns the valid key stored at `path`, creating it first if needed.
///
/// Concurrent callers, in this or other processes, all return the key that
/// ends up on disk: a new key is published with a hard link, which fails
/// instead of replacing a key another caller published first.
fn load_or_generate(path: &Path) -> anyhow::Result<String> {
    if let Some(pem) = read_valid(path) {
        return Ok(pem);
    }
    let key = PrivateKey::new(&mut rand::rng(), KEY_BITS).context("generating RSA test key")?;
    let pem = key
        .to_pkcs1_pem(LineEnding::LF)
        .context("encoding RSA test key")?
        .to_string();
    let dir = path.parent().context("key path has no parent directory")?;
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let tmp = unique_tmp_path(path);
    fs::write(&tmp, &pem).with_context(|| format!("writing {}", tmp.display()))?;
    let published = publish(&tmp, path);
    let _ = fs::remove_file(&tmp);
    if published.with_context(|| format!("publishing {}", path.display()))? {
        return Ok(pem);
    }
    match read_valid(path) {
        Some(pem) => Ok(pem),
        None => bail!("{} exists but holds no valid key", path.display()),
    }
}

/// Links `tmp` to `path`; `Ok(false)` when a valid key is already there.
fn publish(tmp: &Path, path: &Path) -> std::io::Result<bool> {
    if path.exists() && read_valid(path).is_none() {
        match fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    match fs::hard_link(tmp, path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

fn read_valid(path: &Path) -> Option<String> {
    let pem = fs::read_to_string(path).ok()?;
    PrivateKey::from_pkcs1_pem(&pem).is_ok().then_some(pem)
}

fn unique_tmp_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}-{n}.tmp", std::process::id()));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::traits::PublicKeyParts as _;

    /// A fresh, empty directory under `target/harness/keys-test/`.
    fn fresh_dir(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/harness/keys-test")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_key_is_a_2048_bit_pkcs1_rsa_key() {
        let pem = test_private_key_pem().unwrap();
        assert!(pem.starts_with("-----BEGIN RSA PRIVATE KEY-----\n"));
        let key = PrivateKey::from_pkcs1_pem(pem).unwrap();
        assert_eq!(key.size() * 8, KEY_BITS);
    }

    #[test]
    fn test_key_is_cached_on_disk() {
        let pem = test_private_key_pem().unwrap();
        let on_disk = fs::read_to_string(cached_key_path()).unwrap();
        assert!(
            on_disk == pem,
            "cached key file differs from the key in use"
        );
    }

    #[test]
    fn concurrent_first_use_yields_one_key_matching_the_file() {
        let path = fresh_dir("concurrent").join("key.pem");
        let pems: Vec<String> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|_| s.spawn(|| load_or_generate(&path).unwrap()))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(
            pems.iter().all(|pem| *pem == on_disk),
            "callers got different keys or a key other than the cached one"
        );
        let leftovers: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|n| n != "key.pem")
            .collect();
        assert!(leftovers.is_empty(), "temporary files left: {leftovers:?}");
    }

    #[test]
    fn invalid_cache_file_is_replaced() {
        let path = fresh_dir("invalid").join("key.pem");
        fs::write(&path, "not a key").unwrap();
        let pem = load_or_generate(&path).unwrap();
        assert!(PrivateKey::from_pkcs1_pem(&pem).is_ok());
        assert!(
            fs::read_to_string(&path).unwrap() == pem,
            "file not replaced"
        );
    }

    #[test]
    fn existing_valid_key_is_reused() {
        let path = fresh_dir("reuse").join("key.pem");
        let first = load_or_generate(&path).unwrap();
        let second = load_or_generate(&path).unwrap();
        assert!(first == second, "a second call generated a new key");
    }
}

//! HTTP helpers: blocking client, downloads with SHA-256 verification.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

pub type Result<T> = std::result::Result<T, String>;

pub fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent("Ryause-Launcher/1.0")
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| format!("http client: {e}"))
}

pub fn get_text(url: &str) -> Result<String> {
    let resp = client()?.get(url).send().map_err(|e| format!("GET {url}: {e}"))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("read {url}: {e}"))?;
    if !status.is_success() {
        return Err(format!("GET {url} -> {status}: {}", truncate(&text, 200)));
    }
    Ok(text)
}

pub fn get_json(url: &str) -> Result<serde_json::Value> {
    let text = get_text(url)?;
    serde_json::from_str(&text).map_err(|e| format!("parse {url}: {e}"))
}

/// Download `url` to `path` (creating parent dirs). When `expected_hash` is
/// non-empty the file is verified afterwards: 64 hex chars = SHA-256 (payload
/// manifests), 40 hex chars = SHA-1 (Mojang version json). Returns the size.
pub fn download_file(url: &str, path: &Path, expected_hash: &str) -> Result<u64> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let mut resp = client()?.get(url).send().map_err(|e| format!("GET {url}: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("GET {url} -> {status}"));
    }
    let tmp = path.with_extension("part");
    let mut file = std::fs::File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = resp.read(&mut buf).map_err(|e| format!("read {url}: {e}"))?;
        if n == 0 {
            break;
        }
        use std::io::Write;
        file.write_all(&buf[..n]).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        total += n as u64;
    }
    drop(file);
    if !expected_hash.is_empty() {
        let (actual, kind) = match expected_hash.len() {
            64 => (sha256_file(&tmp)?, "SHA-256"),
            40 => (sha1_file(&tmp)?, "SHA-1"),
            _ => (String::new(), "unknown-length hash"),
        };
        if !kind.starts_with("unknown") && !actual.eq_ignore_ascii_case(expected_hash) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "{kind} mismatch for {} (got {actual}, expected {expected_hash})",
                path.display()
            ));
        }
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(total)
}

pub fn sha1_file(path: &Path) -> Result<String> {
    use sha1::Digest as _;
    let mut file = std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = sha1::Sha1::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_known_vectors() {
        let dir = std::env::temp_dir().join("ryause-launcher-hash-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("abc.bin");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(sha1_file(&file).unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_file(&file);
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}…", &s[..max])
    }
}

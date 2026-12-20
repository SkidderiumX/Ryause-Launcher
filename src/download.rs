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

/// Download `url` to `path` (creating parent dirs). When `expected_sha256` is
/// non-empty the file is verified afterwards. Returns the file size.
pub fn download_file(url: &str, path: &Path, expected_sha256: &str) -> Result<u64> {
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
    if !expected_sha256.is_empty() {
        let actual = sha256_file(&tmp)?;
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "SHA-256 mismatch for {} (got {actual}, expected {expected_sha256})",
                path.display()
            ));
        }
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(total)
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

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}…", &s[..max])
    }
}

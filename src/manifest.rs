//! Release/Beta payload manifests (see the Ryause-Versions repo for the schema).

use crate::download::{get_text, Result};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct ManifestEntry {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub jar: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub mc: String,
    #[serde(default)]
    pub forge: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub updated: String,
    pub latest: ManifestEntry,
    #[serde(default)]
    pub versions: Vec<ManifestEntry>,
}

pub fn fetch(url: &str) -> Result<Manifest> {
    let text = get_text(url)?;
    serde_json::from_str::<Manifest>(&text).map_err(|e| format!("parse manifest {url}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_shape() {
        let text = r#"{
          "schema": 1, "channel": "release", "updated": "2026-12-20",
          "latest": {"id":"122026+11","name":"Ryause 122026+11","jar":"https://example.invalid/x.jar",
                     "sha256":"abc","mc":"1.8.9","forge":"1.8.9-11.15.1.2318","notes":"hi"},
          "versions": []
        }"#;
        let m: Manifest = serde_json::from_str(text).unwrap();
        assert_eq!(m.latest.id, "122026+11");
        assert_eq!(m.latest.mc, "1.8.9");
    }
}

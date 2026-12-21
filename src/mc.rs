//! Vanilla 1.8.9 + Forge 11.15.1.2318 resolving and downloading.
//!
//! The 1.8.9 Forge installer has no headless client-install mode (only a GUI
//! that targets the Mojang launcher), so Forge is installed the way the
//! installer itself does it: extract `install_profile.json`'s versionInfo and
//! the embedded universal jar from the installer into
//! `versions/<FORGE_ID>/`, then launch that version like any other.

use crate::config::MC_VERSION;
use crate::download::{download_file, get_json, Result};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const VERSION_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const FORGE_INSTALLER_URL: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge/1.8.9-11.15.1.2318-1.8.9/forge-1.8.9-11.15.1.2318-1.8.9-installer.jar";
pub const FORGE_ID: &str = "1.8.9-forge1.8.9-11.15.1.2318-1.8.9";

#[derive(Clone, Debug, Default)]
pub struct Library {
    pub artifact_path: Option<String>,
    pub artifact_url: Option<String>,
    pub natives_path: Option<String>,
    pub natives_url: Option<String>,
}

pub struct ResolvedVersion {
    pub id: String,
    pub main_class: String,
    pub minecraft_arguments: String,
    pub client_jar: PathBuf,
    pub libraries: Vec<Library>,
    pub asset_index_id: String,
    pub asset_index_url: String,
}

fn os_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

/// Very small subset of Mojang's library rules: when rules are present the
/// library starts disallowed and the last matching rule wins (so an
/// "allow osx only" library stays out on Windows). os.name is compared
/// against this platform; features are ignored (treated as matching).
fn rules_allow(rules: Option<&Value>) -> bool {
    let Some(rules) = rules.and_then(|v| v.as_array()) else {
        return true;
    };
    let mut allow = false;
    for rule in rules {
        let want = rule.get("action").and_then(|v| v.as_str()) == Some("allow");
        let matches = match rule.get("os") {
            None => true,
            Some(os) => os.get("name").and_then(|v| v.as_str()) == Some(os_name()),
        };
        if matches {
            allow = want;
        }
    }
    allow
}

fn parse_libraries(json: &Value) -> Vec<Library> {
    let mut out = Vec::new();
    let Some(libs) = json.get("libraries").and_then(|v| v.as_array()) else {
        return out;
    };
    let natives_key = format!("natives-{}", os_name());
    for lib in libs {
        if !rules_allow(lib.get("rules")) {
            continue;
        }
        let downloads = lib.get("downloads");
        let artifact = downloads.and_then(|d| d.get("artifact"));
        let mut entry = Library {
            artifact_path: artifact.and_then(|a| a.get("path")).and_then(|v| v.as_str()).map(str::to_string),
            artifact_url: artifact.and_then(|a| a.get("url")).and_then(|v| v.as_str()).map(str::to_string),
            natives_path: None,
            natives_url: None,
        };
        if let Some(classifiers) = downloads.and_then(|d| d.get("classifiers")) {
            if let Some(nat) = classifiers.get(&natives_key) {
                entry.natives_path = nat.get("path").and_then(|v| v.as_str()).map(str::to_string);
                entry.natives_url = nat.get("url").and_then(|v| v.as_str()).map(str::to_string);
            }
        }
        // Libraries without downloads at all (Forge's own entries) get a maven path.
        // Entries that have downloads but no artifact are classifier-only (natives)
        // and must not get an invented artifact path.
        // The forge artifact itself only exists as -universal.jar on the Forge maven,
        // net.minecraft artifacts live on libraries.minecraft.net, everything else
        // tries the entry's own url base first, then the Forge maven.
        if entry.artifact_path.is_none() && downloads.is_none() {
            if let Some(name) = lib.get("name").and_then(|v| v.as_str()) {
                let parts: Vec<&str> = name.split(':').collect();
                if parts.len() >= 3 {
                    let classifier = if parts[0] == "net.minecraftforge" && parts[1] == "forge" {
                        "-universal"
                    } else {
                        ""
                    };
                    let path = format!(
                        "{}/{}/{}/{}-{}{}.jar",
                        parts[0].replace('.', "/"),
                        parts[1],
                        parts[2],
                        parts[1],
                        parts[2],
                        classifier
                    );
                    let base = lib
                        .get("url")
                        .and_then(|v| v.as_str())
                        .map(|u| u.trim_end_matches('/').to_string())
                        .unwrap_or_else(|| {
                            if parts[0] == "net.minecraft" {
                                "https://libraries.minecraft.net".to_string()
                            } else {
                                "https://maven.minecraftforge.net".to_string()
                            }
                        });
                    entry.artifact_url = Some(format!("{base}/{path}"));
                    entry.artifact_path = Some(path);
                }
            }
        }
        if entry.artifact_path.is_some() {
            out.push(entry);
        }
    }
    out
}

fn version_json_url(id: &str) -> Result<String> {
    let manifest = get_json(VERSION_MANIFEST)?;
    let versions = manifest
        .get("versions")
        .and_then(|v| v.as_array())
        .ok_or("version manifest has no versions array")?;
    for v in versions {
        if v.get("id").and_then(|x| x.as_str()) == Some(id) {
            return v
                .get("url")
                .and_then(|x| x.as_str())
                .map(str::to_string)
                .ok_or_else(|| format!("version {id} has no url"));
        }
    }
    Err(format!("version {id} not found in Mojang manifest"))
}

pub fn ensure_vanilla(game_dir: &Path, log: &mut dyn FnMut(String)) -> Result<ResolvedVersion> {
    let url = version_json_url(MC_VERSION)?;
    let json = get_json(&url)?;
    let client_meta = json
        .get("downloads")
        .and_then(|d| d.get("client"))
        .ok_or("1.8.9 json has no client download")?;
    let client_url = client_meta.get("url").and_then(|v| v.as_str()).unwrap_or("");
    let client_sha = client_meta.get("sha1").and_then(|v| v.as_str()).unwrap_or("");
    let jar_path = game_dir.join("versions").join(MC_VERSION).join(format!("{MC_VERSION}.jar"));
    if !jar_path.is_file() {
        log(format!("Downloading Minecraft {MC_VERSION} client…"));
        download_file(client_url, &jar_path, client_sha)?;
    }
    let asset_index = json.get("assetIndex").cloned().unwrap_or(Value::Null);
    Ok(ResolvedVersion {
        id: MC_VERSION.to_string(),
        main_class: json
            .get("mainClass")
            .and_then(|v| v.as_str())
            .unwrap_or("net.minecraft.client.main.Main")
            .to_string(),
        minecraft_arguments: json
            .get("minecraftArguments")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        client_jar: jar_path,
        libraries: parse_libraries(&json),
        asset_index_id: asset_index
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or(MC_VERSION)
            .to_string(),
        asset_index_url: asset_index
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    })
}

pub fn ensure_forge(game_dir: &Path, log: &mut dyn FnMut(String)) -> Result<ResolvedVersion> {
    let forge_dir = game_dir.join("versions").join(FORGE_ID);
    let forge_json_path = forge_dir.join(format!("{FORGE_ID}.json"));
    let forge_jar_path = forge_dir.join(format!("{FORGE_ID}.jar"));
    if !forge_json_path.is_file() || !forge_jar_path.is_file() {
        let installer = game_dir.join("forge-installer.jar");
        if !installer.is_file() {
            log(format!("Downloading Forge {FORGE_ID} installer…"));
            download_file(FORGE_INSTALLER_URL, &installer, "")?;
        }
        log("Installing Forge from the official installer…".to_string());
        install_forge_from_installer(&installer, &forge_dir)?;
    }
    let text = std::fs::read_to_string(&forge_json_path)
        .map_err(|e| format!("read {}: {e}", forge_json_path.display()))?;
    let json: Value = serde_json::from_str(&text).map_err(|e| format!("parse forge json: {e}"))?;
    let vanilla = ensure_vanilla(game_dir, log)?;
    let mut libraries = parse_libraries(&json);
    libraries.extend(vanilla.libraries.iter().cloned());
    Ok(ResolvedVersion {
        id: FORGE_ID.to_string(),
        main_class: json
            .get("mainClass")
            .and_then(|v| v.as_str())
            .unwrap_or("net.minecraft.launchwrapper.Launch")
            .to_string(),
        minecraft_arguments: json
            .get("minecraftArguments")
            .and_then(|v| v.as_str())
            .unwrap_or(&vanilla.minecraft_arguments)
            .to_string(),
        // The Forge version inherits the vanilla jar ("jar": "1.8.9"): the
        // vanilla client must be on the classpath (FML's deobfuscator reads
        // net.minecraft classes from it); the Forge universal jar comes in
        // through the libraries list instead.
        client_jar: vanilla.client_jar.clone(),
        libraries,
        asset_index_id: vanilla.asset_index_id.clone(),
        asset_index_url: vanilla.asset_index_url.clone(),
    })
}

/// Extract `install_profile.json`'s `versionInfo` (the Forge version json) and
/// the embedded universal jar from the installer, mirroring what its GUI
/// client install writes into `versions/<id>/`.
fn install_forge_from_installer(installer: &Path, forge_dir: &Path) -> Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(forge_dir)
        .map_err(|e| format!("mkdir {}: {e}", forge_dir.display()))?;
    let file = std::fs::File::open(installer)
        .map_err(|e| format!("open {}: {e}", installer.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| format!("open installer {}: {e}", installer.display()))?;

    let mut profile_text = String::new();
    zip.by_name("install_profile.json")
        .map_err(|e| format!("installer has no install_profile.json: {e}"))?
        .read_to_string(&mut profile_text)
        .map_err(|e| format!("read install_profile.json: {e}"))?;
    let profile: Value =
        serde_json::from_str(&profile_text).map_err(|e| format!("parse install_profile.json: {e}"))?;
    let version_info = profile
        .get("versionInfo")
        .ok_or("install_profile.json has no versionInfo")?;
    let universal_name = profile
        .pointer("/install/filePath")
        .and_then(|v| v.as_str())
        .unwrap_or("forge-1.8.9-11.15.1.2318-1.8.9-universal.jar");

    let json_path = forge_dir.join(format!("{FORGE_ID}.json"));
    std::fs::write(
        &json_path,
        serde_json::to_string_pretty(version_info).map_err(|e| format!("serialize forge json: {e}"))?,
    )
    .map_err(|e| format!("write {}: {e}", json_path.display()))?;

    let jar_path = forge_dir.join(format!("{FORGE_ID}.jar"));
    let mut entry = zip
        .by_name(universal_name)
        .map_err(|e| format!("installer has no {universal_name}: {e}"))?;
    let mut out = std::fs::File::create(&jar_path)
        .map_err(|e| format!("create {}: {e}", jar_path.display()))?;
    std::io::copy(&mut entry, &mut out).map_err(|e| format!("extract {universal_name}: {e}"))?;
    Ok(())
}

pub fn ensure_libraries(game_dir: &Path, libs: &[Library], log: &mut dyn FnMut(String)) -> Result<Vec<PathBuf>> {
    let libraries_dir = game_dir.join("libraries");
    let natives_dir = game_dir.join("versions").join(FORGE_ID).join("natives");
    std::fs::create_dir_all(&natives_dir).ok();
    let mut classpath: Vec<PathBuf> = Vec::new();
    let mut downloaded = 0usize;
    for lib in libs {
        if let (Some(rel), Some(url)) = (&lib.artifact_path, &lib.artifact_url) {
            let dest = libraries_dir.join(rel);
            if !dest.is_file() {
                download_with_fallbacks(url, rel, &dest)?;
                downloaded += 1;
                if downloaded % 20 == 0 {
                    log(format!("Downloading libraries… ({downloaded} so far)"));
                }
            }
            classpath.push(dest);
        }
        if let (Some(rel), Some(url)) = (&lib.natives_path, &lib.natives_url) {
            let jar = libraries_dir.join(rel);
            if !jar.is_file() {
                download_with_fallbacks(url, rel, &jar)?;
            }
            extract_natives(&jar, &natives_dir);
        }
    }
    Ok(classpath)
}

/// Try the library's own URL first, then the well-known maven mirrors.
/// Forge's maven 301-redirects on some paths and 404s on others
/// (e.g. the plain forge jar, which only exists as -universal).
fn download_with_fallbacks(primary_url: &str, rel_path: &str, dest: &Path) -> Result<()> {
    let mut candidates = vec![primary_url.to_string()];
    for base in [
        "https://maven.minecraftforge.net",
        "https://files.minecraftforge.net/maven",
        "https://libraries.minecraft.net",
        "https://repo1.maven.org/maven2",
    ] {
        let url = format!("{base}/{rel_path}");
        if !candidates.contains(&url) {
            candidates.push(url);
        }
    }
    let mut last_err = String::new();
    for url in &candidates {
        match download_file(url, dest, "") {
            Ok(_) => return Ok(()),
            Err(e) => last_err = e,
        }
    }
    Err(format!("could not download {rel_path} from any mirror (last: {last_err})"))
}

fn extract_natives(jar: &Path, natives_dir: &Path) {
    let Ok(file) = std::fs::File::open(jar) else { return };
    let Ok(mut zip) = zip::ZipArchive::new(file) else { return };
    for i in 0..zip.len() {
        let Ok(mut entry) = zip.by_index(i) else { continue };
        let name = entry.name().to_string();
        if name.starts_with("META-INF/") || entry.is_dir() {
            continue;
        }
        let out = natives_dir.join(&name);
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut buf = Vec::new();
        if entry.read_to_end(&mut buf).is_ok() {
            let _ = std::fs::write(&out, buf);
        }
    }
}

pub fn ensure_assets(game_dir: &Path, index_id: &str, index_url: &str, log: &mut dyn FnMut(String)) -> Result<PathBuf> {
    let assets_dir = game_dir.join("assets");
    let index_path = assets_dir.join("indexes").join(format!("{index_id}.json"));
    if !index_path.is_file() {
        if index_url.is_empty() {
            return Ok(assets_dir);
        }
        download_file(index_url, &index_path, "")?;
    }
    let text = std::fs::read_to_string(&index_path)
        .map_err(|e| format!("read {}: {e}", index_path.display()))?;
    let index: Value = serde_json::from_str(&text).map_err(|e| format!("parse asset index: {e}"))?;
    let objects = index
        .get("objects")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let objects_dir = assets_dir.join("objects");
    let virtual_dir = assets_dir.join("virtual").join(index_id);
    let is_virtual = index.get("virtual").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut missing: Vec<(String, String)> = Vec::new();
    for (key, value) in &objects {
        if let Some(hash) = value.get("hash").and_then(|v| v.as_str()) {
            let dest = objects_dir.join(&hash[..2.min(hash.len())]).join(hash);
            if !dest.is_file() {
                missing.push((key.clone(), hash.to_string()));
            }
        }
    }
    if !missing.is_empty() {
        log(format!("Downloading {} assets…", missing.len()));
    }
    for (done, (_, hash)) in missing.iter().enumerate() {
        let url = format!(
            "https://resources.download.minecraft.net/{}/{}",
            &hash[..2],
            hash
        );
        let dest = objects_dir.join(&hash[..2]).join(hash);
        download_file(&url, &dest, "")?;
        if done > 0 && done % 100 == 0 {
            log(format!("Assets {done}/{}", missing.len()));
        }
    }
    if is_virtual {
        std::fs::create_dir_all(&virtual_dir).ok();
        for (key, value) in &objects {
            if let Some(hash) = value.get("hash").and_then(|v| v.as_str()) {
                let from = objects_dir.join(&hash[..2]).join(hash);
                let to = virtual_dir.join(key);
                if from.is_file() && !to.is_file() {
                    if let Some(parent) = to.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::copy(&from, &to);
                }
            }
        }
    }
    Ok(assets_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn osx_only_library_is_excluded_elsewhere() {
        // Vanilla 1.8.9's osx-only lwjgl 2.9.2 entries: allow-osx only.
        let rules = json!([{ "action": "allow", "os": { "name": "osx" } }]);
        assert_eq!(rules_allow(Some(&rules)), os_name() == "osx");
    }

    #[test]
    fn allow_except_osx_library() {
        let rules = json!([
            { "action": "allow" },
            { "action": "disallow", "os": { "name": "osx" } }
        ]);
        assert_eq!(rules_allow(Some(&rules)), os_name() != "osx");
    }

    #[test]
    fn no_rules_means_included() {
        assert!(rules_allow(None));
        assert!(!rules_allow(Some(&json!([]))));
    }
}


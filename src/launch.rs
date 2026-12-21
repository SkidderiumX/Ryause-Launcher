//! Java detection, mods syncing and process spawning.

use crate::config::Config;
use crate::download::{download_file, Result};
use crate::mc::ResolvedVersion;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

fn java_exe(dir: &Path) -> PathBuf {
    dir.join(if cfg!(windows) { "java.exe" } else { "java" })
}

/// Find a Java 8 executable: explicit setting -> JAVA_HOME -> Program Files -> PATH.
pub fn detect_java(configured: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if !configured.trim().is_empty() {
        candidates.push(PathBuf::from(configured.trim()));
    }
    if let Ok(home) = std::env::var("JAVA_HOME") {
        candidates.push(java_exe(&Path::new(&home).join("bin")));
    }
    if cfg!(windows) {
        for root in ["C:\\Program Files\\Java", "C:\\Program Files\\Eclipse Adoptium"] {
            if let Ok(entries) = std::fs::read_dir(root) {
                let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
                dirs.sort();
                for d in dirs {
                    candidates.push(java_exe(&d.join("bin")));
                    candidates.push(java_exe(&d.join("jre").join("bin")));
                }
            }
        }
    }
    candidates.push(PathBuf::from("java"));
    candidates.into_iter().find(|c| java_version_is_8(c).unwrap_or(false))
}

pub fn java_version_is_8(java: &Path) -> Option<bool> {
    let out = Command::new(java).arg("-version").output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stderr).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stdout));
    Some(text.contains("\"1.8") || text.contains("version \"8"))
}

pub fn java_version_string(java: &Path) -> String {
    let Ok(out) = Command::new(java).arg("-version").output() else {
        return "unknown".to_string();
    };
    let mut text = String::from_utf8_lossy(&out.stderr).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stdout));
    text.lines().next().unwrap_or("unknown").trim().to_string()
}

/// Sync payload jar, OptiFine and user mods into <game>/mods. Returns log notes.
pub fn sync_mods(
    config: &Config,
    game_dir: &Path,
    payload_jar: &Path,
    log: &mut dyn FnMut(String),
) -> Result<()> {
    let mods_dir = game_dir.join("mods");
    std::fs::create_dir_all(&mods_dir).map_err(|e| format!("create mods dir: {e}"))?;

    // Client payload (always refreshed so channel switches take effect).
    let dest = mods_dir.join("Ryause.jar");
    let same = dest.is_file()
        && std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0)
            == std::fs::metadata(payload_jar).map(|m| m.len()).unwrap_or(u64::MAX);
    if !same {
        std::fs::copy(payload_jar, &dest)
            .map_err(|e| format!("copy client jar into mods/: {e}"))?;
        log(format!("Client jar installed to {}", dest.display()));
    }

    // OptiFine is bundled by default (not optional): download it unless a jar
    // already sits in mods/. The default BMCLAPI mirror URL is SHA-256 verified;
    // a custom URL from Settings is downloaded unverified.
    if find_optifine(&mods_dir).is_none() {
        let configured = config.optifine_url.trim();
        let (url, expected) = if configured.is_empty() || configured == crate::config::DEFAULT_OPTIFINE_URL {
            (crate::config::DEFAULT_OPTIFINE_URL, crate::config::OPTIFINE_SHA256)
        } else {
            (configured, "")
        };
        let dest = mods_dir.join(crate::config::OPTIFINE_JAR_NAME);
        log("Downloading OptiFine 1.8.9 HD U I7 (bundled default)…".to_string());
        match download_file(url, &dest, expected) {
            Ok(_) => log("OptiFine installed.".to_string()),
            Err(e) => log(format!("[WARN] OptiFine download failed ({e}); continuing without it.")),
        }
    }

    for mod_path in &config.custom_mods {
        let src = PathBuf::from(mod_path);
        if !src.is_file() {
            log(format!("[WARN] custom mod not found, skipping: {}", src.display()));
            continue;
        }
        let name = src.file_name().unwrap_or_default().to_string_lossy().to_string();
        let dest = mods_dir.join(&name);
        if std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0)
            != std::fs::metadata(&src).map(|m| m.len()).unwrap_or(u64::MAX)
        {
            std::fs::copy(&src, &dest).map_err(|e| format!("copy mod {}: {e}", src.display()))?;
            log(format!("Custom mod installed: {name}"));
        }
    }
    Ok(())
}

fn find_optifine(mods_dir: &Path) -> Option<PathBuf> {
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return None;
    };
    entries.flatten().find_map(|e| {
        let p = e.path();
        let name = p.file_name()?.to_string_lossy().to_string();
        if name.to_ascii_lowercase().starts_with("optifine") && name.ends_with(".jar") {
            Some(p)
        } else {
            None
        }
    })
}

pub struct LaunchSpec {
    pub command: Command,
    pub game_dir: PathBuf,
}

pub fn build_launch(
    config: &Config,
    java: &Path,
    version: &ResolvedVersion,
    classpath: &[PathBuf],
    username: &str,
    uuid: &str,
    access_token: &str,
    user_type: &str,
) -> LaunchSpec {
    let game_dir = config.game_dir_path();
    let natives_dir = game_dir.join("versions").join(crate::mc::FORGE_ID).join("natives");
    let assets_dir = game_dir.join("assets");
    let mut cp: Vec<String> = classpath.iter().map(|p| p.to_string_lossy().to_string()).collect();
    cp.push(version.client_jar.to_string_lossy().to_string());
    let classpath_str = cp.join(if cfg!(windows) { ";" } else { ":" });

    let mut cmd = Command::new(java);
    cmd.arg(format!("-Xms{}M", config.ram_min_mb.max(128)))
        .arg(format!("-Xmx{}M", config.ram_max_mb.max(config.ram_min_mb)))
        .arg(format!("-Djava.library.path={}", natives_dir.display()))
        .arg("-cp")
        .arg(&classpath_str)
        .arg(&version.main_class);

    let version_type = if version.id.contains("forge") { "release" } else { "release" };
    let subs: Vec<(&str, String)> = vec![
        ("${auth_player_name}", username.to_string()),
        ("${auth_uuid}", uuid.to_string()),
        ("${auth_access_token}", access_token.to_string()),
        ("${auth_sessionid}", access_token.to_string()),
        ("${version_name}", version.id.clone()),
        ("${version_type}", version_type.to_string()),
        ("${game_directory}", game_dir.to_string_lossy().to_string()),
        ("${assets_root}", assets_dir.to_string_lossy().to_string()),
        ("${game_assets}", assets_dir.join("virtual").join("1.8.9").to_string_lossy().to_string()),
        ("${assets_index_name}", version.asset_index_id.clone()),
        ("${user_type}", user_type.to_string()),
        ("${user_properties}", "{}".to_string()),
    ];
    for token in version.minecraft_arguments.split_whitespace() {
        let mut arg = token.to_string();
        for (key, value) in &subs {
            arg = arg.replace(key, value);
        }
        cmd.arg(arg);
    }
    cmd.current_dir(&game_dir)
        .env("RYAUSE_LAUNCHER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    LaunchSpec { command: cmd, game_dir }
}

/// Spawn and stream stdout+stderr lines into a channel.
pub fn spawn(mut spec: LaunchSpec) -> Result<(Child, mpsc::Receiver<String>)> {
    let mut child = spec
        .command
        .spawn()
        .map_err(|e| format!("spawn java ({}): {e}", spec.game_dir.display()))?;
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        let tx = tx.clone();
        std::thread::spawn(move || stream_lines(std::io::BufReader::new(stdout), tx));
    }
    if let Some(stderr) = child.stderr.take() {
        let tx = tx.clone();
        std::thread::spawn(move || stream_lines(std::io::BufReader::new(stderr), tx));
    }
    Ok((child, rx))
}

fn stream_lines<R: std::io::BufRead>(reader: R, tx: mpsc::Sender<String>) {
    for line in reader.lines() {
        match line {
            Ok(line) => {
                if tx.send(line).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

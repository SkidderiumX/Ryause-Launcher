//! Microsoft (MSA) login: browser OAuth code flow on a localhost callback,
//! then Xbox Live -> XSTS -> Minecraft services, exactly like other launchers.
//! The client id belongs to an Azure app registration (see README); refresh
//! tokens are kept in accounts.json next to the other launcher settings.

use crate::config::{Account, AccountKind};
use crate::download::{client, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{SystemTime, UNIX_EPOCH};

pub const CALLBACK_PORT: u16 = 32145;
const AUTHORIZE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const SCOPE: &str = "XboxLive.signin offline_access";

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn redirect_uri() -> String {
    format!("http://127.0.0.1:{CALLBACK_PORT}/callback")
}

fn parse_query_param(request: &str, name: &str) -> Option<String> {
    let marker = format!("{name}=");
    let start = request.find(&marker)? + marker.len();
    let rest = &request[start..];
    let end = rest.find(|c: char| c == '&' || c == ' ' || c == '\r').unwrap_or(rest.len());
    Some(percent_decode(&rest[..end]))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Blocking: opens the browser and waits for the OAuth callback on
/// 127.0.0.1:32145. Returns the authorization code.
pub fn browser_login(client_id: &str) -> Result<String> {
    if client_id.trim().is_empty() {
        return Err("No Microsoft Client ID set. Add one in Settings (see the launcher README: create an Azure app and paste its Application (client) ID).".to_string());
    }
    let listener = TcpListener::bind(("127.0.0.1", CALLBACK_PORT))
        .map_err(|e| format!("bind callback port {CALLBACK_PORT}: {e} (is another login already running?)"))?;
    let url = format!(
        "{AUTHORIZE_URL}?client_id={}&response_type=code&redirect_uri={}&scope={}",
        client_id, redirect_uri(), SCOPE.replace(' ', "%20")
    );
    open_browser(&url);
    let (mut stream, _) = listener.accept().map_err(|e| format!("wait for login callback: {e}"))?;
    let mut buf = [0u8; 8192];
    let n = stream.read(&mut buf).map_err(|e| format!("read callback: {e}"))?;
    let request = String::from_utf8_lossy(&buf[..n]).to_string();
    let body = "<html><body style='font-family:sans-serif;text-align:center;margin-top:20%'><h2>Ryause Launcher</h2><p>Login received — you can close this tab and return to the launcher.</p></body></html>";
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
    if let Some(err) = parse_query_param(&request, "error") {
        let desc = parse_query_param(&request, "error_description").unwrap_or_default();
        return Err(format!("Microsoft login failed: {err} {desc}"));
    }
    parse_query_param(&request, "code").ok_or_else(|| "no authorization code in callback".to_string())
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn token_request(client_id: &str, form: &[(&str, String)]) -> Result<Value> {
    let _ = client_id;
    let mut params: Vec<(String, String)> = form.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    params.push(("client_id".to_string(), client_id.to_string()));
    let resp = client()?
        .post(TOKEN_URL)
        .form(&params)
        .send()
        .map_err(|e| format!("token request: {e}"))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("read token response: {e}"))?;
    if !status.is_success() {
        return Err(format!("Microsoft token request -> {status}: {}", truncate(&text, 300)));
    }
    serde_json::from_str(&text).map_err(|e| format!("parse token response: {e}"))
}

fn now_expiry(expires_in: u64) -> u64 {
    now_unix() + expires_in
}

/// Full chain for a fresh code or a stored refresh token. Returns a ready account.
pub fn account_from_refresh(client_id: &str, refresh_token: &str) -> Result<Account> {
    let tokens = token_request(
        client_id,
        &[
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh_token.to_string()),
            ("scope", SCOPE.to_string()),
        ],
    )?;
    finish_login(&tokens, refresh_token)
}

pub fn account_from_code(client_id: &str, code: &str) -> Result<Account> {
    let tokens = token_request(
        client_id,
        &[
            ("grant_type", "authorization_code".to_string()),
            ("code", code.to_string()),
            ("redirect_uri", redirect_uri()),
            ("scope", SCOPE.to_string()),
        ],
    )?;
    let refresh = tokens
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    finish_login(&tokens, &refresh)
}

fn finish_login(tokens: &Value, refresh_token: &str) -> Result<Account> {
    let ms_access = tokens
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or("Microsoft token response has no access_token")?;
    let expires_in = tokens.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(3600);

    // Xbox Live
    let xbl_resp = client()?
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .header("Accept", "application/json")
        .json(&json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .map_err(|e| format!("Xbox Live auth: {e}"))?;
    let xbl_text = xbl_resp.text().map_err(|e| format!("read Xbox Live response: {e}"))?;
    let xbl: Value = serde_json::from_str(&xbl_text).map_err(|e| format!("parse Xbox Live response: {e}"))?;
    let xbl_token = xbl
        .get("Token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Xbox Live auth failed: {}", truncate(&xbl_text, 300)))?;
    let uhs = xbl
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    // XSTS
    let xsts_resp = client()?
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .header("Accept", "application/json")
        .json(&json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl_token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .map_err(|e| format!("XSTS authorize: {e}"))?;
    let xsts_status = xsts_resp.status();
    let xsts_text = xsts_resp.text().map_err(|e| format!("read XSTS response: {e}"))?;
    if !xsts_status.is_success() {
        let hint = if xsts_text.contains("2148916233") {
            " (this Microsoft account has no Xbox profile yet — create one at xbox.com first)"
        } else {
            ""
        };
        return Err(format!("XSTS authorize -> {xsts_status}: {}{hint}", truncate(&xsts_text, 300)));
    }
    let xsts: Value = serde_json::from_str(&xsts_text).map_err(|e| format!("parse XSTS response: {e}"))?;
    let xsts_token = xsts
        .get("Token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("XSTS response has no Token: {}", truncate(&xsts_text, 300)))?;

    // Minecraft services
    let mc_resp = client()?
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .header("Accept", "application/json")
        .json(&json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts_token}") }))
        .send()
        .map_err(|e| format!("Minecraft login: {e}"))?;
    let mc_text = mc_resp.text().map_err(|e| format!("read Minecraft login response: {e}"))?;
    let mc_json: Value =
        serde_json::from_str(&mc_text).map_err(|e| format!("parse Minecraft login response: {e}"))?;
    let mc_token = mc_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Minecraft login failed: {}", truncate(&mc_text, 300)))?;

    let profile = client()?
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(mc_token)
        .send()
        .map_err(|e| format!("fetch Minecraft profile: {e}"))?;
    let profile_text = profile.text().map_err(|e| format!("read profile: {e}"))?;
    let profile_json: Value =
        serde_json::from_str(&profile_text).map_err(|e| format!("parse profile: {e}"))?;
    let name = profile_json
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("profile has no name (does this account own Minecraft?): {}", truncate(&profile_text, 300)))?
        .to_string();
    let uuid = profile_json.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();

    Ok(Account {
        name,
        uuid,
        kind: AccountKind::Msa {
            refresh_token: refresh_token.to_string(),
            access_token: mc_token.to_string(),
            expires_at: now_expiry(expires_in),
        },
    })
}

/// Returns a usable access token, refreshing if needed (updates the account in place).
pub fn ensure_access_token(account: &mut Account, client_id: &str) -> Result<String> {
    match &account.kind {
        AccountKind::Msa { access_token, expires_at, refresh_token } => {
            if !access_token.is_empty() && *expires_at > now_unix() + 30 {
                return Ok(access_token.clone());
            }
            if refresh_token.is_empty() {
                return Err("account session expired and no refresh token is stored — log in again".to_string());
            }
            let fresh = account_from_refresh(client_id, refresh_token)?;
            let token = match &fresh.kind {
                AccountKind::Msa { access_token, .. } => access_token.clone(),
                AccountKind::Offline => String::new(),
            };
            account.name = fresh.name;
            account.uuid = fresh.uuid;
            account.kind = fresh.kind;
            Ok(token)
        }
        AccountKind::Offline => Ok(String::new()),
    }
}

pub fn offline_uuid(name: &str) -> String {
    // Deterministic legacy offline UUID (version 3-style from the name), like the vanilla launcher.
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(format!("OfflinePlayer:{name}").as_bytes());
    let digest = hasher.finalize();
    let mut hex_str = String::new();
    for (i, b) in digest.iter().take(16).enumerate() {
        let byte = match i {
            6 => (b & 0x0f) | 0x30,
            8 => (b & 0x3f) | 0x80,
            _ => *b,
        };
        hex_str.push_str(&format!("{byte:02x}"));
    }
    format!(
        "{}-{}-{}-{}-{}",
        &hex_str[0..8],
        &hex_str[8..12],
        &hex_str[12..16],
        &hex_str[16..20],
        &hex_str[20..32]
    )
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}…", &s[..max])
    }
}

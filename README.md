# Ryause Launcher

Rust launcher for the Ryause Minecraft 1.8.9 Forge client.

- **Two payload channels** — Release and Beta, from the
  [Ryause-Versions](https://github.com/SkidderiumX/Ryause-Versions) manifests
  (`release.json` / `beta.json`). The client jar is downloaded (SHA-256 verified)
  into `<launcher config>/versions/<channel>/<id>/` and installed into the game
  as `mods/Ryause.jar`.
- **Vanilla + Forge handling** — downloads Minecraft 1.8.9 (client, libraries,
  assets, natives) from Mojang and installs Forge `1.8.9-11.15.1.2318` with its
  official installer, then launches from the generated Forge version.
- **OptiFine** — bundled by default (not optional): OptiFine 1.8.9 HD U I7 is
  downloaded from the BMCLAPI mirror (the source HMCL uses), SHA-256 verified,
  and installed into `mods/` on launch. The URL can be overridden in Settings,
  and a jar already in `mods/` is kept as-is.
- **Custom mods** — add your own `.jar`s in Settings; they are copied into
  `mods/` on launch.
- **Live game log** — stdout/stderr stream into the Logs tab with text search
  and Info/Warn/Error filter chips, auto-scroll and clear.
- **Settings** — min/max RAM, Java executable (auto-detects Java 8), game
  directory, manifest URLs, OptiFine URL, Microsoft Client ID.
- **Account manager** — Microsoft accounts (browser login with a localhost
  redirect, token refresh, like the in-game account manager) plus offline
  accounts. Stored in `accounts.json` next to the settings.

## Building

```powershell
cargo build --release
.\target\release\ryause-launcher.exe
```

## Microsoft login (one-time Azure setup)

Microsoft's OAuth flow needs your own (free) Azure app registration:

1. <https://portal.azure.com> → **App registrations** → **New registration**.
   Name: anything. Supported account types: **Personal Microsoft accounts only**.
2. **Authentication → Add a platform → Mobile and desktop applications** →
   redirect URI: `http://127.0.0.1:32145/callback`.
3. Copy the **Application (client) ID** from the Overview page into the
   launcher (**Settings → Microsoft Client ID**), save.
4. **Accounts tab → Login with Microsoft.** Your browser opens, you sign in,
   Microsoft redirects back to the launcher, and the account appears in the list.

The account must own Minecraft (Java & Bedrock). Refresh tokens live in
`%APPDATA%\RyauseLauncher\accounts.json` — treat that file like a password.

Offline accounts work for single-player and offline-mode servers only.

## Where things live

| Path | Contents |
| --- | --- |
| `%APPDATA%\RyauseLauncher\config.json` | Launcher settings (RAM, Java, channels, mods…) |
| `%APPDATA%\RyauseLauncher\accounts.json` | Accounts (incl. Microsoft refresh tokens) |
| `%APPDATA%\RyauseLauncher\versions\<channel>\<id>\client.jar` | Downloaded payload per build |
| `%APPDATA%\RyauseLauncher\minecraft\` | The game directory (default; changeable) — saves, `mods/`, assets, libraries, natives |

On Linux/macOS the config dir is `~/.config/ryause-launcher/`.

## Troubleshooting

- **“No Java 8 found”** — install a JDK/JRE 8 (the launcher rejects newer JVMs
  for 1.8.9) or set its `java.exe` path in Settings.
- **Forge install errors** — the first launch downloads the official Forge
  installer and extracts its version json + universal jar into
  `minecraft\versions\1.8.9-forge1.8.9-11.15.1.2318-1.8.9` (the 1.8.9 installer
  has no headless client-install mode). Delete that folder and retry.
- **Login says redirect URI mismatch** — the Azure app's redirect URI must be
  exactly `http://127.0.0.1:32145/callback` under “Mobile and desktop”.
- **XSTS error 2148916233** — the Microsoft account has no Xbox profile yet;
  create one at <https://www.xbox.com> first.
- **Game closes instantly** — read the Logs tab (filter: Error), usually a
  missing Java 8 or a broken mod in `mods/`.

## Updating payloads

Managed in the [Ryause-Versions](https://github.com/SkidderiumX/Ryause-Versions)
repo: build the client, upload the jar as a GitHub Release there, update
`release.json`/`beta.json`, push. The launcher re-checks the manifest on start
and when you press **Refresh**.

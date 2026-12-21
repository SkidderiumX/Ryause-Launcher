//! egui application: Play / Logs / Settings / Accounts.

use crate::auth;
use crate::config::{load_accounts, save_accounts, Account, Channel, Config};
use crate::download;
use crate::launch;
use crate::log::{Level, LogLine};
use crate::manifest::{self, Manifest};
use crate::mc;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc;

#[derive(PartialEq)]
enum Tab {
    Play,
    Logs,
    Settings,
    Accounts,
}

enum AppEvent {
    Log(String),
    Status(String),
    Progress(Option<f32>),
    ManifestLoaded(Result<Manifest, String>),
    AuthDone(Result<Account, String>),
    LaunchDone(Result<String, String>),
}

pub struct LauncherApp {
    config: Config,
    accounts: Vec<Account>,
    tab: Tab,
    logs: Vec<LogLine>,
    log_search: String,
    show_info: bool,
    show_warn: bool,
    show_error: bool,
    autoscroll: bool,
    status: String,
    progress: Option<f32>,
    busy: bool,
    running: bool,
    manifest: Option<Manifest>,
    manifest_error: Option<String>,
    java_detected: Option<PathBuf>,
    offline_name: String,
    events_rx: mpsc::Receiver<AppEvent>,
    events_tx: mpsc::Sender<AppEvent>,
}

impl LauncherApp {
    fn new() -> Self {
        let config = Config::load();
        let accounts = load_accounts();
        let (tx, rx) = mpsc::channel::<AppEvent>();
        let java_detected = launch::detect_java(&config.java_path.clone());
        let mut app = Self {
            config,
            accounts,
            tab: Tab::Play,
            logs: Vec::new(),
            log_search: String::new(),
            show_info: true,
            show_warn: true,
            show_error: true,
            autoscroll: true,
            status: "Ready".to_string(),
            progress: None,
            busy: false,
            running: false,
            manifest: None,
            manifest_error: None,
            java_detected,
            offline_name: String::new(),
            events_rx: rx,
            events_tx: tx,
        };
        app.push_log("Ryause Launcher ready. Pick an account and press Launch.".to_string());
        app.fetch_manifest();
        app
    }

    fn push_log(&mut self, text: String) {
        self.logs.push(LogLine::new(text));
        if self.logs.len() > 5000 {
            let drop = self.logs.len() - 5000;
            self.logs.drain(..drop);
        }
    }

    fn fetch_manifest(&mut self) {
        let url = self.config.manifest_url().to_string();
        let tx = self.events_tx.clone();
        self.manifest_error = None;
        std::thread::spawn(move || {
            let _ = tx.send(AppEvent::ManifestLoaded(manifest::fetch(&url)));
        });
    }

    fn selected_account(&self) -> Option<&Account> {
        self.accounts.get(self.config.selected_account)
    }

    fn start_login(&mut self) {
        let client_id = self.config.microsoft_client_id.clone();
        let tx = self.events_tx.clone();
        if client_id.trim().is_empty() {
            self.push_log("[ERROR] No Microsoft Client ID set — add one in Settings first (see README).".to_string());
            return;
        }
        self.busy = true;
        self.status = "Waiting for Microsoft login in your browser…".to_string();
        self.push_log("Opening Microsoft login in your browser…".to_string());
        std::thread::spawn(move || {
            let result = auth::browser_login(&client_id)
                .and_then(|code| auth::account_from_code(&client_id, &code));
            let _ = tx.send(AppEvent::AuthDone(result));
        });
    }

    fn start_launch(&mut self) {
        let Some(manifest) = self.manifest.clone() else {
            self.push_log("[ERROR] Manifest not loaded yet.".to_string());
            return;
        };
        let Some(account) = self.selected_account().cloned() else {
            self.push_log("[ERROR] No account selected. Add one in the Accounts tab.".to_string());
            return;
        };
        // Resolve the access token up front (refreshes if expired).
        let mut account = account;
        let token = match auth::ensure_access_token(&mut account, &self.config.microsoft_client_id.clone()) {
            Ok(t) => t,
            Err(e) => {
                self.push_log(format!("[ERROR] Login refresh failed: {e}"));
                return;
            }
        };
        if let Some(slot) = self.accounts.iter_mut().find(|a| a.uuid == account.uuid && a.name == account.name) {
            *slot = account.clone();
        }
        save_accounts(&self.accounts);
        self.config.save();

        let java = launch::detect_java(&self.config.java_path.clone());
        let Some(java) = java else {
            self.push_log("[ERROR] No Java 8 found. Install a JDK/JRE 8 or set the Java path in Settings.".to_string());
            return;
        };
        self.java_detected = Some(java.clone());

        let config = self.config.clone();
        let entry = manifest.latest.clone();
        let tx = self.events_tx.clone();
        self.busy = true;
        self.running = true;
        self.tab = Tab::Logs;
        std::thread::spawn(move || {
            let _ = tx.send(AppEvent::Status(format!("Preparing {}…", entry.name)));
            let result = run_launch(config, entry, account, token, java, tx.clone());
            let _ = tx.send(AppEvent::LaunchDone(result));
        });
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.events_rx.try_recv() {
            match ev {
                AppEvent::Log(line) => self.push_log(line),
                AppEvent::Status(s) => self.status = s,
                AppEvent::Progress(p) => self.progress = p,
                AppEvent::ManifestLoaded(Ok(m)) => {
                    self.manifest = Some(m);
                    self.manifest_error = None;
                }
                AppEvent::ManifestLoaded(Err(e)) => {
                    self.manifest_error = Some(e);
                }
                AppEvent::AuthDone(Ok(account)) => {
                    self.busy = false;
                    self.status = format!("Signed in as {}", account.name);
                    self.push_log(format!("Signed in as {} ({})", account.name, account.uuid));
                    if let Some(slot) = self.accounts.iter_mut().find(|a| a.uuid == account.uuid) {
                        *slot = account;
                    } else {
                        self.accounts.push(account);
                        self.config.selected_account = self.accounts.len() - 1;
                    }
                    save_accounts(&self.accounts);
                    self.config.save();
                }
                AppEvent::AuthDone(Err(e)) => {
                    self.busy = false;
                    self.status = "Login failed".to_string();
                    self.push_log(format!("[ERROR] {e}"));
                }
                AppEvent::LaunchDone(Ok(msg)) => {
                    self.busy = false;
                    self.running = false;
                    self.progress = None;
                    self.status = "Game closed".to_string();
                    self.push_log(msg);
                }
                AppEvent::LaunchDone(Err(e)) => {
                    self.busy = false;
                    self.running = false;
                    self.progress = None;
                    self.status = "Launch failed".to_string();
                    self.push_log(format!("[ERROR] {e}"));
                }
            }
        }
    }
}

fn run_launch(
    config: Config,
    entry: manifest::ManifestEntry,
    account: Account,
    access_token: String,
    java: PathBuf,
    tx: mpsc::Sender<AppEvent>,
) -> Result<String, String> {
    let log_tx = tx.clone();
    let mut log = move |line: String| {
        let _ = log_tx.send(AppEvent::Log(line));
    };
    let game_dir = config.game_dir_path();
    std::fs::create_dir_all(&game_dir).map_err(|e| format!("create game dir: {e}"))?;

    // Payload jar (cached per channel+id).
    let payload_path = crate::config::config_dir()
        .join("versions")
        .join(config.channel.label().to_ascii_lowercase())
        .join(&entry.id)
        .join("client.jar");
    let payload_ok = payload_path.is_file()
        && (entry.sha256.is_empty()
            || download::sha256_file(&payload_path).map(|h| h.eq_ignore_ascii_case(&entry.sha256)).unwrap_or(false));
    if !payload_ok {
        let _ = tx.send(AppEvent::Status(format!("Downloading {}…", entry.name)));
        download::download_file(&entry.jar, &payload_path, &entry.sha256)?;
    } else {
        log(format!("Using cached payload {}", entry.name));
    }

    let _ = tx.send(AppEvent::Progress(Some(0.1)));
    let resolved = mc::ensure_forge(&game_dir, &mut log)?;
    let _ = tx.send(AppEvent::Progress(Some(0.3)));
    let classpath = mc::ensure_libraries(&game_dir, &resolved.libraries, &mut log)?;
    let _ = tx.send(AppEvent::Progress(Some(0.6)));
    let _assets = mc::ensure_assets(&game_dir, &resolved.asset_index_id, &resolved.asset_index_url, &mut log)?;
    let _ = tx.send(AppEvent::Progress(Some(0.8)));

    launch::sync_mods(&config, &game_dir, &payload_path, &mut log)?;

    let user_type = if account.is_msa() { "msa" } else { "legacy" };
    let spec = launch::build_launch(&config, &java, &resolved, &classpath, &account.name, &account.uuid, &access_token, user_type);
    let _ = tx.send(AppEvent::Status("Starting game…".to_string()));
    let _ = tx.send(AppEvent::Progress(Some(1.0)));
    let (mut child, game_rx) = launch::spawn(spec)?;
    log(format!("Game started (pid {}).", child.id()));
    loop {
        match game_rx.try_recv() {
            Ok(line) => {
                let _ = tx.send(AppEvent::Log(line));
            }
            Err(mpsc::TryRecvError::Empty) => {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        // drain remaining lines
                        while let Ok(line) = game_rx.try_recv() {
                            let _ = tx.send(AppEvent::Log(line));
                        }
                        if status.success() {
                            return Ok(format!("Game exited cleanly ({status})."));
                        }
                        return Err(format!("Game exited with {status}. See the log for the cause."));
                    }
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
                    Err(e) => return Err(format!("wait for game: {e}")),
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        if status.success() {
                            return Ok(format!("Game exited cleanly ({status})."));
                        }
                        return Err(format!("Game exited with {status}. See the log for the cause."));
                    }
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
                    Err(e) => return Err(format!("wait for game: {e}")),
                }
            }
        }
    }
}

impl eframe::App for LauncherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Ryause Launcher");
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Play, "Play");
                ui.selectable_value(&mut self.tab, Tab::Logs, "Logs");
                ui.selectable_value(&mut self.tab, Tab::Settings, "Settings");
                ui.selectable_value(&mut self.tab, Tab::Accounts, "Accounts");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(&self.status);
                });
            });
            if let Some(frac) = self.progress {
                ui.add(egui::ProgressBar::new(frac).show_percentage());
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                Tab::Play => self.play_tab(ui),
                Tab::Logs => self.logs_tab(ui),
                Tab::Settings => self.settings_tab(ui),
                Tab::Accounts => self.accounts_tab(ui),
            }
        });

        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

impl LauncherApp {
    fn play_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Play");
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label("Channel:");
            ui.selectable_value(&mut self.config.channel, Channel::Release, "Release");
            ui.selectable_value(&mut self.config.channel, Channel::Beta, "Beta");
            if ui.button("Refresh").clicked() {
                self.fetch_manifest();
            }
        });

        match (&self.manifest, &self.manifest_error) {
            (Some(m), _) => {
                ui.label(format!(
                    "{} ({}) · updated {}",
                    m.latest.name, m.latest.id, m.updated
                ));
                if !m.latest.notes.is_empty() {
                    ui.label(egui::RichText::new(&m.latest.notes).italics());
                }
            }
            (None, Some(e)) => {
                ui.colored_label(egui::Color32::RED, format!("Manifest failed to load: {e}"));
            }
            (None, None) => {
                ui.label("Loading manifest…");
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Account:");
            let selected_name = self.selected_account().map(|a| a.name.clone()).unwrap_or_default();
            egui::ComboBox::from_id_salt("account")
                .selected_text(if selected_name.is_empty() { "(none)".to_string() } else { selected_name })
                .show_ui(ui, |ui| {
                    for (i, a) in self.accounts.iter().enumerate() {
                        let label = format!("{} ({})", a.name, if a.is_msa() { "Microsoft" } else { "Offline" });
                        ui.selectable_value(&mut self.config.selected_account, i, label);
                    }
                });
            if ui.button("Manage accounts").clicked() {
                self.tab = Tab::Accounts;
            }
        });

        ui.add_space(12.0);
        let can_launch = self.manifest.is_some() && self.selected_account().is_some() && !self.busy;
        let launch_label = if self.running { "Game running…" } else { "▶  Launch" };
        if ui.add_enabled(can_launch, egui::Button::new(egui::RichText::new(launch_label).strong().size(18.0))).clicked() {
            self.start_launch();
        }
        if self.accounts.is_empty() {
            ui.colored_label(egui::Color32::YELLOW, "No accounts yet — add one in the Accounts tab (Microsoft login or offline).");
        }
        ui.add_space(8.0);
        ui.label(&self.status);
    }

    fn logs_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.add(egui::TextEdit::singleline(&mut self.log_search).hint_text("filter text…"));
            ui.checkbox(&mut self.show_info, "Info");
            ui.checkbox(&mut self.show_warn, "Warn");
            ui.checkbox(&mut self.show_error, "Error");
            ui.checkbox(&mut self.autoscroll, "Auto-scroll");
            if ui.button("Clear").clicked() {
                self.logs.clear();
            }
        });
        ui.separator();
        let needle = self.log_search.to_ascii_lowercase();
        let show = |level: Level| match level {
            Level::Info => self.show_info,
            Level::Warn => self.show_warn,
            Level::Error => self.show_error,
        };
        egui::ScrollArea::vertical()
            .id_salt("game_log")
            .stick_to_bottom(self.autoscroll)
            .show(ui, |ui| {
                for line in &self.logs {
                    if !show(line.level) {
                        continue;
                    }
                    if !needle.is_empty() && !line.text.to_ascii_lowercase().contains(&needle) {
                        continue;
                    }
                    let color = match line.level {
                        Level::Info => egui::Color32::LIGHT_GRAY,
                        Level::Warn => egui::Color32::YELLOW,
                        Level::Error => egui::Color32::RED,
                    };
                    ui.label(
                        egui::RichText::new(format!("{} {}", line.level.label(), line.text))
                            .monospace()
                            .size(11.0)
                            .color(color),
                    );
                }
            });
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.add_space(6.0);

        ui.group(|ui| {
            ui.label(egui::RichText::new("Memory (Java)").strong());
            ui.add(egui::Slider::new(&mut self.config.ram_min_mb, 256..=8192).text("Min RAM (MB)"));
            ui.add(egui::Slider::new(&mut self.config.ram_max_mb, 512..=32768).text("Max RAM (MB)"));
        });
        ui.group(|ui| {
            ui.label(egui::RichText::new("Java").strong());
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.config.java_path).hint_text("java executable (empty = auto-detect Java 8)").desired_width(420.0));
                if ui.button("Auto-detect").clicked() {
                    self.java_detected = launch::detect_java(&self.config.java_path.clone());
                }
            });
            match &self.java_detected {
                Some(p) => ui.label(format!("Java 8 found: {} — {}", p.display(), launch::java_version_string(p))),
                None => ui.colored_label(egui::Color32::YELLOW, "No Java 8 detected yet. Install a JDK/JRE 8 or type its path above."),
            }
        });
        ui.group(|ui| {
            ui.label(egui::RichText::new("Mods").strong());
            ui.label("OptiFine 1.8.9 HD U I7 is bundled by default (downloaded from the mirror below, SHA-256 verified). Override only if you need a different build:");
            ui.horizontal(|ui| {
                ui.label("OptiFine download URL:");
                ui.add(egui::TextEdit::singleline(&mut self.config.optifine_url).hint_text("direct .jar link").desired_width(420.0));
            });
            ui.label("Custom mod jars (copied into mods/ on launch):");
            let mut remove: Option<usize> = None;
            for (i, m) in self.config.custom_mods.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(m);
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.config.custom_mods.remove(i);
            }
            if ui.button("Add mod jar…").clicked() {
                if let Some(paths) = rfd::FileDialog::new().add_filter("JAR files", &["jar"]).pick_files() {
                    for p in paths {
                        let s = p.to_string_lossy().to_string();
                        if !self.config.custom_mods.contains(&s) {
                            self.config.custom_mods.push(s);
                        }
                    }
                }
            }
        });
        ui.group(|ui| {
            ui.label(egui::RichText::new("Sources & login").strong());
            ui.horizontal(|ui| {
                ui.label("Release manifest:");
                ui.add(egui::TextEdit::singleline(&mut self.config.release_manifest_url).desired_width(420.0));
            });
            ui.horizontal(|ui| {
                ui.label("Beta manifest:");
                ui.add(egui::TextEdit::singleline(&mut self.config.beta_manifest_url).desired_width(420.0));
            });
            ui.horizontal(|ui| {
                ui.label("Game directory:");
                ui.add(egui::TextEdit::singleline(&mut self.config.game_dir).desired_width(420.0));
            });
            ui.horizontal(|ui| {
                ui.label("Microsoft Client ID:");
                ui.add(egui::TextEdit::singleline(&mut self.config.microsoft_client_id).hint_text("Azure app Application (client) ID").desired_width(300.0));
            });
            ui.label("Create the Azure app once (free): portal.azure.com → App registrations → New registration → platform “Mobile and desktop” → redirect URI http://127.0.0.1:32145/callback → paste its Application (client) ID here. See README.");
        });

        if ui.button("Save settings").clicked() {
            if self.config.ram_max_mb < self.config.ram_min_mb {
                self.config.ram_max_mb = self.config.ram_min_mb;
            }
            self.config.save();
            self.push_log("Settings saved.".to_string());
            self.fetch_manifest();
        }
    }

    fn accounts_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Accounts");
        ui.add_space(6.0);
        if self.accounts.is_empty() {
            ui.label("No accounts yet.");
        }
        let mut remove: Option<usize> = None;
        for (i, a) in self.accounts.iter().enumerate() {
            ui.horizontal(|ui| {
                let selected = self.config.selected_account == i;
                ui.radio_value(&mut self.config.selected_account, i, "");
                let kind = if a.is_msa() { "Microsoft" } else { "Offline" };
                ui.label(format!("{} — {} — {}", a.name, kind, &a.uuid[..a.uuid.len().min(13)]));
                if selected {
                    ui.label(egui::RichText::new("(active)").strong());
                }
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            let removed = self.accounts.remove(i);
            if self.config.selected_account >= self.accounts.len() && !self.accounts.is_empty() {
                self.config.selected_account = self.accounts.len() - 1;
            }
            save_accounts(&self.accounts);
            self.config.save();
            self.push_log(format!("Removed account {}", removed.name));
        }

        ui.separator();
        ui.label(egui::RichText::new("Add Microsoft account").strong());
        ui.label("Opens your browser; after signing in you are redirected back here (http://127.0.0.1:32145/callback). Requires the Client ID from Settings.");
        if ui.add_enabled(!self.busy, egui::Button::new("Login with Microsoft")).clicked() {
            self.start_login();
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Add offline account").strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.offline_name).hint_text("username"));
            if ui.button("Add").clicked() {
                let name = self.offline_name.trim().to_string();
                if !name.is_empty() {
                    let account = Account {
                        uuid: auth::offline_uuid(&name),
                        name: name.clone(),
                        kind: crate::config::AccountKind::Offline,
                    };
                    self.accounts.push(account);
                    self.config.selected_account = self.accounts.len() - 1;
                    self.offline_name.clear();
                    save_accounts(&self.accounts);
                    self.config.save();
                    self.push_log(format!("Added offline account {name} (premium servers will reject it)."));
                }
            }
        });
    }
}

pub fn run() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([980.0, 640.0]),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Ryause Launcher",
        options,
        Box::new(|_cc| Ok(Box::new(LauncherApp::new()))),
    );
}

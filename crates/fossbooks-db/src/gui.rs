use chrono::{Local, Utc};
use eframe::egui;
use egui::{Color32, CornerRadius, RichText, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::starter::demo_dataset;
use fossbooks_core::FOSSBOOKS_VERSION;
use fossbooks_db::{
    build_http_router, spawn_tcp_listener_with_shutdown, ServerState,
};
use fossbooks_proto::{RecordLockInfo, SessionInfo};
use fossbooks_urd::{
    load_or_create_master_key, restrict_dir_to_admins, DerivedKeys, StoreMetrics, UrdStore,
};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const DB_ICON_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-db-128.png");

#[derive(Debug, Clone)]
pub struct ServerManagerConfig {
    pub data_dir: PathBuf,
    pub company_file: Option<PathBuf>,
    pub pipe_name: String,
    pub tcp_port: String,
    pub http_port: String,
    pub lan_share: bool,
    pub seed_demo: bool,
    pub web_dist: Option<PathBuf>,
    pub auto_start: bool,
    pub screenshot_out: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DbTab {
    HostAndScan,
    HealthAndTools,
    SessionsAndLocks,
    ActivityLog,
}

#[derive(Debug, Clone)]
struct DiscoveredCompanyFile {
    path: PathBuf,
    name: String,
    kind: &'static str,
    size_bytes: u64,
    modified: String,
}

struct RunningServerHandle {
    state: Arc<ServerState>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    join: Option<JoinHandle<()>>,
    hosted_path: PathBuf,
    pipe_endpoint: String,
    tcp_endpoint: String,
    http_endpoint: String,
    started_at: chrono::DateTime<Local>,
}

impl RunningServerHandle {
    fn stop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for RunningServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

struct MaintenanceResult {
    ok: bool,
    message: String,
}

struct DbManagerApp {
    tab: DbTab,
    dark_mode: bool,
    company_file_input: String,
    pipe_name: String,
    tcp_port: String,
    http_port: String,
    lan_share: bool,
    seed_demo: bool,
    web_dist: Option<PathBuf>,
    scan_folders: Vec<PathBuf>,
    discovered: Vec<DiscoveredCompanyFile>,
    running: Option<RunningServerHandle>,
    logs: Arc<Mutex<VecDeque<String>>>,
    metrics_cache: Option<StoreMetrics>,
    sessions_cache: Vec<SessionInfo>,
    locks_cache: Vec<RecordLockInfo>,
    last_refresh: Instant,
    status_line: String,
    status_ok: bool,
    maint_busy: bool,
    maint_rx: Option<mpsc::Receiver<MaintenanceResult>>,
    screenshot_out: Option<PathBuf>,
    frames_rendered: usize,
    shot_requested: bool,
}

impl DbManagerApp {
    fn new(cfg: ServerManagerConfig) -> Self {
        let initial_fbw = cfg
            .company_file
            .clone()
            .unwrap_or_else(|| cfg.data_dir.join("company.fbw"));
        let mut scan_folders = Vec::new();
        scan_folders.push(cfg.data_dir.clone());
        if let Some(parent) = initial_fbw.parent() {
            if !scan_folders.iter().any(|p| p == parent) {
                scan_folders.push(parent.to_path_buf());
            }
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let p = PathBuf::from(local).join("FOSSBooks").join("data");
            if p.exists() && !scan_folders.iter().any(|x| x == &p) {
                scan_folders.push(p);
            }
        }
        let default_win = PathBuf::from(r"C:\FOSSBooks\data");
        if default_win.exists() && !scan_folders.iter().any(|x| x == &default_win) {
            scan_folders.push(default_win);
        }

        let mut app = Self {
            tab: DbTab::HostAndScan,
            dark_mode: false,
            company_file_input: initial_fbw.to_string_lossy().into_owned(),
            pipe_name: cfg.pipe_name,
            tcp_port: cfg.tcp_port,
            http_port: cfg.http_port,
            lan_share: cfg.lan_share,
            seed_demo: cfg.seed_demo,
            web_dist: cfg.web_dist,
            scan_folders,
            discovered: Vec::new(),
            running: None,
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(512))),
            metrics_cache: None,
            sessions_cache: Vec::new(),
            locks_cache: Vec::new(),
            last_refresh: Instant::now() - Duration::from_secs(10),
            status_line: "Server stopped. Start hosting when multi-user clients need network access.".into(),
            status_ok: true,
            maint_busy: false,
            maint_rx: None,
            screenshot_out: cfg.screenshot_out,
            frames_rendered: 0,
            shot_requested: false,
        };
        app.scan_now();
        if cfg.auto_start {
            app.start_server();
        }
        app
    }

    fn append_log(&self, line: impl AsRef<str>) {
        let stamped = format!("{} | {}", Local::now().format("%H:%M:%S"), line.as_ref());
        let mut guard = self.logs.lock().unwrap();
        if guard.len() >= 500 {
            guard.pop_front();
        }
        guard.push_back(stamped);
    }

    fn resolve_key_backup_dirs(fbw_path: &Path) -> (PathBuf, PathBuf) {
        let parent = fbw_path.parent().unwrap_or_else(|| Path::new("."));
        let sibling_keys = parent.join("keys");
        let backup_dir = parent.join("backup");
        if sibling_keys.join(fossbooks_urd::SEALED_FILE_NAME).exists() {
            return (sibling_keys, backup_dir);
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let app_keys = Path::new(&local).join("FOSSBooks").join("keys");
            if app_keys.join(fossbooks_urd::SEALED_FILE_NAME).exists() {
                return (app_keys, backup_dir);
            }
        }
        (sibling_keys, backup_dir)
    }

    fn start_server(&mut self) {
        if self.running.is_some() {
            self.status_line = "Server is already running.".into();
            self.status_ok = true;
            return;
        }
        let fbw_path = PathBuf::from(self.company_file_input.trim());
        if fbw_path.as_os_str().is_empty() {
            self.status_line = "Select or enter a .fbw company file path before starting.".into();
            self.status_ok = false;
            return;
        }
        if fbw_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| e.eq_ignore_ascii_case("qbw") || e.eq_ignore_ascii_case("adr"))
            .unwrap_or(false)
        {
            self.status_line =
                "Native .qbw files open read-only directly inside FOSSBooks Desktop. Convert to .fbw in Onboarding to host for multi-user write access.".into();
            self.status_ok = false;
            return;
        }

        let (key_dir, backup_dir) = Self::resolve_key_backup_dirs(&fbw_path);
        let master = match load_or_create_master_key(&key_dir) {
            Ok(k) => k,
            Err(e) => {
                self.status_line = format!("Master key load failed: {e}");
                self.status_ok = false;
                self.append_log(format!("ERROR: {}", self.status_line));
                return;
            }
        };
        let _ = restrict_dir_to_admins(&backup_dir);
        let keys = match DerivedKeys::from_master(&master) {
            Ok(k) => k,
            Err(e) => {
                self.status_line = format!("Key derivation failed: {e}");
                self.status_ok = false;
                return;
            }
        };
        let store = match UrdStore::open(&fbw_path, keys) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                self.status_line = format!("Open store '{}' failed: {e}", fbw_path.display());
                self.status_ok = false;
                self.append_log(format!("ERROR: {}", self.status_line));
                return;
            }
        };
        if self.seed_demo {
            match store.seed_if_empty(&demo_dataset(), "fossbooks-db-init") {
                Ok(seeded) => self.append_log(format!("Demo store check complete (seeded={seeded}).")),
                Err(e) => self.append_log(format!("WARNING: seed_if_empty failed: {e}")),
            }
        }

        let host_ip = if self.lan_share { "0.0.0.0" } else { "127.0.0.1" };
        let tcp_addr = format!("{host_ip}:{}", self.tcp_port.trim());
        let http_addr = format!("{host_ip}:{}", self.http_port.trim());
        let pipe_name = self.pipe_name.trim().to_string();
        let data_dir = fbw_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let state = Arc::new(ServerState::new(
            store,
            backup_dir,
            self.web_dist.clone(),
        ));
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(String, String), String>>();

        let state_bg = state.clone();
        let pipe_bg = pipe_name.clone();
        let tcp_bg = tcp_addr.clone();
        let http_bg = http_addr.clone();
        let logs_bg = self.logs.clone();
        let join = std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("tokio runtime error: {e}")));
                    return;
                }
            };
            rt.block_on(async move {
                #[cfg(windows)]
                if let Err(e) = fossbooks_db::spawn_named_pipe_listener_with_shutdown(
                    state_bg.clone(),
                    &pipe_bg,
                    shutdown_rx.clone(),
                ) {
                    let _ = ready_tx.send(Err(format!("Named pipe bind failed ({pipe_bg}): {e}")));
                    return;
                }
                #[cfg(unix)]
                {
                    let sock_path = data_dir.join("fossbooks-db.sock");
                    let _ = fossbooks_db::spawn_unix_socket_listener_with_shutdown(
                        state_bg.clone(),
                        sock_path.to_str().unwrap_or("/tmp/fossbooks-db.sock"),
                        shutdown_rx.clone(),
                    );
                }
                let _ = &data_dir;

                let bound_tcp = match spawn_tcp_listener_with_shutdown(
                    state_bg.clone(),
                    &tcp_bg,
                    shutdown_rx.clone(),
                )
                .await
                {
                    Ok(a) => a.to_string(),
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("TCP bind failed ({tcp_bg}): {e}")));
                        return;
                    }
                };
                let http_listener = match tokio::net::TcpListener::bind(&http_bg).await {
                    Ok(l) => l,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("HTTP bind failed ({http_bg}): {e}")));
                        return;
                    }
                };
                let bound_http = http_listener
                    .local_addr()
                    .map(|a| a.to_string())
                    .unwrap_or_else(|_| http_bg.clone());

                let _ = ready_tx.send(Ok((bound_tcp.clone(), bound_http.clone())));

                let mut rx_http = shutdown_rx.clone();
                let router = build_http_router(state_bg);
                let _ = axum::serve(http_listener, router)
                    .with_graceful_shutdown(async move {
                        while rx_http.changed().await.is_ok() {
                            if *rx_http.borrow() {
                                break;
                            }
                        }
                    })
                    .await;
                if let Ok(mut g) = logs_bg.lock() {
                    if g.len() >= 500 {
                        g.pop_front();
                    }
                    g.push_back(format!(
                        "{} | Server listeners stopped cleanly.",
                        Local::now().format("%H:%M:%S")
                    ));
                }
            });
        });

        match ready_rx.recv_timeout(Duration::from_secs(6)) {
            Ok(Ok((bound_tcp, bound_http))) => {
                self.append_log(format!(
                    "Hosting '{}' | Pipe={} | TCP={} | HTTP={}",
                    fbw_path.display(),
                    pipe_name,
                    bound_tcp,
                    bound_http
                ));
                self.metrics_cache = state.store.metrics().ok();
                self.status_line = format!(
                    "Hosting '{}' on Pipe {}, TCP {}, HTTP {}",
                    fbw_path.file_name().and_then(|s| s.to_str()).unwrap_or("company.fbw"),
                    pipe_name,
                    bound_tcp,
                    bound_http
                );
                self.status_ok = true;
                self.running = Some(RunningServerHandle {
                    state,
                    shutdown_tx,
                    join: Some(join),
                    hosted_path: fbw_path,
                    pipe_endpoint: pipe_name,
                    tcp_endpoint: bound_tcp,
                    http_endpoint: bound_http,
                    started_at: Local::now(),
                });
            }
            Ok(Err(e)) => {
                let _ = shutdown_tx.send(true);
                let _ = join.join();
                self.status_line = e.clone();
                self.status_ok = false;
                self.append_log(format!("ERROR: {e}"));
            }
            Err(_) => {
                let _ = shutdown_tx.send(true);
                self.status_line = "Timed out starting server listeners.".into();
                self.status_ok = false;
                self.append_log("ERROR: timed out starting server listeners.");
            }
        }
    }

    fn stop_server(&mut self) {
        if let Some(mut handle) = self.running.take() {
            handle.stop();
            self.sessions_cache.clear();
            self.locks_cache.clear();
            self.status_line = "Server stopped cleanly.".into();
            self.status_ok = true;
            self.append_log("Server stopped by operator.");
        }
    }

    fn scan_now(&mut self) {
        let mut found = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for dir in &self.scan_folders {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for ent in entries.flatten() {
                let path = ent.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let kind = match ext.as_str() {
                    "fbw" => "Urðarbrunnr (.fbw)",
                    "qbw" | "adr" => "QuickBooks (.qbw Read-Only)",
                    _ => continue,
                };
                let canon = path.to_string_lossy().to_string();
                if !seen.insert(canon.to_ascii_lowercase()) {
                    continue;
                }
                let meta = fs::metadata(&path).ok();
                let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                let modified = meta
                    .and_then(|m| m.modified().ok())
                    .map(|t| {
                        let dt: chrono::DateTime<Local> = t.into();
                        dt.format("%Y-%m-%d %H:%M").to_string()
                    })
                    .unwrap_or_else(|| "-".into());
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("company")
                    .to_string();
                found.push(DiscoveredCompanyFile {
                    path,
                    name,
                    kind,
                    size_bytes,
                    modified,
                });
            }
        }
        self.discovered = found;
    }

    fn run_maintenance(&mut self, op: &str) {
        if self.maint_busy {
            return;
        }
        let Some(handle) = &self.running else {
            self.status_line = "Start hosting a .fbw company file before running maintenance.".into();
            self.status_ok = false;
            return;
        };
        let state = handle.state.clone();
        let op_owned = op.to_string();
        let (tx, rx) = mpsc::channel();
        self.maint_busy = true;
        self.maint_rx = Some(rx);
        self.append_log(format!("Started maintenance job: {op_owned}"));

        std::thread::spawn(move || {
            let res = match op_owned.as_str() {
                "verify" => match state.store.verify_data_full() {
                    Ok(r) => MaintenanceResult {
                        ok: r.ok,
                        message: r.summary,
                    },
                    Err(e) => MaintenanceResult {
                        ok: false,
                        message: format!("Verify Data failed: {e}"),
                    },
                },
                "rebuild" => match state.store.rebuild_data_full(&state.backup_dir, "db-manager") {
                    Ok(r) => MaintenanceResult {
                        ok: r.ok,
                        message: format!("{} Pre-rebuild backup: {}", r.summary, r.backup_path),
                    },
                    Err(e) => MaintenanceResult {
                        ok: false,
                        message: format!("Rebuild Data failed: {e}"),
                    },
                },
                "chain" => match state.store.verify_audit_chain() {
                    Ok(r) => MaintenanceResult {
                        ok: r.ok,
                        message: if r.ok {
                            format!("SHA-512 Audit Chain OK ({} entries checked).", r.entries_checked)
                        } else {
                            format!(
                                "Audit chain broken at seq {:?}: {}",
                                r.broken_at_seq,
                                r.reason.unwrap_or_default()
                            )
                        },
                    },
                    Err(e) => MaintenanceResult {
                        ok: false,
                        message: format!("Audit verify failed: {e}"),
                    },
                },
                "backup" => {
                    let bpath = state.backup_dir.join(format!(
                        "server-bak-{}.fbwbak",
                        Utc::now().format("%Y%m%d-%H%M%S")
                    ));
                    match state.store.backup_sealed(&bpath, 16 * 1024 * 1024) {
                        Ok(r) => MaintenanceResult {
                            ok: r.verified_decrypt,
                            message: format!(
                                "Sealed backup verified: {} ({} bytes, {} entities)",
                                r.path, r.bytes_written, r.entity_count
                            ),
                        },
                        Err(e) => MaintenanceResult {
                            ok: false,
                            message: format!("Sealed backup failed: {e}"),
                        },
                    }
                }
                _ => MaintenanceResult {
                    ok: false,
                    message: "Unknown operation".into(),
                },
            };
            let _ = tx.send(res);
        });
    }

    fn poll_background(&mut self) {
        if let Some(rx) = &self.maint_rx {
            if let Ok(res) = rx.try_recv() {
                self.maint_busy = false;
                self.maint_rx = None;
                self.status_ok = res.ok;
                self.status_line = res.message.clone();
                self.append_log(res.message);
                if let Some(h) = &self.running {
                    self.metrics_cache = h.state.store.metrics().ok();
                }
            }
        }
        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.last_refresh = Instant::now();
            if let Some(h) = &self.running {
                if self.metrics_cache.is_none() {
                    self.metrics_cache = h.state.store.metrics().ok();
                }
                if let Ok(mut reg) = h.state.registry.write() {
                    self.sessions_cache = reg.list_active();
                    self.locks_cache = reg.list_locks();
                }
            }
        }
    }
}

impl eframe::App for DbManagerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background();

        if self.dark_mode {
            ctx.set_visuals(egui::Visuals::dark());
        } else {
            ctx.set_visuals(egui::Visuals::light());
        }

        let green = Color32::from_rgb(78, 158, 25);
        let green_dark = Color32::from_rgb(56, 120, 16);
        let blue = Color32::from_rgb(43, 108, 176);
        let red = Color32::from_rgb(190, 48, 48);
        let panel_bg = if self.dark_mode {
            Color32::from_rgb(24, 31, 42)
        } else {
            Color32::from_rgb(239, 243, 248)
        };
        let card_bg = if self.dark_mode {
            Color32::from_rgb(33, 42, 56)
        } else {
            Color32::WHITE
        };
        let border_col = if self.dark_mode {
            Color32::from_rgb(66, 80, 102)
        } else {
            Color32::from_rgb(192, 205, 220)
        };
        let title_col = if self.dark_mode {
            Color32::from_rgb(188, 214, 245)
        } else {
            Color32::from_rgb(33, 68, 108)
        };
        let muted = if self.dark_mode {
            Color32::from_rgb(154, 173, 194)
        } else {
            Color32::from_rgb(95, 108, 123)
        };

        if let Some(shot_path) = self.screenshot_out.clone() {
            let mut captured = None;
            ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        captured = Some(image.clone());
                    }
                }
            });
            if let Some(img) = captured {
                if let Some(parent) = shot_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                let _ = image::save_buffer(
                    &shot_path,
                    &bytes,
                    w as u32,
                    h as u32,
                    image::ColorType::Rgba8,
                );
                self.stop_server();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            self.frames_rendered += 1;
            if !self.shot_requested && self.frames_rendered >= 15 {
                self.shot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            ctx.request_repaint();
        }

        egui::TopBottomPanel::top("dbm_top_banner")
            .frame(
                egui::Frame::NONE
                    .fill(card_bg)
                    .stroke(Stroke::new(1.0_f32, border_col))
                    .inner_margin(egui::Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.heading(
                                RichText::new("FOSSBooks Database Server Manager")
                                    .color(title_col)
                                    .strong(),
                            );
                            ui.label(RichText::new(format!("v{FOSSBOOKS_VERSION}")).small().color(muted));
                            let is_running = self.running.is_some();
                            let pill_col = if is_running { green } else { muted };
                            egui::Frame::NONE
                                .fill(pill_col)
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(if is_running { "HOSTING" } else { "STOPPED" })
                                            .small()
                                            .strong()
                                            .color(Color32::WHITE),
                                    );
                                });
                        });
                        ui.label(
                            RichText::new(
                                "Optional multi-user network host for shared .fbw company files. Single-user local opens do not require this server.",
                            )
                            .small()
                            .color(muted),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(if self.dark_mode { "Light Theme" } else { "Dark Theme" })
                            .clicked()
                        {
                            self.dark_mode = !self.dark_mode;
                        }
                        if let Some(h) = &self.running {
                            let url = format!("http://{}", h.http_endpoint.replace("0.0.0.0", "127.0.0.1"));
                            if ui.button("Open Web UI").clicked() {
                                open_url_in_browser(&url);
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Restart").color(Color32::WHITE))
                                        .fill(blue),
                                )
                                .clicked()
                            {
                                self.stop_server();
                                self.start_server();
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Stop Server").color(Color32::WHITE))
                                        .fill(red),
                                )
                                .clicked()
                            {
                                self.stop_server();
                            }
                        } else if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Start Hosting")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(green)
                                .min_size(Vec2::new(118.0, 28.0)),
                            )
                            .clicked()
                        {
                            self.start_server();
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for (tab, label) in [
                        (DbTab::HostAndScan, "Host & Scan Folders"),
                        (DbTab::HealthAndTools, "Database Health & Utilities"),
                        (
                            DbTab::SessionsAndLocks,
                            "Connected Users & Locks",
                        ),
                        (DbTab::ActivityLog, "Server Activity Log"),
                    ] {
                        let sel = self.tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .strong()
                                .color(if sel { Color32::WHITE } else { title_col }),
                        )
                        .fill(if sel { blue } else { panel_bg });
                        if ui.add(btn).clicked() {
                            self.tab = tab;
                        }
                    }
                });
            });

        egui::TopBottomPanel::bottom("dbm_status_bar")
            .frame(
                egui::Frame::NONE
                    .fill(card_bg)
                    .stroke(Stroke::new(1.0_f32, border_col))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let col = if self.status_ok { green_dark } else { red };
                    ui.label(RichText::new(&self.status_line).small().strong().color(col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(h) = &self.running {
                            ui.monospace(
                                RichText::new(format!(
                                    "Sessions: {} | Locks: {} | Up since {}",
                                    self.sessions_cache.len(),
                                    self.locks_cache.len(),
                                    h.started_at.format("%H:%M:%S")
                                ))
                                .small()
                                .color(muted),
                            );
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(panel_bg)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                    DbTab::HostAndScan => {
                        egui::Frame::NONE
                            .fill(card_bg)
                            .stroke(Stroke::new(1.0_f32, border_col))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.strong(RichText::new("Company File & Network Endpoints").color(title_col));
                                ui.separator();
                                egui::Grid::new("dbm_host_grid")
                                    .num_columns(2)
                                    .spacing([10.0, 6.0])
                                    .show(ui, |ui| {
                                        ui.label("Hosted .fbw File:");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.company_file_input)
                                                    .desired_width(540.0),
                                            );
                                            if ui.button("Browse .fbw...").clicked() {
                                                if let Some(chosen) = browse_fbw_file() {
                                                    self.company_file_input = chosen;
                                                }
                                            }
                                        });
                                        ui.end_row();

                                        ui.label("RDS Named Pipe:");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.pipe_name)
                                                .desired_width(260.0),
                                        );
                                        ui.end_row();

                                        ui.label("TCP / HTTP Ports:");
                                        ui.horizontal(|ui| {
                                            ui.label("LAN TCP:");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.tcp_port)
                                                    .desired_width(72.0),
                                            );
                                            ui.label("Web HTTP:");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.http_port)
                                                    .desired_width(72.0),
                                            );
                                            ui.checkbox(
                                                &mut self.lan_share,
                                                "Share over LAN (bind 0.0.0.0 instead of 127.0.0.1)",
                                            );
                                        });
                                        ui.end_row();
                                    });
                                if let Some(h) = &self.running {
                                    ui.add_space(6.0);
                                    ui.monospace(
                                        RichText::new(format!(
                                            "Active: File={} | Pipe={} | TCP={} | HTTP={}",
                                            h.hosted_path.display(),
                                            h.pipe_endpoint,
                                            h.tcp_endpoint,
                                            h.http_endpoint
                                        ))
                                        .small()
                                        .color(green_dark),
                                    );
                                }
                            });

                        ui.add_space(10.0);
                        egui::Frame::NONE
                            .fill(card_bg)
                            .stroke(Stroke::new(1.0_f32, border_col))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(RichText::new("Scan Folders for Company Files (.fbw / .qbw)").color(title_col));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.button("Scan Folders Now").clicked() {
                                            self.scan_now();
                                        }
                                        if ui.button("Add Folder...").clicked() {
                                            if let Some(dir) = browse_folder() {
                                                let pb = PathBuf::from(dir);
                                                if !self.scan_folders.iter().any(|p| p == &pb) {
                                                    self.scan_folders.push(pb);
                                                }
                                                self.scan_now();
                                            }
                                        }
                                    });
                                });
                                ui.separator();
                                ui.horizontal_wrapped(|ui| {
                                    for folder in &self.scan_folders {
                                        ui.monospace(
                                            RichText::new(format!("[{}]", folder.display()))
                                                .small()
                                                .color(muted),
                                        );
                                    }
                                });
                                ui.add_space(6.0);
                                if self.discovered.is_empty() {
                                    ui.label(
                                        RichText::new("No .fbw or .qbw files found in configured scan folders.")
                                            .small()
                                            .color(muted),
                                    );
                                } else {
                                    let mut host_request: Option<PathBuf> = None;
                                    for item in &self.discovered {
                                        ui.horizontal(|ui| {
                                            ui.strong(&item.name);
                                            ui.label(RichText::new(item.kind).small().color(blue));
                                            ui.monospace(
                                                RichText::new(format!(
                                                    "{:.2} MB | {}",
                                                    item.size_bytes as f64 / (1024.0 * 1024.0),
                                                    item.modified
                                                ))
                                                .small()
                                                .color(muted),
                                            );
                                            if item.kind.starts_with("Urðarbrunnr") {
                                                if ui.small_button("Host This .fbw").clicked() {
                                                    host_request = Some(item.path.clone());
                                                }
                                            }
                                        });
                                    }
                                    if let Some(target) = host_request {
                                        self.stop_server();
                                        self.company_file_input = target.to_string_lossy().into_owned();
                                        self.start_server();
                                    }
                                }
                            });
                    }
                    DbTab::HealthAndTools => {
                        egui::Frame::NONE
                            .fill(card_bg)
                            .stroke(Stroke::new(1.0_f32, border_col))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(RichText::new("Database Integrity & Maintenance").color(title_col));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.add_enabled_ui(!self.maint_busy && self.running.is_some(), |ui| {
                                            if ui.button("Create Sealed Backup").clicked() {
                                                self.run_maintenance("backup");
                                            }
                                            if ui.button("Rebuild Data").clicked() {
                                                self.run_maintenance("rebuild");
                                            }
                                            if ui.button("Verify SHA-512 Chain").clicked() {
                                                self.run_maintenance("chain");
                                            }
                                            if ui.button("Verify Data").clicked() {
                                                self.run_maintenance("verify");
                                            }
                                        });
                                    });
                                });
                                ui.separator();
                                if let Some(m) = &self.metrics_cache {
                                    ui.label(format!("Company: {} ({})", m.company_name, m.edition));
                                    ui.monospace(format!(
                                        "Accounts: {} | Customers: {} | Vendors: {} | Items: {} | Invoices: {} | POs: {} | SOs: {}",
                                        m.account_count,
                                        m.customer_count,
                                        m.vendor_count,
                                        m.item_count,
                                        m.invoice_count,
                                        m.purchase_order_count,
                                        m.sales_order_count
                                    ));
                                    ui.monospace(format!(
                                        "Journal Seq: {} | SHA-512 Audit Seq: {} | Store Size: {} KB",
                                        m.journal_seq,
                                        m.audit_seq,
                                        m.file_bytes / 1024
                                    ));
                                } else {
                                    ui.label(
                                        RichText::new("Start hosting a .fbw store to inspect live metrics and run maintenance.")
                                            .small()
                                            .color(muted),
                                    );
                                }
                            });
                    }
                    DbTab::SessionsAndLocks => {
                        egui::Frame::NONE
                            .fill(card_bg)
                            .stroke(Stroke::new(1.0_f32, border_col))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.strong(
                                    RichText::new(format!(
                                        "Connected Users ({})",
                                        self.sessions_cache.len()
                                    ))
                                    .color(title_col),
                                );
                                ui.separator();
                                if self.sessions_cache.is_empty() {
                                    ui.label(RichText::new("No active client sessions connected.").small().color(muted));
                                } else {
                                    TableBuilder::new(ui)
                                        .id_salt("dbm_sessions_tbl")
                                        .striped(true)
                                        .column(Column::exact(140.0))
                                        .column(Column::exact(130.0))
                                        .column(Column::exact(130.0))
                                        .column(Column::exact(160.0))
                                        .column(Column::remainder())
                                        .header(20.0, |mut h| {
                                            h.col(|ui| { ui.strong("User"); });
                                            h.col(|ui| { ui.strong("Workstation"); });
                                            h.col(|ui| { ui.strong("Transport"); });
                                            h.col(|ui| { ui.strong("Active View"); });
                                            h.col(|ui| { ui.strong("Last Heartbeat (UTC)"); });
                                        })
                                        .body(|mut body| {
                                            for s in &self.sessions_cache {
                                                body.row(20.0, |mut row| {
                                                    row.col(|ui| { ui.strong(&s.username); });
                                                    row.col(|ui| { ui.label(&s.workstation); });
                                                    row.col(|ui| { ui.label(s.transport.label()); });
                                                    row.col(|ui| { ui.label(&s.active_view); });
                                                    row.col(|ui| { ui.monospace(s.last_seen.format("%H:%M:%S").to_string()); });
                                                });
                                            }
                                        });
                                }
                                ui.add_space(10.0);
                                ui.strong(
                                    RichText::new(format!(
                                        "Active Record Locks ({})",
                                        self.locks_cache.len()
                                    ))
                                    .color(title_col),
                                );
                                ui.separator();
                                if self.locks_cache.is_empty() {
                                    ui.label(RichText::new("No active edit locks held.").small().color(muted));
                                } else {
                                    for l in &self.locks_cache {
                                        ui.monospace(format!(
                                            "{} held by {} ({}) at {}",
                                            l.record_key,
                                            l.holder_user,
                                            l.holder_session_id,
                                            l.acquired_at.format("%H:%M:%S")
                                        ));
                                    }
                                }
                            });
                    }
                    DbTab::ActivityLog => {
                        egui::Frame::NONE
                            .fill(card_bg)
                            .stroke(Stroke::new(1.0_f32, border_col))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(RichText::new("Server Activity Log").color(title_col));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Clear Log").clicked() {
                                            self.logs.lock().unwrap().clear();
                                        }
                                    });
                                });
                                ui.separator();
                                let snapshot: Vec<String> =
                                    self.logs.lock().unwrap().iter().cloned().collect();
                                if snapshot.is_empty() {
                                    ui.label(RichText::new("No server events recorded yet.").small().color(muted));
                                } else {
                                    for line in &snapshot {
                                        ui.monospace(RichText::new(line).small());
                                    }
                                }
                            });
                    }
                });
            });

        if self.running.is_some() || self.maint_busy {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

fn load_db_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(DB_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn browse_fbw_file() -> Option<String> {
    #[cfg(windows)]
    {
        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Select Urðarbrunnr Company File (.fbw) to Host'
$d.Filter = 'FOSSBooks Company Files (*.fbw)|*.fbw|All Files (*.*)|*.*'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }
"#;
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn browse_folder() -> Option<String> {
    #[cfg(windows)]
    {
        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.FolderBrowserDialog
$d.Description = 'Select Folder Containing Company Files'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.SelectedPath }
"#;
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn open_url_in_browser(url: &str) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();
    }
    #[cfg(unix)]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

pub fn run_server_manager_gui(cfg: ServerManagerConfig) -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("FOSSBooks Database Server Manager {FOSSBOOKS_VERSION}"))
        .with_inner_size([1080.0, 720.0])
        .with_min_inner_size([860.0, 580.0]);
    if let Some(ico) = load_db_icon() {
        viewport = viewport.with_icon(ico);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "FOSSBooks Database Server Manager",
        options,
        Box::new(move |_cc| Ok(Box::new(DbManagerApp::new(cfg)))),
    )
}

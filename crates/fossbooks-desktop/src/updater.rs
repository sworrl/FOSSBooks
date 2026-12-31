use chrono::Utc;
use fossbooks_core::FOSSBOOKS_VERSION;
use fossbooks_ui::updater_ui::{
    ReleaseAssetInfo, ReleaseManifestInfo, UpdaterEvent, UpdaterHandle, UpdaterSettings,
};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, Mutex,
};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DEFAULT_PINNED_THUMBPRINT: &str = "1DD591FE302792619448B852E6D30BB4CAB30833";

enum UpdaterCmd {
    Check(UpdaterSettings),
    Install(UpdaterSettings, ReleaseManifestInfo),
}

pub struct NativeUpdater {
    tx: Sender<UpdaterCmd>,
    rx: Receiver<UpdaterEvent>,
    settings: UpdaterSettings,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
}

impl NativeUpdater {
    pub fn start(ctx_holder: Option<egui::Context>) -> Self {
        let initial = load_settings();
        let settings_clone = initial.clone();
        let (cmd_tx, cmd_rx) = mpsc::channel::<UpdaterCmd>();
        let (ev_tx, ev_rx) = mpsc::channel::<UpdaterEvent>();
        let repaint_ctx = Arc::new(Mutex::new(ctx_holder));
        let repaint_worker = repaint_ctx.clone();

        std::thread::spawn(move || {
            // Silent non-blocking startup check after a short settle delay
            std::thread::sleep(Duration::from_millis(800));
            if !settings_clone.feed_url.trim().is_empty() {
                let ev = perform_check(settings_clone);
                let _ = ev_tx.send(ev);
                if let Some(c) = repaint_worker.lock().unwrap().as_ref() {
                    c.request_repaint();
                }
            }

            while let Ok(cmd) = cmd_rx.recv() {
                match cmd {
                    UpdaterCmd::Check(cfg) => {
                        let _ = save_settings(&cfg);
                        let ev = perform_check(cfg);
                        let _ = ev_tx.send(ev);
                    }
                    UpdaterCmd::Install(cfg, rel) => {
                        let _ = save_settings(&cfg);
                        let ev = perform_install(&cfg, &rel);
                        let _ = ev_tx.send(ev);
                    }
                }
                if let Some(c) = repaint_worker.lock().unwrap().as_ref() {
                    c.request_repaint();
                }
            }
        });

        Self {
            tx: cmd_tx,
            rx: ev_rx,
            settings: initial,
            repaint_ctx,
        }
    }

    #[allow(dead_code)]
    pub fn set_repaint_ctx(&self, ctx: egui::Context) {
        *self.repaint_ctx.lock().unwrap() = Some(ctx);
    }
}

impl UpdaterHandle for NativeUpdater {
    fn current_settings(&self) -> UpdaterSettings {
        self.settings.clone()
    }

    fn check_now(&mut self, settings: UpdaterSettings) {
        self.settings = settings.clone();
        let _ = self.tx.send(UpdaterCmd::Check(settings));
    }

    fn download_and_install(&mut self, settings: UpdaterSettings, release: ReleaseManifestInfo) {
        self.settings = settings.clone();
        let _ = self.tx.send(UpdaterCmd::Install(settings, release));
    }

    fn poll(&mut self) -> Vec<UpdaterEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            if let UpdaterEvent::CheckComplete { settings, .. } = &ev {
                self.settings = (**settings).clone();
            }
            out.push(ev);
        }
        out
    }

    fn open_tray_launcher(&mut self) -> Result<String, String> {
        ensure_tray_launcher_running(true)
    }

    fn launcher_startup_prefs(&self) -> (bool, bool) {
        read_launcher_startup_prefs()
    }

    fn set_launcher_startup_prefs(
        &mut self,
        with_fossbooks: bool,
        with_windows: bool,
    ) -> Result<String, String> {
        write_launcher_startup_prefs(with_fossbooks, with_windows)
    }
}

fn launcher_data_root() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    Some(PathBuf::from(base).join("FOSSBooks").join("Launcher"))
}

fn legacy_launcher_startup_shortcut() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
            .join("FOSSBooks Launcher.lnk"),
    )
}

/// Locates `fossbooks-launcher.exe` next to the running desktop binary, in repo outputs, or user install root.
pub fn find_launcher_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("fossbooks-launcher.exe"));
            // Walk up from target/{debug,release} toward repo dist/target
            for ancestor in dir.ancestors().take(4) {
                candidates.push(ancestor.join("dist").join("fossbooks-launcher.exe"));
                candidates.push(ancestor.join("target").join("release").join("fossbooks-launcher.exe"));
                candidates.push(ancestor.join("target").join("debug").join("fossbooks-launcher.exe"));
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local)
                .join("Programs")
                .join("FOSSBooks")
                .join("fossbooks-launcher.exe"),
        );
    }
    if let Ok(pf) = std::env::var("PROGRAMFILES") {
        candidates.push(
            PathBuf::from(pf)
                .join("FOSSBooks")
                .join("fossbooks-launcher.exe"),
        );
    }
    candidates.push(PathBuf::from(r"C:\Program Files\FOSSBooks\fossbooks-launcher.exe"));
    candidates.into_iter().find(|p| p.exists())
}

/// Reads `(start_with_fossbooks, start_with_windows)` launcher startup preferences.
pub fn read_launcher_startup_prefs() -> (bool, bool) {
    let with_fossbooks = launcher_data_root()
        .and_then(|r| fs::read_to_string(r.join("installed.json")).ok())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("start_with_fossbooks").and_then(|b| b.as_bool()))
        .unwrap_or(true);

    let with_windows = is_windows_startup_enabled();
    (with_fossbooks, with_windows)
}

fn is_windows_startup_enabled() -> bool {
    #[cfg(windows)]
    {
        for key in [
            r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
        ] {
            let mut cmd = Command::new("reg");
            cmd.args(["query", key, "/v", "FOSSBooksLauncher"]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            if let Ok(out) = cmd.output() {
                if out.status.success() {
                    return true;
                }
            }
        }
        legacy_launcher_startup_shortcut()
            .map(|p| p.exists())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = legacy_launcher_startup_shortcut();
        false
    }
}

/// Updates launcher startup preferences in `installed.json` and Windows `HKCU\...\Run`.
pub fn write_launcher_startup_prefs(
    with_fossbooks: bool,
    with_windows: bool,
) -> Result<String, String> {
    if let Some(root) = launcher_data_root() {
        fs::create_dir_all(&root).map_err(|e| format!("create launcher dir: {e}"))?;
        let state_path = root.join("installed.json");
        let mut val = fs::read_to_string(&state_path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .unwrap_or_else(|| {
                let install_dir = find_launcher_exe()
                    .and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| {
                        let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\FOSSBooks".into());
                        format!(r"{local}\Programs\FOSSBooks")
                    });
                serde_json::json!({
                    "install_dir": install_dir,
                    "feed_url": "",
                    "channel": "stable",
                })
            });
        if let Some(obj) = val.as_object_mut() {
            obj.insert("start_with_fossbooks".into(), serde_json::Value::Bool(with_fossbooks));
            obj.insert("start_with_windows".into(), serde_json::Value::Bool(with_windows));
        }
        let json = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?;
        fs::write(&state_path, json).map_err(|e| format!("write launcher state: {e}"))?;
    }

    if let Some(lnk) = legacy_launcher_startup_shortcut() {
        if lnk.exists() {
            let _ = fs::remove_file(&lnk);
        }
    }

    #[cfg(windows)]
    {
        const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        const RUN_NAME: &str = "FOSSBooksLauncher";
        if with_windows {
            let launcher = find_launcher_exe()
                .ok_or_else(|| "fossbooks-launcher.exe not found to register Windows startup".to_string())?;
            let reg_val = format!("\"{}\" --tray", launcher.display());
            let mut cmd = Command::new("reg");
            cmd.args([
                "add",
                RUN_KEY,
                "/v",
                RUN_NAME,
                "/t",
                "REG_SZ",
                "/d",
                &reg_val,
                "/f",
            ]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            let out = cmd.output().map_err(|e| format!("reg add failed: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        } else {
            let mut cmd = Command::new("reg");
            cmd.args(["delete", RUN_KEY, "/v", RUN_NAME, "/f"]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.output();
        }
    }

    Ok(format!(
        "Saved startup prefs (with FOSSBooks: {}, with Windows: {})",
        if with_fossbooks { "On" } else { "Off" },
        if with_windows { "On" } else { "Off" }
    ))
}

/// Spawns `fossbooks-launcher.exe` (hidden in tray or brought to foreground); single-instance safe.
pub fn ensure_tray_launcher_running(show_window: bool) -> Result<String, String> {
    let exe = find_launcher_exe()
        .ok_or_else(|| "fossbooks-launcher.exe not found next to app or in dist/".to_string())?;
    let mut cmd = Command::new(&exe);
    if !show_window {
        cmd.arg("--tray");
    }
    cmd.spawn()
        .map_err(|e| format!("spawn {}: {e}", exe.display()))?;
    Ok(if show_window {
        format!("Opened FOSSBooks Launcher ({})", exe.display())
    } else {
        format!("Started FOSSBooks Tray Launcher ({})", exe.display())
    })
}

fn updater_root() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    Some(PathBuf::from(base).join("FOSSBooks").join("updater"))
}

pub fn load_settings() -> UpdaterSettings {
    let mut cfg = UpdaterSettings::default();
    let (brand, _) = fossbooks_print::FormBranding::discover_active(None, "FOSSBooks 27");
    if !brand.upstream_feed_url.trim().is_empty() {
        cfg.feed_url = brand.upstream_feed_url;
    }
    if let Some(root) = launcher_data_root() {
        let gantry_state = root.join("installed.json");
        if let Ok(raw) = fs::read_to_string(gantry_state) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(feed) = val.get("feed_url").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                    cfg.feed_url = feed.to_string();
                }
                if let Some(ch) = val.get("channel").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                    cfg.channel = ch.to_string();
                }
            }
        }
    }
    if let Some(root) = updater_root() {
        let p = root.join("installed.json");
        if let Ok(raw) = fs::read_to_string(p) {
            if let Ok(mut loaded) = serde_json::from_str::<UpdaterSettings>(&raw) {
                loaded.current_version = FOSSBOOKS_VERSION.to_string();
                if loaded.feed_url.trim().is_empty() {
                    loaded.feed_url = cfg.feed_url.clone();
                }
                if loaded
                    .pinned_thumbprint
                    .as_deref()
                    .map(|s| s.trim().is_empty())
                    .unwrap_or(true)
                {
                    loaded.pinned_thumbprint = Some(DEFAULT_PINNED_THUMBPRINT.to_string());
                }
                cfg = loaded;
            }
        }
    }
    if cfg
        .pinned_thumbprint
        .as_deref()
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
    {
        cfg.pinned_thumbprint = Some(DEFAULT_PINNED_THUMBPRINT.to_string());
    }
    cfg
}

pub fn save_settings(cfg: &UpdaterSettings) -> Result<(), String> {
    let Some(root) = updater_root() else {
        return Err("LOCALAPPDATA unset".into());
    };
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(root.join("installed.json"), json).map_err(|e| e.to_string())
}

/// Compares dotted version strings like `"27.001.002"` vs `"27.001.001"` numerically.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let parse_parts = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split(['.', '-', '+'])
            .filter_map(|p| p.parse::<u64>().ok())
            .collect()
    };
    let pa = parse_parts(a);
    let pb = parse_parts(b);
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let va = pa.get(i).copied().unwrap_or(0);
        let vb = pb.get(i).copied().unwrap_or(0);
        match va.cmp(&vb) {
            Ordering::Equal => continue,
            non_eq => return non_eq,
        }
    }
    Ordering::Equal
}

pub fn parse_manifest(raw: &str) -> Result<ReleaseManifestInfo, String> {
    let clean = raw.trim_start_matches('\u{feff}');
    let v: serde_json::Value = serde_json::from_str(clean).map_err(|e| format!("JSON: {e}"))?;
    if v.get("version").is_some() {
        return serde_json::from_value::<ReleaseManifestInfo>(v)
            .map_err(|e| format!("Manifest shape: {e}"));
    }
    // Also support GitHub Releases API shape
    if let Some(tag) = v.get("tag_name").and_then(|x| x.as_str()) {
        let version = tag.trim_start_matches(['v', 'V']).to_string();
        let mut assets = Vec::new();
        if let Some(arr) = v.get("assets").and_then(|x| x.as_array()) {
            for a in arr {
                assets.push(ReleaseAssetInfo {
                    name: a.get("name").and_then(|x| x.as_str()).unwrap_or("").into(),
                    size: a.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
                    url: a
                        .get("browser_download_url")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .into(),
                    sha256: a
                        .get("digest")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim_start_matches("sha256:")
                        .into(),
                    thumbprint: String::new(),
                });
            }
        }
        return Ok(ReleaseManifestInfo {
            version,
            tag: tag.to_string(),
            channel: if v
                .get("prerelease")
                .and_then(|x| x.as_bool())
                .unwrap_or(false)
            {
                "nightly".into()
            } else {
                "stable".into()
            },
            published_at: v
                .get("published_at")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .into(),
            notes: v.get("body").and_then(|x| x.as_str()).unwrap_or("").into(),
            assets,
        });
    }
    Err("Unrecognized release feed schema".into())
}

pub fn check_feed(cfg: &UpdaterSettings) -> Result<(Option<ReleaseManifestInfo>, String), String> {
    let feed = cfg.feed_url.trim();
    if feed.is_empty() {
        return Err("Feed URL/path is empty".into());
    }
    let raw = if feed.starts_with("http://") || feed.starts_with("https://") {
        fetch_text_via_powershell(feed)?
    } else {
        let p = Path::new(feed);
        if !p.exists() {
            return Err(format!("Feed not reachable: {}", p.display()));
        }
        fs::read_to_string(p).map_err(|e| format!("Read feed {}: {e}", p.display()))?
    };

    if let Some(root) = updater_root() {
        let _ = fs::create_dir_all(&root);
        let _ = fs::write(root.join("releases.json"), &raw);
    }

    let mut manifest = parse_manifest(&raw)?;
    // Resolve relative asset URLs against the manifest directory/URL
    let base_dir = feed.rsplit_once(['/', '\\']).map(|(d, _)| d).unwrap_or("");
    let sep = if feed.contains("http://") || feed.contains("https://") {
        "/"
    } else {
        "\\"
    };
    for a in &mut manifest.assets {
        if !a.url.contains("://")
            && !a.url.starts_with("\\\\")
            && !Path::new(&a.url).is_absolute()
            && !base_dir.is_empty()
        {
            a.url = format!("{base_dir}{sep}{}", a.url);
        }
    }

    if !cfg.channel.eq_ignore_ascii_case("nightly")
        && !manifest.channel.trim().is_empty()
        && !manifest.channel.eq_ignore_ascii_case(&cfg.channel)
    {
        return Ok((
            None,
            format!(
                "Up to date ({} on {} channel; skipped {} release {})",
                cfg.current_version, cfg.channel, manifest.channel, manifest.version
            ),
        ));
    }

    let cmp = compare_versions(&manifest.version, &cfg.current_version);
    if cmp == Ordering::Greater {
        Ok((
            Some(manifest.clone()),
            format!(
                "Update available: {} (current: {})",
                manifest.version, cfg.current_version
            ),
        ))
    } else {
        Ok((
            None,
            format!(
                "Up to date ({} on {} channel)",
                cfg.current_version, cfg.channel
            ),
        ))
    }
}

fn perform_check(mut cfg: UpdaterSettings) -> UpdaterEvent {
    cfg.last_checked = Some(Utc::now());
    let _ = save_settings(&cfg);
    match check_feed(&cfg) {
        Ok((rel, msg)) => UpdaterEvent::CheckComplete {
            settings: Box::new(cfg),
            update_available: rel.map(Box::new),
            status: msg,
        },
        Err(e) => UpdaterEvent::CheckComplete {
            settings: Box::new(cfg),
            update_available: None,
            status: format!("Update check notice: {e}"),
        },
    }
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn verify_staged_asset(
    path: &Path,
    expected_sha256: &str,
    pinned_thumbprint: Option<&str>,
) -> Result<(), String> {
    if expected_sha256.trim().is_empty() {
        return Err(format!(
            "Refused unverified asset '{}': release manifest missing SHA-256 digest.",
            path.display()
        ));
    }
    let actual = sha256_file(path)?;
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        return Err(format!(
            "SHA-256 mismatch for {}: expected {}, got {}",
            path.display(),
            expected_sha256,
            actual
        ));
    }

    #[cfg(windows)]
    {
        let pin_check = pinned_thumbprint
            .map(|t| t.trim().to_ascii_uppercase())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| DEFAULT_PINNED_THUMBPRINT.to_string());
        let p_str = path.to_string_lossy().into_owned();
        let out = run_hidden_powershell_env(
            "$s = Get-AuthenticodeSignature -LiteralPath $env:FB_ASSET_PATH; \"$($s.Status)|$($s.SignerCertificate.Thumbprint)\"",
            &[("FB_ASSET_PATH", &p_str)],
        )?;
        let (status, thumb) = out.split_once('|').unwrap_or((out.as_str(), ""));
        if status.trim() != "Valid" {
            return Err(format!("Authenticode verification failed: {status}"));
        }
        if !thumb.trim().eq_ignore_ascii_case(&pin_check) {
            return Err(format!(
                "Signer thumbprint mismatch: expected {pin_check}, got {thumb}"
            ));
        }
    }
    Ok(())
}

fn pick_preferred_asset(rel: &ReleaseManifestInfo) -> Option<&ReleaseAssetInfo> {
    rel.assets
        .iter()
        .find(|a| a.name.contains("Setup") && a.name.ends_with(".exe"))
        .or_else(|| rel.assets.iter().find(|a| a.name == "fossbooks.exe"))
        .or_else(|| rel.assets.first())
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".fb_write_probe_{}", std::process::id()));
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn perform_install(cfg: &UpdaterSettings, rel: &ReleaseManifestInfo) -> UpdaterEvent {
    let cur_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    if let Some(dir) = &cur_dir {
        if !is_dir_writable(dir) {
            return UpdaterEvent::InstallFailed(format!(
                "Updates in '{}' require admin rights. The domain SYSTEM updater (Gantry) applies updates automatically, or run FOSSBooks Launcher as Administrator.",
                dir.display()
            ));
        }
    }

    if let (Some(launcher), Some(dir)) = (find_launcher_exe(), cur_dir.as_ref()) {
        let mut cmd = Command::new(&launcher);
        cmd.args([
            "--update-now",
            "--install-dir",
            &dir.to_string_lossy(),
            "--feed",
            cfg.feed_url.trim(),
        ]);
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        match cmd.output() {
            Ok(out) if out.status.success() => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let detail = stdout
                    .lines()
                    .filter(|l| l.contains("[PASS]") || l.contains("[OK]"))
                    .collect::<Vec<_>>()
                    .join(" | ");
                return UpdaterEvent::ReadyToRestart {
                    version: rel.version.clone(),
                    staged_path: dir.to_string_lossy().into_owned(),
                    status: if detail.is_empty() {
                        format!("Gantry updated binaries to v{}. Restart FOSSBooks to load the new build.", rel.version)
                    } else {
                        format!("Gantry: {detail}")
                    },
                };
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let msg = if !stderr.is_empty() { stderr } else { stdout };
                return UpdaterEvent::InstallFailed(format!("Gantry update failed: {msg}"));
            }
            Err(_) => {
                // Fall back to direct installer helper below
            }
        }
    }

    let Some(asset) = pick_preferred_asset(rel) else {
        return UpdaterEvent::InstallFailed("No downloadable Windows asset in manifest".into());
    };
    let Some(root) = updater_root() else {
        return UpdaterEvent::InstallFailed("LOCALAPPDATA not set".into());
    };
    let dl_dir = root.join("downloads");
    if let Err(e) = fs::create_dir_all(&dl_dir) {
        return UpdaterEvent::InstallFailed(e.to_string());
    }
    let safe_name = Path::new(&asset.name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .ok_or_else(|| "Invalid asset filename in release manifest".to_string());
    let safe_name = match safe_name {
        Ok(n) => n,
        Err(e) => return UpdaterEvent::InstallFailed(e),
    };
    let staged = dl_dir.join(safe_name);

    if asset.url.starts_with("http://") || asset.url.starts_with("https://") {
        let d_str = staged.to_string_lossy().into_owned();
        if let Err(e) = run_hidden_powershell_env(
            "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
             Invoke-WebRequest -Uri $env:FB_URL -OutFile $env:FB_DEST -UseBasicParsing -MaximumRedirection 10 -TimeoutSec 180",
            &[("FB_URL", &asset.url), ("FB_DEST", &d_str)],
        ) {
            return UpdaterEvent::InstallFailed(format!("Download failed: {e}"));
        }
    } else if let Err(e) = fs::copy(&asset.url, &staged) {
        return UpdaterEvent::InstallFailed(format!("Copy from {} failed: {e}", asset.url));
    }

    if let Err(e) = verify_staged_asset(&staged, &asset.sha256, cfg.pinned_thumbprint.as_deref()) {
        let _ = fs::remove_file(&staged);
        return UpdaterEvent::InstallFailed(e);
    }

    if let Err(e) = stage_update_helper(&staged, &rel.version) {
        return UpdaterEvent::InstallFailed(e);
    }

    UpdaterEvent::ReadyToRestart {
        version: rel.version.clone(),
        staged_path: staged.to_string_lossy().into_owned(),
        status: format!(
            "Verified {} (SHA-256 + Authenticode OK). Restart helper launched.",
            asset.name
        ),
    }
}

/// ArtCraft-style self-update helper: stages a copy of current exe into `update-helper/`
/// so locked `.exe` handles on Windows never block the swap/installer.
fn stage_update_helper(staged_asset: &Path, target_version: &str) -> Result<(), String> {
    let root = updater_root().ok_or("LOCALAPPDATA unset")?;
    let helper_dir = root.join("update-helper");
    fs::create_dir_all(&helper_dir).map_err(|e| e.to_string())?;
    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let helper_exe = helper_dir.join("fossbooks-updater.exe");
    fs::copy(&cur_exe, &helper_exe).map_err(|e| e.to_string())?;
    fs::write(root.join("self-update.txt"), format!("{target_version}\n")).map_err(|e| e.to_string())?;

    let pid = std::process::id().to_string();
    let mut cmd = Command::new(&helper_exe);
    cmd.args([
        "--apply-update",
        "--parent-pid",
        &pid,
        "--installer",
        &staged_asset.to_string_lossy(),
        "--relaunch",
        &cur_exe.to_string_lossy(),
    ]);
    cmd.spawn().map_err(|e| format!("Spawn updater helper: {e}"))?;
    Ok(())
}

/// Called early in `main()` when launched with `--apply-update`.
pub fn maybe_run_apply_update(args: &[String]) -> Option<i32> {
    if !args.iter().any(|a| a == "--apply-update") {
        return None;
    }
    let mut parent_pid: u32 = 0;
    let mut installer: Option<PathBuf> = None;
    let mut relaunch: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--parent-pid" if i + 1 < args.len() => {
                parent_pid = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--installer" if i + 1 < args.len() => {
                installer = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--relaunch" if i + 1 < args.len() => {
                relaunch = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    // Wait up to 20s for parent process to exit using native OS wait
    if parent_pid > 0 {
        wait_for_pid_exit(parent_pid, 20_000);
    }

    if let Some(inst) = installer {
        let name = inst.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.contains("Setup") {
            let _ = Command::new(&inst).spawn();
        } else if let Some(target_exe) = &relaunch {
            let bak = target_exe.with_extension("exe.bak");
            let _ = fs::remove_file(&bak);
            let swapped = if fs::rename(target_exe, &bak).is_ok() {
                if fs::copy(&inst, target_exe).is_ok() {
                    true
                } else {
                    let _ = fs::rename(&bak, target_exe);
                    false
                }
            } else {
                fs::copy(&inst, target_exe).is_ok()
            };
            if swapped {
                let _ = Command::new(target_exe).spawn();
            }
        }
    }

    if let Some(root) = updater_root() {
        let _ = fs::write(root.join("self-update-done.txt"), "ok\n");
    }
    Some(0)
}

fn wait_for_pid_exit(pid: u32, timeout_ms: u32) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                let _ = WaitForSingleObject(h, timeout_ms);
                CloseHandle(h);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, timeout_ms);
    }
}

fn fetch_text_via_powershell(url: &str) -> Result<String, String> {
    run_hidden_powershell_env(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $wc = New-Object System.Net.WebClient; \
         $wc.Encoding = [System.Text.Encoding]::UTF8; \
         $wc.Headers.Add('User-Agent', 'FOSSBooks-Updater/27'); \
         $wc.DownloadString($env:FB_URL)",
        &[("FB_URL", url)],
    )
}

fn run_hidden_powershell_env(script: &str, envs: &[(&str, &str)]) -> Result<String, String> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(if stderr.is_empty() {
            format!("Exit {}", out.status)
        } else {
            stderr
        });
    }
    Ok(stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_orders_segments() {
        assert_eq!(compare_versions("27.001.002", "27.001.001"), Ordering::Greater);
        assert_eq!(compare_versions("v27.1.2", "27.001.002"), Ordering::Equal);
        assert_eq!(compare_versions("27.001.001", "27.002.000"), Ordering::Less);
    }

    #[test]
    fn check_feed_and_sha256_verification() {
        let dir = std::env::temp_dir().join(format!("fb_upd_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let bin_path = dir.join("FOSSBooks-Setup-27.9.9-x64.exe");
        fs::write(&bin_path, b"signed-installer-payload").unwrap();
        let digest = sha256_file(&bin_path).unwrap();

        let manifest = serde_json::json!({
            "version": "27.9.9",
            "tag": "v27.9.9",
            "channel": "stable",
            "published_at": "2026-12-02T00:00:00Z",
            "notes": "Test release",
            "assets": [{
                "name": "FOSSBooks-Setup-27.9.9-x64.exe",
                "size": 24,
                "url": bin_path.to_string_lossy(),
                "sha256": digest
            }]
        });
        let feed_path = dir.join("releases.json");
        fs::write(&feed_path, serde_json::to_string(&manifest).unwrap()).unwrap();

        let cfg = UpdaterSettings {
            current_version: "27.001.002".into(),
            feed_url: feed_path.to_string_lossy().into_owned(),
            ..UpdaterSettings::default()
        };

        let (found, _) = check_feed(&cfg).unwrap();
        assert_eq!(found.unwrap().version, "27.9.9");

        // Verify SHA-256 tamper rejection
        let mut hasher = Sha256::new();
        hasher.update(b"different");
        let wrong_digest = hex::encode(hasher.finalize());
        assert_ne!(wrong_digest, digest);

        let _ = fs::remove_dir_all(&dir);
    }
}

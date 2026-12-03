use chrono::Utc;
use fossbooks_core::FOSSBOOKS_VERSION;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const PINNED_THUMBPRINT: &str = "1DD591FE302792619448B852E6D30BB4CAB30833";
pub const DEFAULT_GITHUB_FEED_URL: &str =
    "https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json";
pub const GITHUB_REPO_URL: &str = "https://github.com/sworrl/FOSSBooks";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/sworrl/FOSSBooks/releases";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentAsset {
    pub id: String,
    pub display_name: String,
    pub exe_name: String,
    pub version: String,
    pub tag: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub thumbprint: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherFeed {
    pub version: String,
    pub tag: String,
    pub channel: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub components: Vec<ComponentAsset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledComponentRecord {
    pub version: String,
    pub sha256: String,
    pub updated_at: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherInstalledState {
    pub install_dir: String,
    pub feed_url: String,
    pub channel: String,
    #[serde(default)]
    pub etag: String,
    #[serde(default)]
    pub last_check: String,
    #[serde(default = "default_true")]
    pub start_with_fossbooks: bool,
    #[serde(default)]
    pub start_with_windows: bool,
    #[serde(default)]
    pub components: BTreeMap<String, InstalledComponentRecord>,
}

impl Default for LauncherInstalledState {
    fn default() -> Self {
        let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\FOSSBooks".into());
        let exe_sibling_dir = std::env::current_exe().ok().and_then(|p| {
            let dir = p.parent()?.to_path_buf();
            if dir.join("branding").join("branding.json").exists() || dir.join("fossbooks.exe").exists() {
                Some(dir)
            } else {
                None
            }
        });
        let install_dir = exe_sibling_dir
            .unwrap_or_else(|| PathBuf::from(&local).join("Programs").join("FOSSBooks"))
            .to_string_lossy()
            .into_owned();
        let default_feed = load_install_branding(Path::new(&install_dir))
            .map(|b| b.upstream_feed_url)
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(detect_default_feed_url);
        let mut components = BTreeMap::new();
        for (id, exe) in [
            ("fossbooks-desktop", "fossbooks.exe"),
            ("fossbooks-db", "fossbooks-db.exe"),
            ("fossbooks-launcher", "fossbooks-launcher.exe"),
        ] {
            let p = Path::new(&install_dir).join(exe);
            let sha = sha256_file(&p).unwrap_or_default();
            let ver = if p.exists() || id == "fossbooks-launcher" {
                FOSSBOOKS_VERSION.to_string()
            } else {
                "0.0.0".to_string()
            };
            components.insert(
                id.into(),
                InstalledComponentRecord {
                    version: ver,
                    sha256: sha,
                    updated_at: Utc::now().to_rfc3339(),
                },
            );
        }
        Self {
            install_dir,
            feed_url: default_feed,
            channel: "stable".into(),
            etag: String::new(),
            last_check: String::new(),
            start_with_fossbooks: true,
            start_with_windows: false,
            components,
        }
    }
}

pub fn launcher_data_dir() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("FOSSBooks").join("Launcher"))
        .unwrap_or_else(|_| std::env::temp_dir().join("fossbooks_launcher"))
}

pub fn detect_default_feed_url() -> String {
    DEFAULT_GITHUB_FEED_URL.to_string()
}

pub fn load_install_branding(install_dir: &Path) -> Option<fossbooks_print::FormBranding> {
    let local_brand = install_dir.join("branding");
    if local_brand.join("branding.json").exists() {
        if let Ok(b) = fossbooks_print::FormBranding::load_from_dir(&local_brand) {
            return Some(b);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sib = dir.join("branding");
            if sib.join("branding.json").exists() {
                if let Ok(b) = fossbooks_print::FormBranding::load_from_dir(&sib) {
                    return Some(b);
                }
            }
        }
    }
    let user_dir = fossbooks_print::FormBranding::default_user_branding_dir();
    if user_dir.join("branding.json").exists() {
        if let Ok(b) = fossbooks_print::FormBranding::load_from_dir(&user_dir) {
            return Some(b);
        }
    }
    None
}

pub fn detect_installed_version(
    state: &LauncherInstalledState,
    comp_id: &str,
    exe_name: &str,
    remote: Option<&ComponentAsset>,
) -> String {
    if comp_id == "fossbooks-launcher" {
        return FOSSBOOKS_VERSION.to_string();
    }
    let mut candidates = vec![PathBuf::from(&state.install_dir).join(exe_name)];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(exe_name));
        }
    }
    for cand in candidates {
        if cand.exists() {
            if let Some(r) = remote {
                if let Ok(sha) = sha256_file(&cand) {
                    if !r.sha256.trim().is_empty() && sha.eq_ignore_ascii_case(r.sha256.trim()) {
                        return r.version.clone();
                    }
                }
            }
            if let Some(rec) = state.components.get(comp_id) {
                if !rec.version.trim().is_empty() && rec.version != "0.0.0" {
                    return rec.version.clone();
                }
            }
            return FOSSBOOKS_VERSION.to_string();
        }
    }
    state
        .components
        .get(comp_id)
        .map(|r| r.version.clone())
        .filter(|v| !v.trim().is_empty() && v != "0.0.0")
        .unwrap_or_else(|| "Not Installed".to_string())
}

pub fn load_installed_state(override_install: Option<&Path>, override_feed: Option<&str>) -> LauncherInstalledState {
    let p = launcher_data_dir().join("installed.json");
    let mut state = fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str::<LauncherInstalledState>(&s).ok())
        .unwrap_or_default();

    if let Some(dir) = override_install {
        state.install_dir = dir.to_string_lossy().into_owned();
    }
    if let Some(feed) = override_feed {
        state.feed_url = feed.to_string();
    }
    if state.feed_url.trim().is_empty() {
        let det = detect_default_feed_url();
        if !det.is_empty() {
            state.feed_url = det;
        }
    }
    state
}

pub fn save_installed_state(state: &LauncherInstalledState) -> Result<(), String> {
    let root = launcher_data_dir();
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(root.join("installed.json"), json).map_err(|e| e.to_string())
}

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

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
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

fn run_hidden_powershell(script: &str) -> Result<String, String> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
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

pub fn fetch_feed(feed_url_or_path: &str) -> Result<LauncherFeed, String> {
    let trimmed = feed_url_or_path.trim();
    if trimmed.is_empty() {
        return Err("No feed URL or local/UNC releases.json path configured".into());
    }
    let raw = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let u_esc = trimmed.replace('\'', "''");
        run_hidden_powershell(&format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
             [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
             $wc = New-Object System.Net.WebClient; \
             $wc.Encoding = [System.Text.Encoding]::UTF8; \
             $wc.Headers.Add('User-Agent', 'FOSSBooks-Updater/27'); \
             $wc.DownloadString('{u_esc}')"
        ))?
    } else {
        fs::read_to_string(trimmed).map_err(|e| format!("read {trimmed}: {e}"))?
    };

    let clean = raw.trim_start_matches('\u{feff}');
    let feed: LauncherFeed = serde_json::from_str(clean).map_err(|e| format!("parse feed: {e}"))?;
    let cache_dir = launcher_data_dir();
    let _ = fs::create_dir_all(&cache_dir);
    let _ = fs::write(cache_dir.join("releases.json"), clean);
    Ok(feed)
}

pub fn resolve_asset_source(feed_url_or_path: &str, asset_url: &str) -> String {
    if asset_url.starts_with("http://") || asset_url.starts_with("https://") || Path::new(asset_url).is_absolute() {
        return asset_url.to_string();
    }
    if feed_url_or_path.starts_with("http://") || feed_url_or_path.starts_with("https://") {
        if let Some((base, _)) = feed_url_or_path.rsplit_once('/') {
            return format!("{base}/{}", asset_url.trim_start_matches('/'));
        }
    }
    if let Some(parent) = Path::new(feed_url_or_path).parent() {
        return parent.join(asset_url).to_string_lossy().into_owned();
    }
    asset_url.to_string()
}

pub fn verify_staged_binary(path: &Path, expected_sha256: &str, expected_thumbprint: &str) -> Result<(), String> {
    let actual_sha = sha256_file(path)?;
    if !expected_sha256.trim().is_empty() && !actual_sha.eq_ignore_ascii_case(expected_sha256.trim()) {
        return Err(format!(
            "SHA-256 mismatch on {}: expected {}, got {}",
            path.display(),
            expected_sha256,
            actual_sha
        ));
    }

    #[cfg(windows)]
    {
        let pe_bytes = fs::read(path).map_err(|e| e.to_string())?;
        if pe_bytes.starts_with(b"MZ") {
            let p_esc = path.to_string_lossy().replace('\'', "''");
            let sig_out = run_hidden_powershell(&format!(
                "$s = Get-AuthenticodeSignature -FilePath '{p_esc}'; \"$($s.Status)|$($s.SignerCertificate.Thumbprint)\""
            ))?;
            let mut parts = sig_out.split('|');
            let status = parts.next().unwrap_or("").trim();
            let thumb = parts.next().unwrap_or("").trim();
            if status != "Valid" {
                return Err(format!("Authenticode status={status} for {}", path.display()));
            }
            let pin = if expected_thumbprint.trim().is_empty() {
                PINNED_THUMBPRINT
            } else {
                expected_thumbprint.trim()
            };
            if !thumb.eq_ignore_ascii_case(pin) {
                return Err(format!("Thumbprint mismatch: got {thumb}, expected {pin}"));
            }
        }
    }
    Ok(())
}

pub fn download_and_verify_component(
    feed_url_or_path: &str,
    comp: &ComponentAsset,
) -> Result<PathBuf, String> {
    let dl_dir = launcher_data_dir().join("downloads").join(&comp.version);
    fs::create_dir_all(&dl_dir).map_err(|e| e.to_string())?;
    let staged = dl_dir.join(&comp.exe_name);
    let src = resolve_asset_source(feed_url_or_path, &comp.url);

    if src.starts_with("http://") || src.starts_with("https://") {
        let s_esc = src.replace('\'', "''");
        let d_esc = staged.to_string_lossy().replace('\'', "''");
        run_hidden_powershell(&format!(
            "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
             $wc = New-Object System.Net.WebClient; \
             $wc.CachePolicy = New-Object System.Net.Cache.RequestCachePolicy([System.Net.Cache.RequestCacheLevel]::BypassCache); \
             $wc.Headers.Add('User-Agent', 'FOSSBooks-Updater/27'); \
             $wc.DownloadFile('{s_esc}', '{d_esc}')"
        ))?;
    } else {
        fs::copy(&src, &staged).map_err(|e| format!("copy {src}: {e}"))?;
    }

    verify_staged_binary(&staged, &comp.sha256, &comp.thumbprint)?;
    Ok(staged)
}

pub fn apply_component_update(
    state: &mut LauncherInstalledState,
    comp: &ComponentAsset,
    staged: &Path,
) -> Result<String, String> {
    apply_component_update_with_persist(state, comp, staged, true)
}

pub fn apply_component_update_with_persist(
    state: &mut LauncherInstalledState,
    comp: &ComponentAsset,
    staged: &Path,
    persist: bool,
) -> Result<String, String> {
    let install_dir = PathBuf::from(&state.install_dir);
    fs::create_dir_all(&install_dir).map_err(|e| e.to_string())?;
    let target = install_dir.join(&comp.exe_name);

    if comp.id == "fossbooks-launcher" && persist {
        let helper_dir = launcher_data_dir().join("launcher-update-helper");
        fs::create_dir_all(&helper_dir).map_err(|e| e.to_string())?;
        let helper_exe = helper_dir.join("fossbooks-launcher.exe");
        let cur_exe = std::env::current_exe().unwrap_or_else(|_| target.clone());
        let _ = fs::copy(&cur_exe, &helper_exe).or_else(|_| fs::copy(staged, &helper_exe));
        let pid = std::process::id();
        let _ = fs::write(
            launcher_data_dir().join("self-update.txt"),
            format!("pending {} -> {}\n", comp.version, target.display()),
        );
        state.components.insert(
            comp.id.clone(),
            InstalledComponentRecord {
                version: comp.version.clone(),
                sha256: comp.sha256.clone(),
                updated_at: Utc::now().to_rfc3339(),
            },
        );
        let _ = save_installed_state(state);

        // If target is currently running (matches cur_exe), hand off swap to helper process cleanly
        if helper_exe.exists()
            && target
                .file_name()
                .map(|n| cur_exe.file_name() == Some(n))
                .unwrap_or(false)
            && fs::copy(staged, &target).is_err()
        {
            Command::new(&helper_exe)
                .args([
                    "--apply-self-update",
                    "--parent-pid",
                    &pid.to_string(),
                    "--src",
                    &staged.to_string_lossy(),
                    "--target",
                    &target.to_string_lossy(),
                    "--relaunch",
                ])
                .spawn()
                .map_err(|e| format!("spawn launcher helper: {e}"))?;
            return Ok(format!(
                "Staged {} v{} via launcher-update-helper (ready for swap on exit)",
                comp.display_name, comp.version
            ));
        }
    }

    let mut restarted_db = false;
    if comp.id == "fossbooks-db" && persist {
        #[cfg(windows)]
        {
            let _ = run_hidden_powershell("if (Get-Process fossbooks-db -ErrorAction SilentlyContinue) { Stop-Process -Name fossbooks-db -Force; 'STOPPED' }");
            std::thread::sleep(Duration::from_millis(250));
            restarted_db = true;
        }
    }

    if target.exists() {
        let bak = target.with_extension("exe.bak");
        let _ = fs::copy(&target, &bak);
    }
    fs::copy(staged, &target).map_err(|e| format!("replace {}: {e}", target.display()))?;

    if restarted_db && target.exists() {
        let _ = Command::new(&target).spawn();
    }

    state.components.insert(
        comp.id.clone(),
        InstalledComponentRecord {
            version: comp.version.clone(),
            sha256: comp.sha256.clone(),
            updated_at: Utc::now().to_rfc3339(),
        },
    );
    if persist {
        save_installed_state(state)?;
    }
    Ok(format!(
        "Updated {} -> v{} (SHA-256 + Authenticode verified)",
        comp.display_name, comp.version
    ))
}

pub fn maybe_run_self_update_helper(args: &[String]) -> Option<i32> {
    if !args.iter().any(|a| a == "--apply-self-update") {
        return None;
    }
    let mut parent_pid: u32 = 0;
    let mut src: Option<PathBuf> = None;
    let mut target: Option<PathBuf> = None;
    let mut relaunch = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--parent-pid" if i + 1 < args.len() => {
                parent_pid = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--src" if i + 1 < args.len() => {
                src = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--target" if i + 1 < args.len() => {
                target = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--relaunch" => {
                relaunch = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    if parent_pid > 0 {
        for _ in 0..60 {
            let up = run_hidden_powershell(&format!(
                "if (Get-Process -Id {parent_pid} -ErrorAction SilentlyContinue) {{ 'UP' }}"
            ))
            .map(|s| s.contains("UP"))
            .unwrap_or(false);
            if !up {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    if let (Some(s), Some(t)) = (src, target) {
        if let Some(p) = t.parent() {
            let _ = fs::create_dir_all(p);
        }
        let bak = t.with_extension("exe.bak");
        let _ = fs::copy(&t, &bak);
        if fs::copy(&s, &t).is_ok() && relaunch {
            let _ = Command::new(&t).arg("--tray").spawn();
        }
    }
    let _ = fs::write(launcher_data_dir().join("self-update-done.txt"), "ok\n");
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_multi_component_update_and_sha256_check() {
        let dir = std::env::temp_dir().join(format!("fb_launch_test_{}", uuid::Uuid::new_v4()));
        let feed_dir = dir.join("feed");
        let install_dir = dir.join("install");
        fs::create_dir_all(&feed_dir).unwrap();
        fs::create_dir_all(&install_dir).unwrap();

        let desk_bin = feed_dir.join("fossbooks.exe");
        let db_bin = feed_dir.join("fossbooks-db.exe");
        fs::write(&desk_bin, b"desktop-v27-001-003").unwrap();
        fs::write(&db_bin, b"db-v27-001-003").unwrap();

        let feed = LauncherFeed {
            version: "27.001.003".into(),
            tag: "v27.001.003".into(),
            channel: "stable".into(),
            published_at: "2026-12-02T06:00:00Z".into(),
            notes: "Test multi-component feed".into(),
            components: vec![
                ComponentAsset {
                    id: "fossbooks-desktop".into(),
                    display_name: "FOSSBooks Desktop".into(),
                    exe_name: "fossbooks.exe".into(),
                    version: "27.001.003".into(),
                    tag: "v27.001.003".into(),
                    url: "fossbooks.exe".into(),
                    sha256: sha256_file(&desk_bin).unwrap(),
                    thumbprint: String::new(),
                    size: 19,
                    notes: "Desktop client".into(),
                },
                ComponentAsset {
                    id: "fossbooks-db".into(),
                    display_name: "FOSSBooks DB Server".into(),
                    exe_name: "fossbooks-db.exe".into(),
                    version: "27.001.003".into(),
                    tag: "v27.001.003".into(),
                    url: "fossbooks-db.exe".into(),
                    sha256: sha256_file(&db_bin).unwrap(),
                    thumbprint: String::new(),
                    size: 14,
                    notes: "DB server".into(),
                },
            ],
        };
        let feed_path = feed_dir.join("releases.json");
        fs::write(&feed_path, serde_json::to_string_pretty(&feed).unwrap()).unwrap();

        let loaded = fetch_feed(&feed_path.to_string_lossy()).unwrap();
        assert_eq!(loaded.components.len(), 2);
        assert_eq!(compare_versions("27.001.003", "27.001.002"), Ordering::Greater);

        for c in &loaded.components {
            let staged = download_and_verify_component(&feed_path.to_string_lossy(), c).unwrap();
            assert!(staged.exists());
            let target = install_dir.join(&c.exe_name);
            fs::copy(&staged, &target).unwrap();
            assert_eq!(sha256_file(&target).unwrap(), c.sha256);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn launcher_state_defaults_and_non_persistent_apply() {
        let parsed: LauncherInstalledState = serde_json::from_str(
            r#"{"install_dir":"C:\\FOSSBooks","feed_url":"","channel":"stable"}"#,
        )
        .unwrap();
        assert!(parsed.start_with_fossbooks);
        assert!(!parsed.start_with_windows);

        let dir = std::env::temp_dir().join(format!("fb_launch_nopersist_{}", uuid::Uuid::new_v4()));
        let feed_dir = dir.join("feed");
        let install_dir = dir.join("install");
        fs::create_dir_all(&feed_dir).unwrap();
        fs::create_dir_all(&install_dir).unwrap();

        let bin = feed_dir.join("fossbooks.exe");
        fs::write(&bin, b"nopersist-payload").unwrap();
        let comp = ComponentAsset {
            id: "fossbooks-desktop".into(),
            display_name: "FOSSBooks Desktop".into(),
            exe_name: "fossbooks.exe".into(),
            version: "27.001.099".into(),
            tag: "v27.001.099".into(),
            url: "fossbooks.exe".into(),
            sha256: sha256_file(&bin).unwrap(),
            thumbprint: String::new(),
            size: 17,
            notes: "test".into(),
        };

        let mut state = LauncherInstalledState {
            install_dir: install_dir.to_string_lossy().into_owned(),
            feed_url: feed_dir.join("releases.json").to_string_lossy().into_owned(),
            channel: "stable".into(),
            etag: String::new(),
            last_check: String::new(),
            start_with_fossbooks: true,
            start_with_windows: false,
            components: BTreeMap::new(),
        };
        apply_component_update_with_persist(&mut state, &comp, &bin, false).unwrap();
        assert_eq!(state.components["fossbooks-desktop"].version, "27.001.099");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upstream_update_preserves_rebranded_install_dir_and_branding_files() {
        let dir = std::env::temp_dir().join(format!("fb_rebrand_upd_{}", uuid::Uuid::new_v4()));
        let feed_dir = dir.join("feed");
        let install_dir = dir.join("ClientBooks");
        let brand_dir = install_dir.join("branding");
        let icons_dir = install_dir.join("icons");
        fs::create_dir_all(&feed_dir).unwrap();
        fs::create_dir_all(&brand_dir).unwrap();
        fs::create_dir_all(&icons_dir).unwrap();

        let brand_json = r#"{"company_name":"Client Co","app_display_name":"ClientBooks 27","brand_slug":"client","apply_ui_theme":true}"#;
        let logo_bytes = b"png-placeholder-bytes";
        let ico_bytes = b"ico-placeholder-bytes";
        fs::write(brand_dir.join("branding.json"), brand_json).unwrap();
        fs::write(brand_dir.join("logo.png"), logo_bytes).unwrap();
        fs::write(icons_dir.join("brand.ico"), ico_bytes).unwrap();
        fs::write(install_dir.join("fossbooks.exe"), b"old-binary").unwrap();

        let loaded_b = load_install_branding(&install_dir).expect("should find install branding");
        assert_eq!(loaded_b.effective_app_name(), "ClientBooks 27");

        let new_bin = feed_dir.join("fossbooks.exe");
        fs::write(&new_bin, b"new-upstream-v27.001.005-binary").unwrap();
        let comp = ComponentAsset {
            id: "fossbooks-desktop".into(),
            display_name: "FOSSBooks".into(),
            exe_name: "fossbooks.exe".into(),
            version: "27.001.005".into(),
            tag: "v27.001.005".into(),
            url: "fossbooks.exe".into(),
            sha256: sha256_file(&new_bin).unwrap(),
            thumbprint: String::new(),
            size: 31,
            notes: "upstream".into(),
        };
        let mut state = LauncherInstalledState {
            install_dir: install_dir.to_string_lossy().into_owned(),
            feed_url: feed_dir.join("releases.json").to_string_lossy().into_owned(),
            channel: "stable".into(),
            etag: String::new(),
            last_check: String::new(),
            start_with_fossbooks: true,
            start_with_windows: false,
            components: BTreeMap::new(),
        };
        apply_component_update_with_persist(&mut state, &comp, &new_bin, false).unwrap();

        assert_eq!(fs::read(install_dir.join("fossbooks.exe")).unwrap(), b"new-upstream-v27.001.005-binary");
        assert_eq!(fs::read_to_string(brand_dir.join("branding.json")).unwrap(), brand_json);
        assert_eq!(fs::read(brand_dir.join("logo.png")).unwrap(), logo_bytes);
        assert_eq!(fs::read(icons_dir.join("brand.ico")).unwrap(), ico_bytes);
        let _ = fs::remove_dir_all(&dir);
    }
}

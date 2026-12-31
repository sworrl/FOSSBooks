#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use fossbooks_core::FOSSBOOKS_VERSION;
use gantry::{CardConfig, CardKind, SuiteConfig};
use std::path::{Path, PathBuf};

const ICON_DESKTOP_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-logo-128.png");
const ICON_DB_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-db-128.png");
const ICON_LAUNCHER_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-file-128.png");
const ICON_SETUP_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-setup-128.png");
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-logo-64.png");

const PINNED_THUMBPRINT: &str = "1DD591FE302792619448B852E6D30BB4CAB30833";
const DEFAULT_FEED_URL: &str =
    "https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json";

fn fossbooks_local_root() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("FOSSBooks"))
        .unwrap_or_else(|_| std::env::temp_dir().join("fossbooks"))
}

fn load_install_branding(install_dir: &Path) -> Option<fossbooks_print::FormBranding> {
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

fn sync_launcher_install_dir(launcher_dir: &Path, install_dir: &Path, feed_url: &str) {
    let exe_args: Vec<String> = std::env::args().collect();
    if exe_args.iter().any(|a| a == "--install-dir" || a == "--self-test-update" || a == "--version" || a == "-V") {
        return;
    }
    if !install_dir.join("fossbooks.exe").exists() {
        return;
    }
    let state_path = launcher_dir.join("installed.json");
    let mut val = std::fs::read_to_string(&state_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let Some(obj) = val.as_object_mut() else {
        return;
    };
    let saved_dir = obj
        .get("install_dir")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let needs_dir = saved_dir.trim().is_empty() || !Path::new(saved_dir).join("fossbooks.exe").exists();
    let saved_feed = obj
        .get("feed_url")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let needs_feed = saved_feed.trim().is_empty();
    if !needs_dir && !needs_feed {
        return;
    }
    if needs_dir {
        obj.insert(
            "install_dir".into(),
            serde_json::Value::String(install_dir.to_string_lossy().into_owned()),
        );
    }
    if needs_feed {
        obj.insert("feed_url".into(), serde_json::Value::String(feed_url.to_string()));
    }
    if !obj.contains_key("channel") {
        obj.insert("channel".into(), serde_json::Value::String("stable".into()));
    }
    if !obj.contains_key("auto_check") {
        obj.insert("auto_check".into(), serde_json::Value::Bool(true));
    }
    if !obj.contains_key("autostart_server") {
        obj.insert("autostart_server".into(), serde_json::Value::Bool(false));
    }
    let _ = std::fs::create_dir_all(launcher_dir);
    if let Ok(pretty) = serde_json::to_string_pretty(&val) {
        let _ = std::fs::write(&state_path, pretty);
    }
}

fn build_config() -> SuiteConfig {
    let root = fossbooks_local_root();
    let launcher_dir = root.join("Launcher");
    let exe_sibling_dir = std::env::current_exe().ok().and_then(|p| {
        let dir = p.parent()?.to_path_buf();
        if dir.join("branding").join("branding.json").exists() || dir.join("fossbooks.exe").exists()
        {
            Some(dir)
        } else {
            None
        }
    });
    let install_dir = exe_sibling_dir
        .unwrap_or_else(|| PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Programs").join("FOSSBooks"));
    let feed_override = load_install_branding(&install_dir)
        .map(|b| b.upstream_feed_url)
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_FEED_URL.to_string());
    sync_launcher_install_dir(&launcher_dir, &install_dir, &feed_override);

    let setup_exe = format!("FOSSBooks-Setup-{FOSSBOOKS_VERSION}-x64.exe");

    SuiteConfig {
        suite_name: "FOSSBooks".into(),
        suite_tagline: "ACCOUNTING APP SUITE".into(),
        author_badge: "BY FALCON TECHNIX".into(),
        app_slug: "fossbooks".into(),
        default_install_dir_name: "FOSSBooks".into(),
        launcher_component_id: "fossbooks-launcher".into(),
        launcher_exe_name: "fossbooks-launcher.exe".into(),
        linux_launcher_exe_name: Some("fossbooks-launcher".into()),
        github_owner: "sworrl".into(),
        github_repo: "FOSSBooks".into(),
        pinned_thumbprint: PINNED_THUMBPRINT.into(),
        icon_path: None,
        app_version: FOSSBOOKS_VERSION.into(),
        version_bin_name: "fossbooks-launcher".into(),
        feed_url_override: Some(feed_override),
        data_dir_override: Some(launcher_dir),
        app_data_root_override: Some(root),
        window_title_override: Some("FOSSBooks Launcher".into()),
        startup_reg_override: Some("FOSSBooksLauncher".into()),
        app_icon_bytes: Some(APP_ICON_PNG.to_vec()),
        managed_server: None,
        cards: vec![
            CardConfig {
                id: "fossbooks-desktop".into(),
                prefix: "FOSS".into(),
                suffix: "Books".into(),
                accent: "#74d14c".into(),
                exe_name: Some("fossbooks.exe".into()),
                linux_exe_name: Some("fossbooks".into()),
                kind: CardKind::Executable,
                subtitle: "64-bit wholesale & manufacturing accounting".into(),
                description: "Double-entry ledger, order-to-cash, PDF/GDI printing, and team handoffs.".into(),
                action_label: Some("LAUNCH".into()),
                url: None,
                args: vec![],
                badge_text: None,
                icon_bytes: Some(ICON_DESKTOP_PNG.to_vec()),
            },
            CardConfig {
                id: "fossbooks-db".into(),
                prefix: "Ur\u{00f0}ar".into(),
                suffix: "brunnr".into(),
                accent: "#38bdf8".into(),
                exe_name: Some("fossbooks-db.exe".into()),
                linux_exe_name: Some("fossbooks-db".into()),
                kind: CardKind::Executable,
                subtitle: "Encrypted multi-user database server".into(),
                description: "Redb copy-on-write store, XChaCha20-Poly1305 AEAD, and SHA-512 audit chain.".into(),
                action_label: Some("LAUNCH".into()),
                url: None,
                args: vec![],
                badge_text: None,
                icon_bytes: Some(ICON_DB_PNG.to_vec()),
            },
            CardConfig {
                id: "fossbooks-launcher".into(),
                prefix: "FOSS".into(),
                suffix: "Launcher".into(),
                accent: "#f59e0b".into(),
                exe_name: Some("fossbooks-launcher.exe".into()),
                linux_exe_name: Some("fossbooks-launcher".into()),
                kind: CardKind::Launcher,
                subtitle: "System tray updater & suite companion".into(),
                description: "Tracks signed GitHub Releases, verifies SHA-256 + Authenticode, and launches apps.".into(),
                action_label: Some("SETTINGS".into()),
                url: None,
                args: vec![],
                badge_text: None,
                icon_bytes: Some(ICON_LAUNCHER_PNG.to_vec()),
            },
            CardConfig {
                id: "fossbooks-setup".into(),
                prefix: "FOSS".into(),
                suffix: "Setup".into(),
                accent: "#a78bfa".into(),
                exe_name: Some(setup_exe),
                linux_exe_name: None,
                kind: CardKind::Executable,
                subtitle: "Self-contained 64-bit Windows installer".into(),
                description: "Installs Desktop, Database Server, shortcuts, and file associations cleanly.".into(),
                action_label: Some("RUN SETUP".into()),
                url: None,
                args: vec![],
                badge_text: None,
                icon_bytes: Some(ICON_SETUP_PNG.to_vec()),
            },
        ],
    }
}

fn main() {
    std::process::exit(gantry::run_cli(build_config()));
}

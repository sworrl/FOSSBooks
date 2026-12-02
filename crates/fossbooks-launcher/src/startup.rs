use crate::feed::launcher_data_dir;
use chrono::Utc;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
const RUN_REG_PATH: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const RUN_VAL_NAME: &str = "FOSSBooksLauncher";

fn legacy_startup_shortcut() -> Option<PathBuf> {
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

/// Appends a diagnostic line to `%LOCALAPPDATA%\FOSSBooks\Launcher\launcher.log`.
pub fn append_launcher_log(line: &str) {
    let dir = launcher_data_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("launcher.log");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let ts = Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let _ = writeln!(file, "[{ts}] {line}");
    }
}

/// Returns whether Windows startup (`HKCU\...\Run\FOSSBooksLauncher` or legacy Startup shortcut) is active.
pub fn is_windows_startup_enabled() -> bool {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("reg");
        cmd.args(["query", RUN_REG_PATH, "/v", RUN_VAL_NAME]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                return true;
            }
        }
        legacy_startup_shortcut()
            .map(|p| p.exists())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = legacy_startup_shortcut();
        false
    }
}

/// Enables or disables starting FOSSBooks Launcher with Windows under HKCU Run.
pub fn set_windows_startup_enabled(
    enabled: bool,
    launcher_exe: Option<&Path>,
) -> Result<String, String> {
    if let Some(lnk) = legacy_startup_shortcut() {
        if lnk.exists() {
            let _ = fs::remove_file(&lnk);
        }
    }

    #[cfg(windows)]
    {
        if enabled {
            let resolved = launcher_exe
                .map(PathBuf::from)
                .or_else(|| std::env::current_exe().ok())
                .ok_or_else(|| "Unable to locate fossbooks-launcher.exe path".to_string())?;
            let value = format!("\"{}\" --tray", resolved.display());
            let mut cmd = Command::new("reg");
            cmd.args([
                "add",
                RUN_REG_PATH,
                "/v",
                RUN_VAL_NAME,
                "/t",
                "REG_SZ",
                "/d",
                &value,
                "/f",
            ]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            let out = cmd.output().map_err(|e| format!("reg add failed: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() {
                    format!("reg add exited with {}", out.status)
                } else {
                    err
                });
            }
            append_launcher_log(&format!("Windows startup enabled: {value}"));
            Ok(format!("Enabled Windows startup ({value})"))
        } else {
            let mut cmd = Command::new("reg");
            cmd.args(["delete", RUN_REG_PATH, "/v", RUN_VAL_NAME, "/f"]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.output();
            append_launcher_log("Windows startup disabled");
            Ok("Disabled Windows startup for FOSSBooks Launcher".into())
        }
    }

    #[cfg(not(windows))]
    {
        let _ = (enabled, launcher_exe);
        Ok("Windows startup toggle is Windows-only".into())
    }
}

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use egui::{Color32, ColorImage, CornerRadius, RichText, Stroke, TextureHandle, TextureOptions};
use flate2::read::GzDecoder;
use fossbooks_core::FOSSBOOKS_VERSION;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const PAYLOAD_FBPKG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.fbpkg"));
const BANNER_PNG: &[u8] = include_bytes!("../../../assets/branding/installer-banner.png");
const SETUP_ICON_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-setup-128.png");

const QB_GREEN: Color32 = Color32::from_rgb(78, 158, 25);
const QB_FORM_BG: Color32 = Color32::from_rgb(236, 233, 216);
const QB_WHITE: Color32 = Color32::from_rgb(255, 255, 255);
const QB_EDGE: Color32 = Color32::from_rgb(172, 168, 153);

#[derive(Clone)]
struct InstallOptions {
    install_dir: String,
    data_dir: String,
    install_desktop_client: bool,
    install_db_server: bool,
    seed_demo: bool,
    create_shortcuts: bool,
    register_windows: bool,
    start_launcher_with_windows: bool,
    all_users: bool,
    preserve_branding: bool,
    launch_after: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        let local_app = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\FOSSBooks".into());
        Self {
            install_dir: format!(r"{local_app}\Programs\FOSSBooks"),
            data_dir: format!(r"{local_app}\FOSSBooks\data"),
            install_desktop_client: true,
            install_db_server: true,
            seed_demo: true,
            create_shortcuts: true,
            register_windows: true,
            start_launcher_with_windows: false,
            all_users: false,
            preserve_branding: false,
            launch_after: true,
        }
    }
}

fn write_file_hot_swap(dest: &Path, bytes: &[u8]) -> Result<bool, String> {
    match fs::write(dest, bytes) {
        Ok(()) => Ok(false),
        Err(first_err) => {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup_name = format!(
                "{}.pre-{ts}",
                dest.file_name().and_then(|s| s.to_str()).unwrap_or("bin")
            );
            let bak = dest.with_file_name(backup_name);
            if dest.exists() && fs::rename(dest, &bak).is_ok() {
                if let Err(e) = fs::write(dest, bytes) {
                    let _ = fs::rename(&bak, dest);
                    return Err(format!("write {} after rename-aside (rolled back): {e}", dest.display()));
                }
                return Ok(true);
            }
            Err(format!("write {}: {first_err}", dest.display()))
        }
    }
}

fn unpack_payload(blob: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut gz = GzDecoder::new(blob);
    let mut raw = Vec::new();
    gz.read_to_end(&mut raw).map_err(|e| format!("gunzip payload: {e}"))?;

    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < raw.len() {
        if pos + 4 > raw.len() {
            return Err("truncated payload name length".into());
        }
        let name_len = u32::from_le_bytes(raw[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        if pos + name_len + 8 > raw.len() {
            return Err("truncated payload entry header".into());
        }
        let name = String::from_utf8(raw[pos..pos + name_len].to_vec())
            .map_err(|e| format!("invalid utf8 filename: {e}"))?;
        pos += name_len;
        let data_len = u64::from_le_bytes(raw[pos..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        if pos + data_len > raw.len() {
            return Err(format!("truncated payload bytes for {name}"));
        }
        out.push((name, raw[pos..pos + data_len].to_vec()));
        pos += data_len;
    }
    Ok(out)
}

fn install_fossbooks(opts: &InstallOptions) -> Result<Vec<String>, String> {
    let mut logs = Vec::new();
    let entries = unpack_payload(PAYLOAD_FBPKG)?;
    if entries.is_empty() {
        return Err("installer payload is empty (build with scripts/package-windows.ps1)".into());
    }

    let install_root = PathBuf::from(opts.install_dir.trim());
    let data_root = PathBuf::from(opts.data_dir.trim());
    fs::create_dir_all(&install_root).map_err(|e| format!("create install dir: {e}"))?;
    fs::create_dir_all(&data_root).map_err(|e| format!("create data dir: {e}"))?;
    logs.push(format!("Install directory: {}", install_root.display()));

    for (rel, bytes) in entries {
        if rel == "fossbooks.exe" && !opts.install_desktop_client {
            continue;
        }
        if rel == "fossbooks-db.exe" && !opts.install_db_server {
            continue;
        }
        let clean_rel = rel.trim_start_matches(['/', '\\']).replace('\\', "/");
        let dest = install_root.join(&clean_rel);
        if opts.preserve_branding && clean_rel.starts_with("branding/") && dest.exists() {
            logs.push(format!("Preserved existing {clean_rel}"));
            continue;
        }
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p).map_err(|e| format!("mkdir {}: {e}", p.display()))?;
        }
        let swapped = write_file_hot_swap(&dest, &bytes)?;
        if swapped {
            logs.push(format!("Hot-swapped {clean_rel} ({} bytes; previous kept as .pre-*)", bytes.len()));
        } else {
            logs.push(format!("Installed {clean_rel} ({} bytes)", bytes.len()));
        }
    }

    let db_exe = install_root.join("fossbooks-db.exe");
    let app_exe = install_root.join("fossbooks.exe");
    let launcher_exe = install_root.join("fossbooks-launcher.exe");

    if opts.seed_demo && db_exe.exists() {
        let out = Command::new(&db_exe)
            .args([
                "--data-dir",
                &data_root.to_string_lossy(),
                "--seed-demo",
                "--verify-chain",
            ])
            .output()
            .map_err(|e| format!("run fossbooks-db seed: {e}"))?;
        if !out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "Urðarbrunnr v2 init failed (exit {:?}): {}{}",
                out.status.code(),
                stderr.trim(),
                if stderr.trim().is_empty() { stdout.trim() } else { "" }
            ));
        }
        logs.push(format!(
            "Initialized & verified Urðarbrunnr v2 company store in {}",
            data_root.display()
        ));
    }

    let uninstall_script = install_root.join("uninstall.ps1");
    let data_dir_escaped = data_root.to_string_lossy().replace('\'', "''");
    let uninstall_ps = if opts.all_users {
        format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
$curSid = [System.Diagnostics.Process]::GetCurrentProcess().SessionId
Get-Process fossbooks,fossbooks-db,fossbooks-launcher -ErrorAction SilentlyContinue | Where-Object {{ $_.SessionId -eq $curSid }} | Stop-Process -Force
$pubDesk = [Environment]::GetFolderPath('CommonDesktopDirectory')
$pubProg = [Environment]::GetFolderPath('CommonPrograms')
Remove-Item (Join-Path $pubDesk 'FOSSBooks.lnk') -Force
Remove-Item (Join-Path $pubProg 'FOSSBooks') -Recurse -Force
Remove-ItemProperty -Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'FOSSBooksLauncher' -ErrorAction SilentlyContinue
Remove-Item 'HKLM:\Software\Classes\.fbw' -Recurse -Force
Remove-Item 'HKLM:\Software\Classes\FOSSBooks.CompanyFile' -Recurse -Force
Remove-Item 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FOSSBooks' -Recurse -Force
Write-Host 'FOSSBooks removed (All Users). Data preserved at: {data_dir_escaped}'
"#
        )
    } else {
        format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
$curSid = [System.Diagnostics.Process]::GetCurrentProcess().SessionId
Get-Process fossbooks,fossbooks-db,fossbooks-launcher -ErrorAction SilentlyContinue | Where-Object {{ $_.SessionId -eq $curSid }} | Stop-Process -Force
Remove-Item "$env:USERPROFILE\Desktop\FOSSBooks.lnk" -Force
Remove-Item "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\FOSSBooks" -Recurse -Force
Remove-Item "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup\FOSSBooks Launcher.lnk" -Force
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'FOSSBooksLauncher' -ErrorAction SilentlyContinue
Remove-Item 'HKCU:\Software\Classes\.fbw' -Recurse -Force
Remove-Item 'HKCU:\Software\Classes\FOSSBooks.CompanyFile' -Recurse -Force
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FOSSBooks' -Recurse -Force
Write-Host 'FOSSBooks removed. Data preserved at: {data_dir_escaped}'
"#
        )
    };
    let _ = fs::write(&uninstall_script, uninstall_ps);

    #[cfg(windows)]
    if opts.register_windows {
        register_windows_keys(&install_root, &app_exe, &uninstall_script, opts.all_users)?;
        logs.push(format!(
            "Registered .fbw file association and Windows Uninstall entry ({})",
            if opts.all_users { "HKLM / All Users" } else { "HKCU" }
        ));
    }

    #[cfg(windows)]
    if opts.create_shortcuts {
        create_shortcuts(
            &install_root,
            &data_root,
            opts.all_users,
            opts.install_desktop_client,
            opts.install_db_server,
        )?;
        logs.push(format!(
            "Created Desktop and Start Menu shortcuts ({})",
            if opts.all_users { "All Users" } else { "Current User" }
        ));
    }

    #[cfg(windows)]
    {
        configure_windows_startup(&launcher_exe, opts.start_launcher_with_windows, opts.all_users)?;
        if opts.start_launcher_with_windows {
            logs.push(format!(
                "Enabled Windows startup for FOSSBooks Launcher ({} Run)",
                if opts.all_users { "HKLM" } else { "HKCU" }
            ));
        } else {
            logs.push("Windows startup for FOSSBooks Launcher left off (opt-in)".into());
        }
    }

    if opts.launch_after && app_exe.exists() {
        if launcher_exe.exists() {
            let _ = Command::new(&launcher_exe).arg("--tray").spawn();
        }
        let _ = Command::new(&app_exe).spawn();
        logs.push("Launched FOSSBooks & Tray Launcher".into());
    }

    Ok(logs)
}

#[cfg(windows)]
fn register_windows_keys(
    install_root: &Path,
    app_exe: &Path,
    uninstall_ps: &Path,
    all_users: bool,
) -> Result<(), String> {
    let hive = if all_users { "HKLM:" } else { "HKCU:" };
    let file_ico = install_root.join(r"icons\fossbooks-file.ico");
    let app_ico = install_root.join(r"icons\fossbooks.ico");
    let script = r#"
$ErrorActionPreference = 'Stop'
$h = $env:FB_HIVE
New-Item -Path "$h\Software\Classes\.fbw" -Force | Out-Null
Set-ItemProperty -Path "$h\Software\Classes\.fbw" -Name '(Default)' -Value 'FOSSBooks.CompanyFile'
New-Item -Path "$h\Software\Classes\FOSSBooks.CompanyFile" -Force | Out-Null
Set-ItemProperty -Path "$h\Software\Classes\FOSSBooks.CompanyFile" -Name '(Default)' -Value 'FOSSBooks Company File'
New-Item -Path "$h\Software\Classes\FOSSBooks.CompanyFile\DefaultIcon" -Force | Out-Null
Set-ItemProperty -Path "$h\Software\Classes\FOSSBooks.CompanyFile\DefaultIcon" -Name '(Default)' -Value "$($env:FB_FILE_ICO),0"
New-Item -Path "$h\Software\Classes\FOSSBooks.CompanyFile\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path "$h\Software\Classes\FOSSBooks.CompanyFile\shell\open\command" -Name '(Default)' -Value "`"$($env:FB_APP_EXE)`" `"%1`""

$un = "$h\Software\Microsoft\Windows\CurrentVersion\Uninstall\FOSSBooks"
New-Item -Path $un -Force | Out-Null
Set-ItemProperty -Path $un -Name 'DisplayName' -Value 'FOSSBooks 27'
Set-ItemProperty -Path $un -Name 'DisplayVersion' -Value $env:FB_VER
Set-ItemProperty -Path $un -Name 'Publisher' -Value 'Falcon Technix'
Set-ItemProperty -Path $un -Name 'DisplayIcon' -Value $env:FB_APP_ICO
Set-ItemProperty -Path $un -Name 'InstallLocation' -Value $env:FB_INSTALL_ROOT
Set-ItemProperty -Path $un -Name 'UninstallString' -Value "powershell.exe -ExecutionPolicy Bypass -File `"$($env:FB_UNINSTALL_PS)`""
Set-ItemProperty -Path $un -Name 'NoModify' -Value 1 -Type DWord
Set-ItemProperty -Path $un -Name 'NoRepair' -Value 1 -Type DWord
"#;
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("FB_HIVE", hive)
        .env("FB_VER", FOSSBOOKS_VERSION)
        .env("FB_FILE_ICO", file_ico.as_os_str())
        .env("FB_APP_EXE", app_exe.as_os_str())
        .env("FB_APP_ICO", app_ico.as_os_str())
        .env("FB_INSTALL_ROOT", install_root.as_os_str())
        .env("FB_UNINSTALL_PS", uninstall_ps.as_os_str())
        .output()
        .map_err(|e| format!("powershell reg: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn create_shortcuts(
    install_root: &Path,
    data_root: &Path,
    all_users: bool,
    install_desktop: bool,
    install_db: bool,
) -> Result<(), String> {
    let app_exe = install_root.join("fossbooks.exe");
    let db_exe = install_root.join("fossbooks-db.exe");
    let launcher_exe = install_root.join("fossbooks-launcher.exe");
    let app_ico = install_root.join(r"icons\fossbooks.ico");
    let db_ico = install_root.join(r"icons\fossbooks-db.ico");
    let desk_folder = if all_users { "CommonDesktopDirectory" } else { "Desktop" };
    let prog_folder = if all_users { "CommonPrograms" } else { "Programs" };
    let script = r#"
$ErrorActionPreference = 'Stop'
$ws = New-Object -ComObject WScript.Shell
$smDir = Join-Path ([Environment]::GetFolderPath($env:FB_PROG_FOLDER)) 'FOSSBooks'
New-Item -ItemType Directory -Force -Path $smDir | Out-Null

if ($env:FB_INC_APP -eq '1' -and (Test-Path -LiteralPath $env:FB_APP_EXE)) {
    $desk = Join-Path ([Environment]::GetFolderPath($env:FB_DESK_FOLDER)) 'FOSSBooks.lnk'
    $s1 = $ws.CreateShortcut($desk)
    $s1.TargetPath = $env:FB_APP_EXE
    $s1.WorkingDirectory = $env:FB_INSTALL_ROOT
    $s1.IconLocation = "$($env:FB_APP_ICO),0"
    $s1.Description = 'FOSSBooks 27 Accounting Suite'
    $s1.Save()

    $s2 = $ws.CreateShortcut((Join-Path $smDir 'FOSSBooks.lnk'))
    $s2.TargetPath = $env:FB_APP_EXE
    $s2.WorkingDirectory = $env:FB_INSTALL_ROOT
    $s2.IconLocation = "$($env:FB_APP_ICO),0"
    $s2.Save()
}

if ($env:FB_INC_DB -eq '1' -and (Test-Path -LiteralPath $env:FB_DB_EXE)) {
    $s3 = $ws.CreateShortcut((Join-Path $smDir 'FOSSBooks DB Server.lnk'))
    $s3.TargetPath = $env:FB_DB_EXE
    $s3.Arguments = "--data-dir `"$($env:FB_DATA_ROOT)`""
    $s3.WorkingDirectory = $env:FB_INSTALL_ROOT
    $s3.IconLocation = "$($env:FB_DB_ICO),0"
    $s3.Save()
}

if (Test-Path -LiteralPath $env:FB_LAUNCHER_EXE) {
    $s4 = $ws.CreateShortcut((Join-Path $smDir 'FOSSBooks Launcher.lnk'))
    $s4.TargetPath = $env:FB_LAUNCHER_EXE
    $s4.WorkingDirectory = $env:FB_INSTALL_ROOT
    $s4.IconLocation = "$($env:FB_APP_ICO),0"
    $s4.Save()
}
"#;
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("FB_DESK_FOLDER", desk_folder)
        .env("FB_PROG_FOLDER", prog_folder)
        .env("FB_INC_APP", if install_desktop { "1" } else { "0" })
        .env("FB_INC_DB", if install_db { "1" } else { "0" })
        .env("FB_APP_EXE", app_exe.as_os_str())
        .env("FB_DB_EXE", db_exe.as_os_str())
        .env("FB_LAUNCHER_EXE", launcher_exe.as_os_str())
        .env("FB_INSTALL_ROOT", install_root.as_os_str())
        .env("FB_DATA_ROOT", data_root.as_os_str())
        .env("FB_APP_ICO", app_ico.as_os_str())
        .env("FB_DB_ICO", db_ico.as_os_str())
        .output()
        .map_err(|e| format!("powershell shortcuts: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn configure_windows_startup(launcher_exe: &Path, enabled: bool, all_users: bool) -> Result<(), String> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let legacy = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
            .join("FOSSBooks Launcher.lnk");
        if legacy.exists() {
            let _ = fs::remove_file(&legacy);
        }
    }

    let run_key = if all_users {
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run"
    } else {
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run"
    };
    const RUN_VAL: &str = "FOSSBooksLauncher";
    if enabled && launcher_exe.exists() {
        let reg_val = format!("\"{}\" --tray", launcher_exe.display());
        let out = Command::new("reg")
            .args([
                "add",
                run_key,
                "/v",
                RUN_VAL,
                "/t",
                "REG_SZ",
                "/d",
                &reg_val,
                "/f",
            ])
            .output()
            .map_err(|e| format!("reg add: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
    } else {
        let _ = Command::new("reg")
            .args(["delete", run_key, "/v", RUN_VAL, "/f"])
            .output();
    }
    Ok(())
}

struct SetupWizardApp {
    opts: InstallOptions,
    banner: Option<TextureHandle>,
    logs: Vec<String>,
    error: Option<String>,
    done: bool,
}

impl SetupWizardApp {
    fn with_options(opts: InstallOptions) -> Self {
        Self {
            opts,
            banner: None,
            logs: vec![format!("Ready to install FOSSBooks {FOSSBOOKS_VERSION} (64-bit).")],
            error: None,
            done: false,
        }
    }
}

impl eframe::App for SetupWizardApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.banner.is_none() {
            if let Ok(img) = image::load_from_memory(BANNER_PNG) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
                self.banner = Some(ctx.load_texture("setup-banner", ci, TextureOptions::LINEAR));
            }
        }

        egui::SidePanel::left("setup_banner")
            .resizable(false)
            .exact_width(210.0)
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                if let Some(tex) = &self.banner {
                    ui.painter().image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(36, 48, 66));
                }
                ui.painter().text(
                    egui::pos2(rect.min.x + 16.0, rect.min.y + 24.0),
                    egui::Align2::LEFT_TOP,
                    "FOSSBooks 27",
                    egui::FontId::proportional(20.0),
                    Color32::WHITE,
                );
                ui.painter().text(
                    egui::pos2(rect.min.x + 16.0, rect.min.y + 52.0),
                    egui::Align2::LEFT_TOP,
                    "Manufacturing & Wholesale\nFalcon Technix",
                    egui::FontId::proportional(12.0),
                    Color32::from_rgb(205, 220, 235),
                );
                ui.painter().text(
                    egui::pos2(rect.min.x + 16.0, rect.max.y - 26.0),
                    egui::Align2::LEFT_BOTTOM,
                    "64-bit Rust | Urðarbrunnr v2",
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(185, 215, 175),
                );
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(QB_FORM_BG).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                ui.heading("FOSSBooks\u{2122} 27 Setup");
                ui.label("Install the 64-bit desktop suite, Ur\u{00f0}arbrunnr\u{2122} v2 server, and Gantry\u{2122} tray updater.");
                ui.separator();

                ui.add_enabled_ui(!self.done, |ui| {
                    ui.label("Install Folder:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.opts.install_dir).desired_width(310.0));
                        if ui.button("User Local").clicked() {
                            let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\FOSSBooks".into());
                            self.opts.install_dir = format!(r"{local}\Programs\FOSSBooks");
                        }
                        if ui.button("Program Files").clicked() {
                            self.opts.install_dir = r"C:\Program Files\FOSSBooks".into();
                        }
                    });
                    ui.add_space(4.0);
                    ui.label("Company Data Directory:");
                    ui.add(egui::TextEdit::singleline(&mut self.opts.data_dir).desired_width(390.0));

                    ui.add_space(8.0);
                    ui.strong("Components & Options:");
                    ui.checkbox(&mut self.opts.install_desktop_client, "FOSSBooks\u{2122} Desktop Client (fossbooks.exe)");
                    ui.checkbox(&mut self.opts.install_db_server, "Ur\u{00f0}arbrunnr\u{2122} Database Server (fossbooks-db.exe)");
                    ui.checkbox(&mut self.opts.seed_demo, "Initialize & verify Ur\u{00f0}arbrunnr\u{2122} v2 sample company");
                    ui.checkbox(&mut self.opts.create_shortcuts, "Create Desktop and Start Menu shortcuts");
                    ui.checkbox(&mut self.opts.register_windows, "Register .fbw vault file association (Current User)");
                    ui.checkbox(&mut self.opts.start_launcher_with_windows, "Start Gantry\u{2122} Launcher with Windows (system tray updater)");
                    ui.checkbox(&mut self.opts.launch_after, "Launch FOSSBooks\u{2122} after setup finishes");
                });

                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(QB_WHITE)
                    .stroke(Stroke::new(1.0_f32, QB_EDGE))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height(100.0);
                        egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                            for line in &self.logs {
                                ui.label(RichText::new(line).small());
                            }
                            if let Some(err) = &self.error {
                                ui.label(RichText::new(err).small().color(Color32::from_rgb(180, 25, 25)));
                            }
                        });
                    });

                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.done {
                        if ui
                            .add(egui::Button::new(RichText::new("Finish").color(QB_WHITE)).fill(QB_GREEN))
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    } else {
                        if ui.button("Cancel").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui
                            .add(egui::Button::new(RichText::new("Install").color(QB_WHITE)).fill(QB_GREEN))
                            .clicked()
                        {
                            self.error = None;
                            match install_fossbooks(&self.opts) {
                                Ok(new_logs) => {
                                    self.logs.extend(new_logs);
                                    self.done = true;
                                }
                                Err(e) => {
                                    self.error = Some(e);
                                }
                            }
                        }
                    }
                });
            });
    }
}

fn load_setup_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(SETUP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fossbooks-setup {FOSSBOOKS_VERSION}");
        return Ok(());
    }
    let mut silent = false;
    let mut opts = InstallOptions::default();
    let mut custom_dir = false;
    let mut custom_data = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--silent" => {
                silent = true;
                i += 1;
            }
            "--all-users" => {
                opts.all_users = true;
                if !custom_dir {
                    opts.install_dir = r"C:\Program Files\FOSSBooks".into();
                }
                if !custom_data {
                    opts.data_dir = r"C:\ProgramData\FOSSBooks\data".into();
                }
                i += 1;
            }
            "--preserve-branding" => {
                opts.preserve_branding = true;
                i += 1;
            }
            "--dir" if i + 1 < args.len() => {
                opts.install_dir = args[i + 1].clone();
                custom_dir = true;
                i += 2;
            }
            "--data-dir" if i + 1 < args.len() => {
                opts.data_dir = args[i + 1].clone();
                custom_data = true;
                i += 2;
            }
            "--no-shortcuts" => {
                opts.create_shortcuts = false;
                i += 1;
            }
            "--no-reg" => {
                opts.register_windows = false;
                i += 1;
            }
            "--start-with-windows" => {
                opts.start_launcher_with_windows = true;
                i += 1;
            }
            "--no-startup" => {
                opts.start_launcher_with_windows = false;
                i += 1;
            }
            "--no-seed" => {
                opts.seed_demo = false;
                i += 1;
            }
            "--no-launch" => {
                opts.launch_after = false;
                i += 1;
            }
            _ => i += 1,
        }
    }

    if silent {
        match install_fossbooks(&opts) {
            Ok(logs) => {
                for l in logs {
                    println!("{l}");
                }
                return Ok(());
            }
            Err(e) => {
                eprintln!("Setup failed: {e}");
                std::process::exit(1);
            }
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("FOSSBooks {FOSSBOOKS_VERSION} Setup"))
        .with_inner_size([680.0, 485.0])
        .with_resizable(false);
    if let Some(ico) = load_setup_icon() {
        viewport = viewport.with_icon(ico);
    }

    let native_opts = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "FOSSBooks Setup",
        native_opts,
        Box::new(move |_cc| Ok(Box::new(SetupWizardApp::with_options(opts)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn payload_unpack_roundtrip() {
        let mut raw = Vec::new();
        for (name, body) in [("fossbooks.exe", b"MZtest".as_slice()), ("icons/app.ico", b"ICO".as_slice())] {
            let nb = name.as_bytes();
            raw.extend_from_slice(&(nb.len() as u32).to_le_bytes());
            raw.extend_from_slice(nb);
            raw.extend_from_slice(&(body.len() as u64).to_le_bytes());
            raw.extend_from_slice(body);
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&raw).unwrap();
        let pkg = gz.finish().unwrap();

        let unpacked = unpack_payload(&pkg).unwrap();
        assert_eq!(unpacked.len(), 2);
        assert_eq!(unpacked[0].0, "fossbooks.exe");
        assert_eq!(unpacked[0].1, b"MZtest");
        assert_eq!(unpacked[1].0, "icons/app.ico");
    }
}

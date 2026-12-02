use fossbooks_core::FOSSBOOKS_VERSION;
use fossbooks_print::{encode_multi_ico, FormBranding, DEFAULT_UPSTREAM_FEED_URL};
use image::ImageEncoder;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct PackageRequest {
    pub branding: FormBranding,
    pub source_dir: PathBuf,
    pub out_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct PackageResult {
    pub package_dir: PathBuf,
    pub installer_script: PathBuf,
    pub zip_path: Option<PathBuf>,
    pub icon_path: Option<PathBuf>,
    pub files_written: Vec<String>,
}

fn sanitize_folder_name(s: &str) -> String {
    let mut out = String::new();
    for ch in s.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == ' ' || ch == '-' || ch == '_' {
            out.push(ch);
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        "CustomBooks 27".into()
    } else {
        trimmed
    }
}

/// Packages a complete user-branded distribution alongside signed upstream binaries.
pub fn build_branded_distribution(req: &PackageRequest) -> Result<PackageResult, String> {
    let desk_src = req.source_dir.join("fossbooks.exe");
    if !desk_src.exists() {
        return Err(format!(
            "Source directory '{}' must contain fossbooks.exe",
            req.source_dir.display()
        ));
    }

    let slug = req.branding.effective_slug();
    let app_name = sanitize_folder_name(req.branding.effective_app_name());
    let pkg_dir = req.out_dir.join(format!("{slug}-branded"));
    let brand_dir = pkg_dir.join("branding");
    let icons_dir = pkg_dir.join("icons");
    fs::create_dir_all(&brand_dir).map_err(|e| format!("mkdir {}: {e}", brand_dir.display()))?;

    let mut files_written = Vec::new();
    for bin_name in [
        "fossbooks.exe",
        "fossbooks-db.exe",
        "fossbooks-launcher.exe",
        "fossbooks-brand-studio.exe",
    ] {
        let src = req.source_dir.join(bin_name);
        if src.exists() {
            let dst = pkg_dir.join(bin_name);
            fs::copy(&src, &dst).map_err(|e| format!("copy {bin_name}: {e}"))?;
            files_written.push(bin_name.to_string());
        }
    }

    let mut packaged_branding = req.branding.clone();
    if let Some(logo) = &packaged_branding.logo_image {
        let logo_dst = brand_dir.join("logo.png");
        let mut png_bytes = Vec::new();
        let enc = image::codecs::png::PngEncoder::new(&mut png_bytes);
        enc.write_image(
            &logo.rgba,
            logo.width_px,
            logo.height_px,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("encode logo.png: {e}"))?;
        fs::write(&logo_dst, &png_bytes).map_err(|e| format!("write logo.png: {e}"))?;
        packaged_branding.logo_path = "logo.png".into();
        files_written.push("branding/logo.png".into());
    } else if !packaged_branding.logo_path.trim().is_empty() {
        let raw_p = PathBuf::from(packaged_branding.logo_path.trim());
        let resolved = if raw_p.is_absolute() {
            raw_p
        } else {
            req.source_dir.join(&raw_p)
        };
        if resolved.exists() {
            let ext = resolved
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| !e.is_empty())
                .unwrap_or("png");
            let leaf = format!("logo.{ext}");
            fs::copy(&resolved, brand_dir.join(&leaf)).map_err(|e| format!("copy {leaf}: {e}"))?;
            packaged_branding.logo_path = leaf.clone();
            files_written.push(format!("branding/{leaf}"));
        }
    }

    if packaged_branding.upstream_feed_url.trim().is_empty() {
        packaged_branding.upstream_feed_url = DEFAULT_UPSTREAM_FEED_URL.into();
    }
    let json_pretty = serde_json::to_string_pretty(&packaged_branding)
        .map_err(|e| format!("serialize branding.json: {e}"))?;
    fs::write(brand_dir.join("branding.json"), json_pretty)
        .map_err(|e| format!("write branding.json: {e}"))?;
    files_written.push("branding/branding.json".into());

    let mut icon_path = None;
    if let Some(logo) = &packaged_branding.logo_image {
        fs::create_dir_all(&icons_dir).map_err(|e| format!("mkdir icons: {e}"))?;
        let ico_bytes = encode_multi_ico(logo)?;
        let ico_file = icons_dir.join("brand.ico");
        fs::write(&ico_file, ico_bytes).map_err(|e| format!("write brand.ico: {e}"))?;
        files_written.push("icons/brand.ico".into());
        icon_path = Some(ico_file);
    }

    let feed_url = packaged_branding.upstream_feed_url.trim().replace('\'', "''");
    let app_escaped = app_name.replace('\'', "''");
    let install_ps1_name = format!("Install-{slug}.ps1");
    let install_ps1 = pkg_dir.join(&install_ps1_name);
    let ps_body = format!(
        r#"param(
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\{app_escaped}",
    [switch]$CreateDesktopShortcut = $true,
    [switch]$LaunchAfter
)

$ErrorActionPreference = "Stop"
$Source = $PSScriptRoot
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
New-Item -ItemType Directory -Force -Path "$InstallDir\branding" | Out-Null

foreach ($bin in @("fossbooks.exe", "fossbooks-db.exe", "fossbooks-launcher.exe", "fossbooks-brand-studio.exe")) {{
    $srcBin = Join-Path $Source $bin
    if (Test-Path $srcBin) {{
        Copy-Item $srcBin (Join-Path $InstallDir $bin) -Force
    }}
}}
Copy-Item (Join-Path $Source "branding\*") (Join-Path $InstallDir "branding") -Force
if (Test-Path (Join-Path $Source "icons")) {{
    New-Item -ItemType Directory -Force -Path "$InstallDir\icons" | Out-Null
    Copy-Item (Join-Path $Source "icons\*") (Join-Path $InstallDir "icons") -Force
}}

# Register rebranded directory with upstream Launcher so updates upgrade in place without touching branding\
$launcherDir = "$env:LOCALAPPDATA\FOSSBooks\Launcher"
New-Item -ItemType Directory -Force -Path $launcherDir | Out-Null
$installedJson = Join-Path $launcherDir "installed.json"
$state = if (Test-Path $installedJson) {{
    try {{ Get-Content $installedJson -Raw | ConvertFrom-Json }} catch {{ [pscustomobject]@{{}} }}
}} else {{
    [pscustomobject]@{{}}
}}
$state | Add-Member -NotePropertyName install_dir -NotePropertyValue $InstallDir -Force
$state | Add-Member -NotePropertyName feed_url -NotePropertyValue '{feed_url}' -Force
if (-not $state.PSObject.Properties['channel']) {{ $state | Add-Member -NotePropertyName channel -NotePropertyValue 'stable' -Force }}
if (-not $state.PSObject.Properties['start_with_fossbooks']) {{ $state | Add-Member -NotePropertyName start_with_fossbooks -NotePropertyValue $true -Force }}
[System.IO.File]::WriteAllText($installedJson, ($state | ConvertTo-Json -Depth 5), (New-Object System.Text.UTF8Encoding($false)))

$iconLoc = if (Test-Path "$InstallDir\icons\brand.ico") {{ "$InstallDir\icons\brand.ico" }} else {{ "$InstallDir\fossbooks.exe,0" }}
$ws = New-Object -ComObject WScript.Shell
$menuDir = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\{app_escaped}"
New-Item -ItemType Directory -Force -Path $menuDir | Out-Null
$sc = $ws.CreateShortcut("$menuDir\{app_escaped}.lnk")
$sc.TargetPath = "$InstallDir\fossbooks.exe"
$sc.WorkingDirectory = $InstallDir
$sc.IconLocation = $iconLoc
$sc.Save()

if ($CreateDesktopShortcut) {{
    $dsc = $ws.CreateShortcut("$env:USERPROFILE\Desktop\{app_escaped}.lnk")
    $dsc.TargetPath = "$InstallDir\fossbooks.exe"
    $dsc.WorkingDirectory = $InstallDir
    $dsc.IconLocation = $iconLoc
    $dsc.Save()
}}

Write-Host "Installed {app_escaped} to $InstallDir (upstream feed: {feed_url})"
if ($LaunchAfter) {{
    Start-Process "$InstallDir\fossbooks.exe"
}}
"#
    );
    fs::write(&install_ps1, ps_body).map_err(|e| format!("write {install_ps1_name}: {e}"))?;
    files_written.push(install_ps1_name);

    let readme_txt = pkg_dir.join("README-BRANDED.txt");
    let readme_body = format!(
        "{app_name} (Built on FOSSBooks {FOSSBOOKS_VERSION})\r\n\
         Brand Slug: {slug}\r\n\
         Upstream Feed: {}\r\n\r\n\
         Quick Install:\r\n\
         Run Install-{slug}.ps1 in PowerShell to install into %LOCALAPPDATA%\\Programs\\{app_name}.\r\n\
         Upstream updates pulled by fossbooks-launcher.exe will update only *.exe binaries and preserve branding\\ and icons\\.\r\n",
        packaged_branding.upstream_feed_url
    );
    fs::write(&readme_txt, readme_body).map_err(|e| format!("write README-BRANDED.txt: {e}"))?;
    files_written.push("README-BRANDED.txt".into());

    let zip_name = format!("{slug}-{FOSSBOOKS_VERSION}-Branded.zip");
    let zip_path = req.out_dir.join(&zip_name);
    if zip_path.exists() {
        let _ = fs::remove_file(&zip_path);
    }

    let archive_ok = create_zip_archive(&req.out_dir, &format!("{slug}-branded"), &zip_path);
    Ok(PackageResult {
        package_dir: pkg_dir,
        installer_script: install_ps1,
        zip_path: if archive_ok && zip_path.exists() {
            Some(zip_path)
        } else {
            None
        },
        icon_path,
        files_written,
    })
}

fn create_zip_archive(parent_dir: &Path, folder_name: &str, dest_zip: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut tar_cmd = Command::new("tar.exe");
        tar_cmd
            .args([
                "-a",
                "-c",
                "-f",
                &dest_zip.to_string_lossy(),
                "-C",
                &parent_dir.to_string_lossy(),
                folder_name,
            ])
            .creation_flags(CREATE_NO_WINDOW);
        if tar_cmd.status().map(|s| s.success()).unwrap_or(false) {
            return true;
        }
        let ps = format!(
            "Compress-Archive -Path '{}' -DestinationPath '{}' -Force",
            parent_dir.join(folder_name).display(),
            dest_zip.display()
        );
        let mut ps_cmd = Command::new("powershell");
        ps_cmd
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW);
        return ps_cmd.status().map(|s| s.success()).unwrap_or(false);
    }
    #[cfg(not(windows))]
    {
        Command::new("zip")
            .args(["-rq", &dest_zip.to_string_lossy(), folder_name])
            .current_dir(parent_dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fossbooks_print::{extract_palette_from_logo, LogoImage};

    #[test]
    fn packager_builds_branded_dir_installer_and_zip_preserving_branding() {
        let root = std::env::temp_dir().join(format!("fb_sdk_pkg_{}", uuid::Uuid::new_v4()));
        let src = root.join("src_bins");
        let out = root.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("fossbooks.exe"), b"stub-app").unwrap();
        fs::write(src.join("fossbooks-db.exe"), b"stub-db").unwrap();
        fs::write(src.join("fossbooks-launcher.exe"), b"stub-launcher").unwrap();

        let rgba = [28u8, 124u8, 72u8, 255u8].repeat(16 * 16);
        let logo = LogoImage::from_rgba(16, 16, rgba).unwrap();
        let pal = extract_palette_from_logo(&logo);

        let mut branding = FormBranding::default_for_company("Demo Distributing Co");
        branding.app_display_name = "DemoBooks 27".into();
        branding.brand_slug = "demobooks".into();
        branding.apply_ui_theme = true;
        branding.apply_sampled_palette(pal);
        branding.logo_image = Some(logo);

        let res = build_branded_distribution(&PackageRequest {
            branding,
            source_dir: src,
            out_dir: out.clone(),
        })
        .unwrap();

        assert!(res.package_dir.join("fossbooks.exe").exists());
        assert!(res.package_dir.join("branding").join("branding.json").exists());
        assert!(res.package_dir.join("branding").join("logo.png").exists());
        assert!(res.icon_path.as_ref().map(|p| p.exists()).unwrap_or(false));
        assert!(res.installer_script.exists());
        let ps = fs::read_to_string(&res.installer_script).unwrap();
        assert!(ps.contains("DemoBooks 27"));
        assert!(ps.contains("install_dir"));
        assert!(res.zip_path.as_ref().map(|p| p.exists()).unwrap_or(false));

        let _ = fs::remove_dir_all(&root);
    }
}

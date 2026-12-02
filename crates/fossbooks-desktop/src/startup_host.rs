use chrono::Utc;
use fossbooks_core::{
    CompanyFileKind, CompanyOpenResult, QbwHeaderProbe, RecentCompanyEntry, UserSessionIdentity,
};
use fossbooks_ui::views::company_startup::infer_company_label;
use fossbooks_ui::StartupHandle;
use fossbooks_urd::{
    current_user_identity, load_current_user_recent_companies, probe_qbw_file,
    remove_current_user_recent_company, save_current_user_recent_company, seal_user_password,
    unseal_user_password,
};
use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Default)]
pub struct NativeStartupHandle;

impl StartupHandle for NativeStartupHandle {
    fn session_identity(&self) -> UserSessionIdentity {
        current_user_identity()
    }

    fn list_recent(&self) -> Vec<RecentCompanyEntry> {
        load_current_user_recent_companies()
    }

    fn probe_file(&self, path: &str) -> Result<QbwHeaderProbe, String> {
        probe_qbw_file(Path::new(path.trim()))
    }

    fn open_and_authenticate(
        &self,
        file_path: &str,
        kind: CompanyFileKind,
        username: &str,
        password: &str,
        remember_login: bool,
        multi_user: bool,
    ) -> Result<CompanyOpenResult, String> {
        let user = username.trim();
        if user.is_empty() {
            return Err("Enter your company User Name before signing in.".into());
        }
        let path_trimmed = file_path.trim();
        if path_trimmed.is_empty() {
            return Err("Select a company file first.".into());
        }

        let (qbw_probe, edition) = match kind {
            CompanyFileKind::QuickBooksQbw => {
                let probe = probe_qbw_file(Path::new(path_trimmed))?;
                let ver = probe.format_version.clone();
                (Some(probe), ver)
            }
            CompanyFileKind::UrdFbw => {
                if !Path::new(path_trimmed).exists() {
                    return Err(format!("Company file not found: {path_trimmed}"));
                }
                (None, "Urðarbrunnr v2 (.fbw)".to_string())
            }
            CompanyFileKind::LanServer => (None, "LAN / RDS Multi-User Server".to_string()),
            CompanyFileKind::StandaloneDemo => (None, "Sample Wholesale Company".to_string()),
        };

        let sealed_pw = if remember_login && !password.is_empty() {
            Some(seal_user_password(password)?)
        } else {
            None
        };

        let company_name = infer_company_label(path_trimmed, kind);
        let entry = RecentCompanyEntry {
            company_name: company_name.clone(),
            file_path: path_trimmed.to_string(),
            kind,
            edition,
            last_opened_at: Utc::now().format("%Y-%m-%d %H:%M").to_string(),
            multi_user_mode: multi_user,
            saved_username: Some(user.to_string()),
            save_login_enabled: remember_login,
            sealed_password_b64: sealed_pw,
        };
        let _ = save_current_user_recent_company(entry);

        let message = match &qbw_probe {
            Some(p) => format!(
                "Signed in as {} on read-only QBW probe ({}, page size {} B, entropy {:.2} bits/B)",
                user, p.format_version, p.page_size, p.page0_entropy_bits
            ),
            None => format!("Signed in to '{company_name}' as {user}"),
        };

        Ok(CompanyOpenResult {
            company_name,
            file_path: path_trimmed.to_string(),
            kind,
            signed_in_user: user.to_string(),
            multi_user_mode: multi_user,
            message,
            qbw_probe,
        })
    }

    fn remove_recent(&self, file_path: &str) -> Vec<RecentCompanyEntry> {
        remove_current_user_recent_company(file_path).unwrap_or_default()
    }

    fn unseal_saved_password(&self, sealed: &str) -> String {
        unseal_user_password(sealed).unwrap_or_default()
    }

    fn browse_company_file(&self) -> Option<String> {
        #[cfg(windows)]
        {
            let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Open Company File or Read-Only QuickBooks Copy'
$d.Filter = 'All Company Files (*.fbw;*.qbw;*.adr;*.iif;*.xml)|*.fbw;*.qbw;*.adr;*.iif;*.xml|Urðarbrunnr (*.fbw)|*.fbw|QuickBooks (*.qbw;*.adr)|*.qbw;*.adr|All Files (*.*)|*.*'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    Write-Output $d.FileName
}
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
}

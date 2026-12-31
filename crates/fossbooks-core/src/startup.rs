use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CompanyFileKind {
    #[default]
    UrdFbw,
    QuickBooksQbw,
    LanServer,
    StandaloneDemo,
}

impl CompanyFileKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::UrdFbw => "Ur\u{00f0}arbrunnr (.fbw)",
            Self::QuickBooksQbw => "Legacy Accounting (.qbw)",
            Self::LanServer => "Ur\u{00f0}arbrunnr Server (LAN/RDS)",
            Self::StandaloneDemo => "Sample Company (Demo)",
        }
    }

    pub const fn badge(self) -> &'static str {
        match self {
            Self::UrdFbw => "FBW",
            Self::QuickBooksQbw => "QBW",
            Self::LanServer => "LAN",
            Self::StandaloneDemo => "DEMO",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentCompanyEntry {
    pub company_name: String,
    pub file_path: String,
    pub kind: CompanyFileKind,
    pub edition: String,
    pub last_opened_at: String,
    pub multi_user_mode: bool,
    pub saved_username: Option<String>,
    pub save_login_enabled: bool,
    pub sealed_password_b64: Option<String>,
}

impl Default for RecentCompanyEntry {
    fn default() -> Self {
        Self {
            company_name: String::new(),
            file_path: String::new(),
            kind: CompanyFileKind::UrdFbw,
            edition: "FOSSBooks 27".into(),
            last_opened_at: String::new(),
            multi_user_mode: false,
            saved_username: None,
            save_login_enabled: false,
            sealed_password_b64: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserSessionIdentity {
    pub windows_user: String,
    pub domain: String,
    pub profile_dir: String,
    pub is_isolated_rds_profile: bool,
}

impl UserSessionIdentity {
    pub fn display_principal(&self) -> String {
        if self.domain.trim().is_empty() {
            self.windows_user.clone()
        } else {
            format!("{}\\{}", self.domain, self.windows_user)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QbwHeaderProbe {
    pub file_path: String,
    pub file_size_bytes: u64,
    pub is_sql_anywhere: bool,
    pub page_size: u32,
    pub format_version: String,
    pub page0_entropy_bits: f64,
    pub page_encryption_likely: bool,
    pub has_tlg: bool,
    pub tlg_size_bytes: u64,
    pub has_nd: bool,
    pub has_dsn: bool,
    pub nd_server_ip: String,
    pub nd_engine_name: String,
    pub nd_db_name: String,
    pub nd_server_port: String,
    pub nd_file_mode: String,
    pub connection_string_preview: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyOpenResult {
    pub company_name: String,
    pub file_path: String,
    pub kind: CompanyFileKind,
    pub signed_in_user: String,
    pub multi_user_mode: bool,
    pub message: String,
    pub qbw_probe: Option<QbwHeaderProbe>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyUserAccount {
    pub username: String,
    pub role: String,
    pub is_active: bool,
    pub has_password: bool,
    pub auth_origin: String,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyDataReport {
    pub ok: bool,
    pub store_kind: String,
    pub entities_checked: u64,
    pub journals_checked: u64,
    pub pages_or_entries_checked: u64,
    pub issues: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebuildDataReport {
    pub ok: bool,
    pub backup_path: String,
    pub projections_rebuilt: u64,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreReport {
    pub ok: bool,
    pub source_backup: String,
    pub target_path: String,
    pub entities_restored: u64,
    pub audit_entries: u64,
    pub summary: String,
}

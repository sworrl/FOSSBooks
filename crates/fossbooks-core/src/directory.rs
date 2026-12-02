use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum IdentitySource {
    QuickBooks,
    LocalActiveDirectory,
    AzureAdEntraId,
    Merged,
}

impl IdentitySource {
    pub fn badge(self) -> &'static str {
        match self {
            Self::QuickBooks => "QB",
            Self::LocalActiveDirectory => "Local AD",
            Self::AzureAdEntraId => "M365 / Entra",
            Self::Merged => "Merged",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryUser {
    pub id: String,
    pub display_name: String,
    pub sam_account: String,
    pub upn_email: String,
    pub qb_username: String,
    pub rep_initials: String,
    pub phone: String,
    pub department: String,
    pub title: String,
    pub workstation: String,
    pub sources: Vec<IdentitySource>,
    pub is_active: bool,
    pub is_sales_rep: bool,
    pub can_email_invoices: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EntraAuthMode {
    #[default]
    DelegatedOAuthPkce,
    AppClientSecretLegacy,
}

impl EntraAuthMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::DelegatedOAuthPkce => "Per-User OAuth 2.0 + PKCE (Recommended)",
            Self::AppClientSecretLegacy => "App Client Secret (Legacy Admin)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryConfig {
    pub ad_enabled: bool,
    pub ad_domain: String,
    pub ad_dc_host: String,
    pub ad_base_dn: String,
    pub entra_enabled: bool,
    pub entra_tenant_id: String,
    pub entra_client_id: String,
    pub entra_client_secret: String,
    pub o365_sender_upn: String,
    pub use_outlook_draft_fallback: bool,
    #[serde(default)]
    pub entra_auth_mode: EntraAuthMode,
    #[serde(default)]
    pub entra_signed_in_user: String,
    #[serde(default)]
    pub entra_refresh_token: String,
    #[serde(default = "default_entra_scopes")]
    pub entra_scopes: String,
    #[serde(default)]
    pub entra_allow_direct_send: bool,
}

fn default_entra_scopes() -> String {
    "openid profile email offline_access User.Read User.ReadBasic.All Mail.ReadWrite".into()
}

impl Default for DirectoryConfig {
    fn default() -> Self {
        Self {
            ad_enabled: true,
            ad_domain: "jb.local".into(),
            ad_dc_host: String::new(),
            ad_base_dn: "DC=jb,DC=local".into(),
            entra_enabled: false,
            entra_tenant_id: String::new(),
            entra_client_id: String::new(),
            entra_client_secret: String::new(),
            o365_sender_upn: String::new(),
            use_outlook_draft_fallback: true,
            entra_auth_mode: EntraAuthMode::DelegatedOAuthPkce,
            entra_signed_in_user: String::new(),
            entra_refresh_token: String::new(),
            entra_scopes: default_entra_scopes(),
            entra_allow_direct_send: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DirectorySyncStatus {
    pub last_sync_at: Option<DateTime<Utc>>,
    pub qb_count: usize,
    pub ad_count: usize,
    pub entra_count: usize,
    pub merged_count: usize,
    pub note: String,
}

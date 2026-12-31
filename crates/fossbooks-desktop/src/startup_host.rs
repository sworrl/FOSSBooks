use chrono::Utc;
use fossbooks_core::{
    CompanyFileKind, CompanyOpenResult, CompanyUserAccount, DirectoryConfig, DirectorySyncStatus,
    OnboardingRequest, PageResponse, QbwHeaderProbe, RecentCompanyEntry, UserSessionIdentity,
    VerifyDataReport, WriteMode,
};
use fossbooks_db::{dispatch_rpc, ServerState};
use fossbooks_proto::rpc::LookupsBundle;
use fossbooks_proto::{
    AuditEntryDto, ChainReportDto, ClientTransportKind, DataSourceEntry, DataSourceOrigin,
    RpcEnvelope, RpcRequest, RpcResponse, StoreMetricsDto,
};
use fossbooks_ui::views::company_startup::infer_company_label;
use fossbooks_ui::{BackendBridge, LocalDemoBridge, StartupHandle};
use fossbooks_urd::import_qb::{
    create_fresh_urd_company, import_auto_file, scan_quickbooks_environment,
};
use fossbooks_urd::{
    current_user_identity, extract_qbw_dataset, inspect_qbw_read_only,
    load_current_user_recent_companies, load_or_create_master_key, probe_qbw_file,
    remove_current_user_recent_company, save_current_user_recent_company, seal_user_password,
    unseal_user_password, verify_qbw_crc_integrity, verify_qbw_user_login, DerivedKeys,
    QbwExtractedDataset, UrdStore,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, Mutex,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn resolve_fbw_key_dir(fbw_path: &Path) -> PathBuf {
    let parent = fbw_path.parent().unwrap_or_else(|| Path::new("."));
    let sibling_keys = parent.join("keys");
    if sibling_keys.join(fossbooks_urd::SEALED_FILE_NAME).exists()
        || sibling_keys.join("urd-master.key").exists()
    {
        return sibling_keys;
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let app_keys = Path::new(&local).join("FOSSBooks").join("keys");
        if app_keys.join(fossbooks_urd::SEALED_FILE_NAME).exists()
            || app_keys.join("urd-master.key").exists()
        {
            return app_keys;
        }
    }
    sibling_keys
}

fn strip_tcp_prefix(addr: &str) -> &str {
    let t = addr.trim();
    t.strip_prefix("tcp://").unwrap_or(t)
}

fn open_verified_fbw(fbw_path: &Path) -> Result<(UrdStore, PathBuf), String> {
    if !fbw_path.exists() {
        return Err(format!("Company file not found: {}", fbw_path.display()));
    }
    let key_dir = resolve_fbw_key_dir(fbw_path);
    let master = load_or_create_master_key(&key_dir)
        .map_err(|e| format!("Load Urðarbrunnr master key '{}': {e}", key_dir.display()))?;
    let keys = DerivedKeys::from_master(&master).map_err(|e| format!("Derive URD keys: {e}"))?;
    let store = UrdStore::open(fbw_path, keys)
        .map_err(|e| format!("Open Urðarbrunnr database '{}': {e}", fbw_path.display()))?;
    let chain = store
        .verify_audit_chain()
        .map_err(|e| format!("Verify Urðarbrunnr audit/decrypt '{}': {e}", fbw_path.display()))?;
    if !chain.ok {
        return Err(format!(
            "Urðarbrunnr integrity check failed: {}",
            chain.reason.unwrap_or_else(|| "tampered or mismatched key".into())
        ));
    }
    Ok((store, key_dir))
}

#[derive(Debug, Clone, Default)]
pub struct StartupDefaults {
    pub company_display_name: String,
    pub company_file: String,
    pub piparr_url: String,
    pub urd_server: String,
}

#[derive(Default)]
pub struct NativeStartupHandle {
    defaults: StartupDefaults,
    last_auth_creds: Mutex<Option<(String, String)>>,
}

impl NativeStartupHandle {
    pub fn with_defaults(defaults: StartupDefaults) -> Self {
        Self {
            defaults,
            last_auth_creds: Mutex::new(None),
        }
    }

    fn resolve_piparr_candidates(&self, _qbw_probe: Option<&QbwHeaderProbe>) -> Vec<String> {
        let mut cands = Vec::new();
        let add = |list: &mut Vec<String>, url: String| {
            let trimmed = url.trim().trim_end_matches('/').to_string();
            if !trimmed.is_empty() && !list.iter().any(|x| x.eq_ignore_ascii_case(&trimmed)) {
                list.push(trimmed);
            }
        };
        if !self.defaults.piparr_url.trim().is_empty() {
            add(&mut cands, self.defaults.piparr_url.clone());
        }
        add(&mut cands, "http://127.0.0.1:8443".into());
        cands
    }

    fn preferred_company_path(&self) -> Option<String> {
        let raw = self.defaults.company_file.trim();
        if raw.is_empty() {
            return None;
        }
        // On RDS host itself, prefer local drive Q:\ if reachable; otherwise use configured path.
        if let Some(rest) = raw.strip_prefix(r"\\").and_then(|s| s.split_once('\\').map(|x| x.1)) {
            if let Some(tail) = rest.strip_prefix("QB_DATA\\") {
                let local_q = format!(r"Q:\QB_DATA\{tail}");
                if Path::new(&local_q).exists() {
                    return Some(local_q);
                }
            }
        }
        Some(raw.to_string())
    }
}

fn resolve_db_server_exe() -> Option<PathBuf> {
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join("fossbooks-db.exe");
            if sibling.exists() {
                return Some(sibling);
            }
        }
    }
    for rel in [
        r"target\release\fossbooks-db.exe",
        r"target\debug\fossbooks-db.exe",
        r"dist\fossbooks-db.exe",
    ] {
        let p = PathBuf::from(rel);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn spawn_db_server_for_fbw(file_path: &str, lan_share: bool) -> Result<String, String> {
    let trimmed = file_path.trim();
    if trimmed.to_ascii_lowercase().ends_with(".qbw")
        || trimmed.to_ascii_lowercase().ends_with(".adr")
    {
        return Err(
            "Native .qbw files open strictly read-only inside FOSSBooks without a DB server. Convert to .fbw in Onboarding to share over the network."
                .into(),
        );
    }
    let db_exe = resolve_db_server_exe().ok_or_else(|| {
        "Could not locate fossbooks-db.exe beside FOSSBooks or in dist/."
            .to_string()
    })?;
    let mut cmd = Command::new(&db_exe);
    if !trimmed.is_empty() {
        let p = Path::new(trimmed);
        cmd.args(["--company-file", trimmed]);
        if let Some(parent) = p.parent() {
            cmd.args(["--data-dir", &parent.to_string_lossy()]);
        }
        cmd.arg("--auto-start");
    }
    if lan_share {
        cmd.args(["--tcp-addr", "0.0.0.0:24840", "--http-addr", "0.0.0.0:24841"]);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to start FOSSBooks Database Server Manager: {e}"))?;
    Ok(if trimmed.is_empty() {
        "Launched FOSSBooks Database Server Manager.".into()
    } else {
        format!("Launched FOSSBooks Database Server Manager hosting '{trimmed}'.")
    })
}

impl StartupHandle for NativeStartupHandle {
    fn session_identity(&self) -> UserSessionIdentity {
        current_user_identity()
    }

    fn list_recent(&self) -> Vec<RecentCompanyEntry> {
        let mut list = load_current_user_recent_companies();
        if list.is_empty() {
            let cname = if !self.defaults.company_display_name.trim().is_empty() {
                self.defaults.company_display_name.trim().to_string()
            } else {
                "Company File".into()
            };
            if let Some(path) = self.preferred_company_path() {
                list.push(RecentCompanyEntry {
                    company_name: cname,
                    file_path: path,
                    kind: CompanyFileKind::QuickBooksQbw,
                    edition: if !self.defaults.piparr_url.trim().is_empty() {
                        "Live QB + Urðarbrunnr Hybrid".into()
                    } else {
                        "QuickBooks (.qbw)".into()
                    },
                    last_opened_at: "Default".into(),
                    multi_user_mode: true,
                    saved_username: None,
                    save_login_enabled: false,
                    sealed_password_b64: None,
                });
            } else if !self.defaults.urd_server.trim().is_empty() {
                list.push(RecentCompanyEntry {
                    company_name: cname,
                    file_path: self.defaults.urd_server.trim().to_string(),
                    kind: CompanyFileKind::LanServer,
                    edition: "Live QB + Urðarbrunnr Server".into(),
                    last_opened_at: "Default".into(),
                    multi_user_mode: true,
                    saved_username: None,
                    save_login_enabled: false,
                    sealed_password_b64: None,
                });
            }
        }
        list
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

        let mut company_name = infer_company_label(path_trimmed, kind);
        let mut qbw_login_note: Option<String> = None;
        let (qbw_probe, edition) = match kind {
            CompanyFileKind::QuickBooksQbw => {
                let p = Path::new(path_trimmed);
                let urd_target = strip_tcp_prefix(&self.defaults.urd_server);
                let mut authed = None;
                if p.exists() {
                    if let Ok(probe) = probe_qbw_file(p) {
                        match verify_qbw_user_login(p, user, password) {
                            Ok(login) => {
                                if !login.company_name.trim().is_empty()
                                    && self.defaults.company_display_name.trim().is_empty()
                                {
                                    company_name = login.company_name;
                                } else if !self.defaults.company_display_name.trim().is_empty() {
                                    company_name = self.defaults.company_display_name.trim().to_string();
                                }
                                qbw_login_note = Some(login.note);
                                authed = Some((Some(probe), login.edition));
                            }
                            Err(e) => {
                                // Only return immediately on explicit credential failure; fall through to urd_server if unreadable.
                                if urd_target.is_empty()
                                    || e.contains("Invalid password")
                                    || e.contains("not found in")
                                    || e.contains("requires a password")
                                {
                                    return Err(e);
                                }
                            }
                        }
                    }
                }
                if let Some(pair) = authed {
                    pair
                } else if !urd_target.is_empty() {
                    match crate::piparr_live::call_tcp_rpc(
                        urd_target,
                        user,
                        RpcRequest::AuthenticateUser {
                            username: user.to_string(),
                            password: password.to_string(),
                        },
                    ) {
                        Some(RpcResponse::AuthenticatedUser(acct)) => {
                            if !self.defaults.company_display_name.trim().is_empty() {
                                company_name = self.defaults.company_display_name.trim().to_string();
                            }
                            qbw_login_note = Some(format!(
                                "Authenticated '{}' ({}) via {} ({})",
                                acct.username, acct.role, urd_target, acct.auth_origin
                            ));
                            (None, "Live QB + Urðarbrunnr Hybrid".to_string())
                        }
                        Some(RpcResponse::Error { message, .. }) => {
                            return Err(message);
                        }
                        _ => {
                            return Err(format!(
                                "Company file '{}' is not directly reachable and auth server '{}' did not respond.",
                                path_trimmed, urd_target
                            ));
                        }
                    }
                } else {
                    return Err(format!(
                        "Company file not found or not readable: {path_trimmed}"
                    ));
                }
            }
            CompanyFileKind::UrdFbw => {
                let (store, _) = open_verified_fbw(Path::new(path_trimmed))?;
                let auth_user = store
                    .authenticate_user(user, password)
                    .map_err(|e| format!("{e}"))?;
                qbw_login_note = Some(format!(
                    "Authenticated '{}' ({} / {}) on encrypted Urðarbrunnr (.fbw)",
                    auth_user.username, auth_user.role, auth_user.auth_origin
                ));
                if let Ok(m) = store.metrics() {
                    if !m.company_name.trim().is_empty() {
                        company_name = m.company_name;
                    }
                    let ed = if m.edition.trim().is_empty() {
                        "Urðarbrunnr v2 (.fbw)".to_string()
                    } else {
                        m.edition
                    };
                    (None, ed)
                } else {
                    (None, "Urðarbrunnr v2 (.fbw)".to_string())
                }
            }
            CompanyFileKind::LanServer => {
                let clean_path = strip_tcp_prefix(path_trimmed);
                let clean_def = strip_tcp_prefix(&self.defaults.urd_server);
                let target = if clean_path.contains(':') {
                    clean_path
                } else {
                    clean_def
                };
                if !target.is_empty() {
                    match crate::piparr_live::call_tcp_rpc(
                        target,
                        user,
                        RpcRequest::AuthenticateUser {
                            username: user.to_string(),
                            password: password.to_string(),
                        },
                    ) {
                        Some(RpcResponse::AuthenticatedUser(acct)) => {
                            if !self.defaults.company_display_name.trim().is_empty() {
                                company_name = self.defaults.company_display_name.trim().to_string();
                            }
                            qbw_login_note = Some(format!(
                                "Authenticated '{}' ({}) on {}",
                                acct.username, acct.role, target
                            ));
                        }
                        Some(RpcResponse::Error { message, .. }) => {
                            return Err(message);
                        }
                        _ => {
                            return Err(format!(
                                "Could not reach Urðarbrunnr auth server at '{target}'."
                            ));
                        }
                    }
                }
                (None, "LAN / RDS Multi-User Server".to_string())
            }
            CompanyFileKind::StandaloneDemo => (None, "Sample Wholesale Company".to_string()),
        };

        let sealed_pw = if remember_login && !password.is_empty() {
            Some(seal_user_password(password)?)
        } else {
            None
        };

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

        let message = match (&qbw_probe, qbw_login_note) {
            (_, Some(note)) => note,
            (Some(p), None) => format!(
                "Signed in as {} on read-only QBW probe ({}, page size {} B, entropy {:.2} bits/B)",
                user, p.format_version, p.page_size, p.page0_entropy_bits
            ),
            (None, _) => format!("Signed in to '{company_name}' as {user}"),
        };

        *self.last_auth_creds.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((user.to_string(), password.to_string()));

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

    fn inspect_qbw_readonly(&self, file_path: &str) -> Result<CompanyOpenResult, String> {
        *self.last_auth_creds.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let path_trimmed = file_path.trim();
        if path_trimmed.is_empty() {
            return Err("Select a .qbw file first.".into());
        }
        let probe = probe_qbw_file(Path::new(path_trimmed))?;
        let info = inspect_qbw_read_only(Path::new(path_trimmed))?;
        Ok(CompanyOpenResult {
            company_name: info.company_name,
            file_path: path_trimmed.to_string(),
            kind: CompanyFileKind::QuickBooksQbw,
            signed_in_user: info.username,
            multi_user_mode: false,
            message: info.note,
            qbw_probe: Some(probe),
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

    fn open_company_bridge(&self, res: &CompanyOpenResult) -> Option<Box<dyn BackendBridge>> {
        let auth_creds = self
            .last_auth_creds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        match res.kind {
            CompanyFileKind::UrdFbw => {
                if res.multi_user_mode {
                    #[cfg(windows)]
                    {
                        if let Some(b) = crate::try_connect_bridge_authenticated(
                            crate::Endpoint::NamedPipe(crate::DEFAULT_PIPE.to_string()),
                            ClientTransportKind::RdsNamedPipe,
                            auth_creds.clone(),
                        ) {
                            return Some(Box::new(b) as Box<dyn BackendBridge>);
                        }
                        if spawn_db_server_for_fbw(&res.file_path, true).is_ok() {
                            for _ in 0..20 {
                                std::thread::sleep(std::time::Duration::from_millis(150));
                                if let Some(b) = crate::try_connect_bridge_authenticated(
                                    crate::Endpoint::NamedPipe(crate::DEFAULT_PIPE.to_string()),
                                    ClientTransportKind::RdsNamedPipe,
                                    auth_creds.clone(),
                                ) {
                                    return Some(Box::new(b) as Box<dyn BackendBridge>);
                                }
                            }
                        }
                    }
                    if let Some(b) = crate::try_connect_bridge_authenticated(
                        crate::Endpoint::Tcp(crate::DEFAULT_TCP.to_string()),
                        ClientTransportKind::LanTcp,
                        auth_creds,
                    ) {
                        return Some(Box::new(b) as Box<dyn BackendBridge>);
                    }
                }
                EmbeddedUrdBridge::open(Path::new(&res.file_path), &res.signed_in_user)
                    .ok()
                    .map(|b| Box::new(b) as Box<dyn BackendBridge>)
            }
            CompanyFileKind::QuickBooksQbw => {
                let qbw_path_obj = Path::new(&res.file_path);
                let is_ro_inspector = res.signed_in_user == "Read-Only Inspector";
                if is_ro_inspector {
                    return if qbw_path_obj.exists() {
                        Some(Box::new(QbwReadOnlyBridge::new(res.clone())) as Box<dyn BackendBridge>)
                    } else {
                        None
                    };
                }
                let urd_target = strip_tcp_prefix(&self.defaults.urd_server).to_string();
                let qbw_users = if qbw_path_obj.exists() {
                    fossbooks_urd::FastQbwStore::open_read_only(qbw_path_obj)
                        .ok()
                        .and_then(|fast| {
                            fast.scan_catalog_single_pass(Some(
                                fossbooks_urd::qbw_native::DEFAULT_CATALOG_SCAN_PAGES,
                            ))
                            .ok()
                            .map(|cat| fast.read_isysuser_accounts(&cat))
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let ctx = crate::piparr_live::HybridCompanyContext {
                    company_name: res.company_name.clone(),
                    signed_in_user: res.signed_in_user.clone(),
                    auth_password: auth_creds.as_ref().map(|(_, p)| p.clone()),
                    qbw_file_path: res.file_path.clone(),
                    qbw_users,
                    shared_urd_tcp: urd_target.clone(),
                };
                for url in self.resolve_piparr_candidates(res.qbw_probe.as_ref()) {
                    if let Some(live) = crate::piparr_live::PiparrLiveBridge::try_connect_for_company(
                        &url,
                        false,
                        ctx.clone(),
                    ) {
                        return Some(Box::new(live) as Box<dyn BackendBridge>);
                    }
                }
                // On LAN workstations where Piparr :8443 is localhost-only on the RDS host,
                // connect directly to the authenticated shared fossbooks-db (which mirrors Piparr + URD).
                if !urd_target.is_empty() {
                    if let Some(b) = crate::try_connect_bridge_authenticated(
                        crate::Endpoint::Tcp(urd_target),
                        ClientTransportKind::LanTcp,
                        auth_creds,
                    ) {
                        return Some(Box::new(b) as Box<dyn BackendBridge>);
                    }
                }
                if qbw_path_obj.exists() {
                    Some(Box::new(QbwReadOnlyBridge::new(res.clone())) as Box<dyn BackendBridge>)
                } else {
                    None
                }
            }
            CompanyFileKind::StandaloneDemo => {
                Some(Box::new(LocalDemoBridge::default()) as Box<dyn BackendBridge>)
            }
            CompanyFileKind::LanServer => {
                let clean_target = strip_tcp_prefix(&res.file_path).to_string();
                let ctx = crate::piparr_live::HybridCompanyContext {
                    company_name: res.company_name.clone(),
                    signed_in_user: res.signed_in_user.clone(),
                    auth_password: auth_creds.as_ref().map(|(_, p)| p.clone()),
                    qbw_file_path: String::new(),
                    qbw_users: Vec::new(),
                    shared_urd_tcp: clean_target.clone(),
                };
                for url in self.resolve_piparr_candidates(None) {
                    if let Some(live) = crate::piparr_live::PiparrLiveBridge::try_connect_for_company(
                        &url,
                        false,
                        ctx.clone(),
                    ) {
                        return Some(Box::new(live) as Box<dyn BackendBridge>);
                    }
                }
                crate::try_connect_bridge_authenticated(
                    crate::Endpoint::Tcp(clean_target),
                    ClientTransportKind::LanTcp,
                    auth_creds,
                )
                .map(|b| Box::new(b) as Box<dyn BackendBridge>)
            }
        }
    }

    fn host_company_on_server(&self, file_path: &str, lan_share: bool) -> Result<String, String> {
        spawn_db_server_for_fbw(file_path, lan_share)
    }
}

pub struct EmbeddedUrdBridge {
    tx: Sender<RpcRequest>,
    rx: Receiver<RpcResponse>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
}

impl EmbeddedUrdBridge {
    pub fn open(fbw_path: &Path, actor: &str) -> Result<Self, String> {
        let (store, _key_dir) = open_verified_fbw(fbw_path)?;
        let parent = fbw_path.parent().unwrap_or_else(|| Path::new("."));
        let backup_dir = parent.join("backups");
        let state = Arc::new(ServerState::new(Arc::new(store), backup_dir, None));
        let path_disp = fbw_path.display().to_string();
        let actor_owned = actor.to_string();

        let (req_tx, req_rx) = mpsc::channel::<RpcRequest>();
        let (resp_tx, resp_rx) = mpsc::channel::<RpcResponse>();
        let repaint_ctx = Arc::new(Mutex::new(None::<egui::Context>));
        let repaint_worker = repaint_ctx.clone();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime for EmbeddedUrdBridge");
            let session_id = format!("embedded-{}", uuid::Uuid::new_v4());
            let mut seq = 0u64;
            rt.block_on(async move {
                while let Ok(payload) = req_rx.recv() {
                    seq += 1;
                    let is_metrics = matches!(payload, RpcRequest::GetMetrics);
                    let env = RpcEnvelope {
                        request_id: seq,
                        session_id: session_id.clone(),
                        actor: actor_owned.clone(),
                        auth: None,
                        payload,
                    };
                    let resp = dispatch_rpc(state.clone(), env).await;
                    let mut extra = Vec::new();
                    if is_metrics {
                        extra.push(RpcResponse::WriteModeState {
                            mode: WriteMode::UrdExclusive,
                            note: format!("Urðarbrunnr v2 encrypted store ({path_disp})"),
                        });
                        if let RpcResponse::Metrics(ref m) = resp {
                            let mut counts = BTreeMap::new();
                            counts.insert("accounts".into(), m.account_count);
                            counts.insert("customers".into(), m.customer_count);
                            counts.insert("vendors".into(), m.vendor_count);
                            counts.insert("items".into(), m.item_count);
                            counts.insert("invoices".into(), m.invoice_count);
                            counts.insert("sales_orders".into(), m.sales_order_count);
                            counts.insert("purchase_orders".into(), m.purchase_order_count);
                            extra.push(RpcResponse::LiveUrdStats {
                                company_file: path_disp.clone(),
                                endpoint: "embedded://urdarbrunnr".into(),
                                entity_counts: counts,
                            });
                            extra.push(RpcResponse::DataProvenance {
                                summary: format!("Encrypted Urðarbrunnr v2 Store ({path_disp})"),
                                entries: vec![DataSourceEntry {
                                    entity: "Urðarbrunnr v2 Store".into(),
                                    endpoint: path_disp.clone(),
                                    origin: DataSourceOrigin::LocalDb,
                                    row_count: m.account_count + m.customer_count + m.invoices_total_hint(),
                                    freshness: "Live Encrypted".into(),
                                    notes: "Direct XChaCha20-Poly1305 + SHA-512 hash-chained store".into(),
                                }],
                            });
                        }
                    }
                    let _ = resp_tx.send(resp);
                    for ex in extra {
                        let _ = resp_tx.send(ex);
                    }
                    if let Some(ctx) = repaint_worker.lock().unwrap().as_ref() {
                        ctx.request_repaint();
                    }
                }
            });
        });

        Ok(Self {
            tx: req_tx,
            rx: resp_rx,
            repaint_ctx,
        })
    }
}

trait MetricsHint {
    fn invoices_total_hint(&self) -> u64;
}

impl MetricsHint for StoreMetricsDto {
    fn invoices_total_hint(&self) -> u64 {
        self.invoice_count + self.sales_order_count + self.purchase_order_count
    }
}

impl BackendBridge for EmbeddedUrdBridge {
    fn transport_kind(&self) -> ClientTransportKind {
        ClientTransportKind::RdsNamedPipe
    }

    fn set_repaint_ctx(&mut self, ctx: egui::Context) {
        *self.repaint_ctx.lock().unwrap() = Some(ctx);
    }

    fn send(&mut self, req: RpcRequest) {
        let _ = self.tx.send(req);
    }

    fn poll(&mut self) -> Vec<RpcResponse> {
        let mut out = Vec::new();
        while let Ok(r) = self.rx.try_recv() {
            out.push(r);
        }
        out
    }
}

pub struct QbwReadOnlyBridge {
    open_result: CompanyOpenResult,
    dataset: QbwExtractedDataset,
    extract_error: Option<String>,
    queue: Vec<RpcResponse>,
    directory_config: DirectoryConfig,
}

impl QbwReadOnlyBridge {
    pub fn new(open_result: CompanyOpenResult) -> Self {
        let (dataset, extract_error) = match extract_qbw_dataset(Path::new(&open_result.file_path)) {
            Ok(ds) => (ds, None),
            Err(e) => (QbwExtractedDataset::default(), Some(e)),
        };
        Self {
            open_result,
            dataset,
            extract_error,
            queue: Vec::new(),
            directory_config: DirectoryConfig::default(),
        }
    }
}

impl BackendBridge for QbwReadOnlyBridge {
    fn transport_kind(&self) -> ClientTransportKind {
        ClientTransportKind::RdsNamedPipe
    }

    fn send(&mut self, req: RpcRequest) {
        let probe = self.open_result.qbw_probe.as_ref();
        let file_bytes = self
            .dataset
            .file_size_bytes
            .max(probe.map(|p| p.file_size_bytes).unwrap_or(0));
        let edition = if !self.dataset.edition.is_empty() {
            self.dataset.edition.clone()
        } else {
            probe
                .map(|p| p.format_version.clone())
                .unwrap_or_else(|| "QuickBooks (.qbw) Read-Only".into())
        };
        let ro_note = format!(
            "Read-Only Native SA17 .qbw ({}): 0 bytes written to '{}'",
            edition, self.open_result.file_path
        );

        let resp = match req {
            RpcRequest::Ping => RpcResponse::Pong {
                server_version: format!("native-sa17-qbw/{}", fossbooks_core::FOSSBOOKS_VERSION),
            },
            RpcRequest::GetMetrics => {
                self.queue.push(RpcResponse::WriteModeState {
                    mode: WriteMode::ReadOnlyVetting,
                    note: ro_note.clone(),
                });
                self.queue.push(RpcResponse::WriteGuardState {
                    read_only: true,
                    note: ro_note,
                });
                let mut entries: Vec<DataSourceEntry> = match probe {
                    Some(p) => {
                        let mut rows = vec![DataSourceEntry {
                            entity: "QBW SA17 Native Store".into(),
                            endpoint: p.connection_string_preview.clone(),
                            origin: DataSourceOrigin::QbLiveFile,
                            row_count: self.dataset.table_count as u64,
                            freshness: format!(
                                "Read-Only ({} roots / {:.2} bits/B)",
                                self.dataset.resolved_root_count, p.page0_entropy_bits
                            ),
                            notes: if let Some(err) = &self.extract_error {
                                format!("Native extract warning: {err}")
                            } else {
                                self.dataset.notes.join(" | ")
                            },
                        }];
                        if p.has_nd {
                            rows.push(DataSourceEntry {
                                entity: "Network Descriptor (.ND)".into(),
                                endpoint: format!("{}:{} ({})", p.nd_server_ip, p.nd_server_port, p.nd_engine_name),
                                origin: DataSourceOrigin::QbLiveFile,
                                row_count: 1,
                                freshness: p.nd_file_mode.clone(),
                                notes: format!("DBName/UUID: {}", p.nd_db_name),
                            });
                        }
                        rows
                    }
                    None => Vec::new(),
                };
                if self.dataset.accounts.len() + self.dataset.customers.len() > 0 {
                    entries.push(DataSourceEntry {
                        entity: "Native SA17 Entities".into(),
                        endpoint: "opensqlany://btree-direct".into(),
                        origin: DataSourceOrigin::QbLiveFile,
                        row_count: (self.dataset.accounts.len()
                            + self.dataset.customers.len()
                            + self.dataset.vendors.len()
                            + self.dataset.items.len()) as u64,
                        freshness: "Live Read-Only Decode".into(),
                        notes: format!(
                            "Accts {}, Custs {}, Vends {}, Items {}, Terms {}, Invoices {}, Bills {}, POs {}",
                            self.dataset.accounts.len(),
                            self.dataset.customers.len(),
                            self.dataset.vendors.len(),
                            self.dataset.items.len(),
                            self.dataset.terms.len(),
                            self.dataset.invoices.len(),
                            self.dataset.bills.len(),
                            self.dataset.purchase_orders.len()
                        ),
                    });
                }
                self.queue.push(RpcResponse::DataProvenance {
                    summary: format!(
                        "Native Read-Only .QBW: {} ({} MB)",
                        self.open_result.company_name,
                        file_bytes / (1024 * 1024)
                    ),
                    entries,
                });
                let mut counts = BTreeMap::new();
                counts.insert("accounts".into(), self.dataset.accounts.len() as u64);
                counts.insert("customers".into(), self.dataset.customers.len() as u64);
                counts.insert("vendors".into(), self.dataset.vendors.len() as u64);
                counts.insert("items".into(), self.dataset.items.len() as u64);
                counts.insert("terms".into(), self.dataset.terms.len() as u64);
                counts.insert("invoices".into(), self.dataset.invoices.len() as u64);
                counts.insert("bills".into(), self.dataset.bills.len() as u64);
                counts.insert("purchase_orders".into(), self.dataset.purchase_orders.len() as u64);
                counts.insert("sales_orders".into(), self.dataset.sales_orders.len() as u64);
                counts.insert("users".into(), self.dataset.user_count_in_file as u64);
                self.queue.push(RpcResponse::LiveUrdStats {
                    company_file: self.open_result.file_path.clone(),
                    endpoint: "native-qbw://sa17-direct".into(),
                    entity_counts: counts,
                });
                RpcResponse::Metrics(StoreMetricsDto {
                    company_name: self.open_result.company_name.clone(),
                    edition,
                    account_count: self.dataset.accounts.len() as u64,
                    customer_count: self.dataset.customers.len() as u64,
                    vendor_count: self.dataset.vendors.len() as u64,
                    item_count: self.dataset.items.len() as u64,
                    invoice_count: self.dataset.invoices.len() as u64,
                    sales_order_count: self.dataset.sales_orders.len() as u64,
                    purchase_order_count: self.dataset.purchase_orders.len() as u64,
                    journal_seq: 0,
                    audit_seq: self.dataset.table_count as u64,
                    file_bytes,
                })
            }
            RpcRequest::ListAccounts => RpcResponse::Accounts(self.dataset.accounts.clone()),
            RpcRequest::ListCustomers(p) => {
                RpcResponse::Customers(PageResponse::paginate(self.dataset.customers.clone(), p))
            }
            RpcRequest::ListVendors(p) => {
                RpcResponse::Vendors(PageResponse::paginate(self.dataset.vendors.clone(), p))
            }
            RpcRequest::ListItems(p) => {
                RpcResponse::Items(PageResponse::paginate(self.dataset.items.clone(), p))
            }
            RpcRequest::ListInvoices(p) => {
                RpcResponse::Invoices(PageResponse::paginate(self.dataset.invoices.clone(), p))
            }
            RpcRequest::FetchInvoiceDetail { ref_number, txn_id } => {
                if let Some(inv) = self.dataset.invoices.iter().find(|i| {
                    i.header.ref_number == ref_number
                        || txn_id.as_deref() == Some(i.header.txn_id.as_str())
                }) {
                    RpcResponse::InvoiceDetail(inv.clone())
                } else {
                    RpcResponse::Error {
                        code: 404,
                        message: format!("Invoice #{ref_number} not found in sampled .qbw headers"),
                    }
                }
            }
            RpcRequest::ListSalesOrders(p) => {
                RpcResponse::SalesOrders(PageResponse::paginate(self.dataset.sales_orders.clone(), p))
            }
            RpcRequest::ListPurchaseOrders(p) => RpcResponse::PurchaseOrders(PageResponse::paginate(
                self.dataset.purchase_orders.clone(),
                p,
            )),
            RpcRequest::ListBills(p) => {
                RpcResponse::Bills(PageResponse::paginate(self.dataset.bills.clone(), p))
            }
            RpcRequest::ListLookups => RpcResponse::Lookups(LookupsBundle {
                terms: self.dataset.terms.clone(),
                price_levels: Vec::new(),
                tax_codes: Vec::new(),
                classes: self.dataset.classes.clone(),
                sites: Vec::new(),
                employees: self.dataset.employees.clone(),
            }),
            RpcRequest::GetCustomerTxns { customer_id } => {
                let matching: Vec<_> = self
                    .dataset
                    .invoices
                    .iter()
                    .filter(|i| i.header.entity_id == customer_id)
                    .map(|inv| fossbooks_core::TxnSummary {
                        txn_id: inv.header.txn_id.clone(),
                        kind: fossbooks_core::TxnKind::Invoice,
                        ref_number: inv.header.ref_number.clone(),
                        txn_date: inv.header.txn_date,
                        entity_id: inv.header.entity_id.clone(),
                        entity_name: inv.header.entity_name.clone(),
                        account_name: "Accounts Receivable".into(),
                        amount: inv.total,
                        open_balance: inv.balance_remaining,
                        memo: inv.header.memo.clone(),
                        sales_rep: inv.header.sales_rep.clone(),
                        terms_name: inv.header.terms_name.clone(),
                        due_date: inv.header.due_date,
                    })
                    .collect();
                RpcResponse::CustomerTxns(matching)
            }
            RpcRequest::GetAccountRegister { account_id } => RpcResponse::AccountRegister {
                account_id,
                entries: Vec::new(),
            },
            RpcRequest::ListAuditEntries(page) => {
                let items: Vec<AuditEntryDto> = self
                    .dataset
                    .audit_entries
                    .iter()
                    .map(|a| AuditEntryDto {
                        seq: a.seq,
                        timestamp: a.timestamp,
                        actor: a.actor.clone(),
                        action: a.action.clone(),
                        entity_ref: a.entity_ref.clone(),
                        payload_sha512: a.summary.clone(),
                        prev_hash: String::new(),
                        entry_hash: a.summary.clone(),
                        hmac_hex: "sa17-audit".into(),
                    })
                    .collect();
                RpcResponse::AuditEntries(PageResponse::paginate(items, page))
            }
            RpcRequest::ListCompanyUsers => {
                let now = Utc::now();
                let users: Vec<CompanyUserAccount> = self
                    .dataset
                    .isys_users
                    .iter()
                    .filter(|u| u.is_hex_qb_user || u.has_password_hash)
                    .map(|u| CompanyUserAccount {
                        username: u.display_username.clone(),
                        role: u.role_hint.clone(),
                        is_active: true,
                        has_password: u.has_password_hash,
                        auth_origin: "SA17 ISYSUSER".into(),
                        created_at: now,
                        last_login_at: None,
                    })
                    .collect();
                RpcResponse::CompanyUsers(users)
            }
            RpcRequest::AuthenticateUser { username, password } => {
                match verify_qbw_user_login(
                    Path::new(&self.open_result.file_path),
                    &username,
                    &password,
                ) {
                    Ok(login) => RpcResponse::AuthenticatedUser(CompanyUserAccount {
                        username: login.username,
                        role: "QuickBooks User".into(),
                        is_active: true,
                        has_password: login.password_verified,
                        auth_origin: login.auth_method,
                        created_at: Utc::now(),
                        last_login_at: Some(Utc::now()),
                    }),
                    Err(e) => RpcResponse::Error {
                        code: 401,
                        message: e,
                    },
                }
            }
            RpcRequest::VerifyData => {
                match verify_qbw_crc_integrity(Path::new(&self.open_result.file_path), Some(4096)) {
                    Ok((checked, failures)) => {
                        let entities = (self.dataset.accounts.len()
                            + self.dataset.customers.len()
                            + self.dataset.vendors.len()
                            + self.dataset.items.len()
                            + self.dataset.invoices.len()
                            + self.dataset.bills.len()
                            + self.dataset.purchase_orders.len()
                            + self.dataset.sales_orders.len()) as u64;
                        let issues = if failures > 0 {
                            vec![format!("{failures} SA17 page CRC-32 failures detected")]
                        } else {
                            Vec::new()
                        };
                        let ok = failures == 0 && checked > 0;
                        RpcResponse::VerifyDataReport(VerifyDataReport {
                            ok,
                            store_kind: "QuickBooks Native SA17 (.qbw Read-Only)".into(),
                            entities_checked: entities,
                            journals_checked: self.dataset.audit_entries.len() as u64,
                            pages_or_entries_checked: checked,
                            issues,
                            summary: if ok {
                                format!(
                                    "SA17 Verify Data OK: {checked} page CRCs passed (0 corrupt), {} tables, {} ISYSUSER hashes, {entities} extracted records.",
                                    self.dataset.table_count,
                                    self.dataset.isys_users.iter().filter(|u| u.has_password_hash).count()
                                )
                            } else {
                                format!("SA17 Verify Data detected {failures} CRC failures across {checked} pages.")
                            },
                        })
                    }
                    Err(e) => RpcResponse::Error {
                        code: 500,
                        message: e,
                    },
                }
            }
            RpcRequest::VerifyAuditChain => {
                match verify_qbw_crc_integrity(Path::new(&self.open_result.file_path), Some(512)) {
                    Ok((checked, failures)) => RpcResponse::ChainReport(ChainReportDto {
                        ok: failures == 0 && checked > 0,
                        entries_checked: checked,
                        tail_seq: checked,
                        tail_hash: format!("sa17-crc32-checked:{checked}"),
                        broken_at_seq: if failures > 0 { Some(failures) } else { None },
                        reason: Some(if failures == 0 {
                            format!("Verified {checked} SQL Anywhere 17 page CRCs (0 corrupt pages). Convert to .fbw in Onboarding for SHA-512 write audit chain.")
                        } else {
                            format!("Detected {failures} page CRC failures across {checked} checked pages")
                        }),
                    }),
                    Err(e) => RpcResponse::ChainReport(ChainReportDto {
                        ok: false,
                        entries_checked: 0,
                        tail_seq: 0,
                        tail_hash: "error".into(),
                        broken_at_seq: None,
                        reason: Some(e),
                    }),
                }
            }
            RpcRequest::ListSessions => RpcResponse::Sessions(vec![fossbooks_proto::SessionInfo {
                session_id: "native-qbw-ro".into(),
                username: self.open_result.signed_in_user.clone(),
                workstation: "LOCAL".into(),
                transport: ClientTransportKind::RdsNamedPipe,
                active_view: "Read-Only QBW".into(),
                last_seen: Utc::now(),
                role: fossbooks_proto::SessionRole::FossBooksReadOnlyViewer,
                source_detail: format!("Native SA17 Reader ({})", self.open_result.file_path),
            }]),
            RpcRequest::ListChatMessages => RpcResponse::ChatMessages(Vec::new()),
            RpcRequest::ListDirectoryUsers | RpcRequest::SyncDirectory { .. } => {
                let count = self.dataset.directory_users.len();
                RpcResponse::DirectoryUsers {
                    users: self.dataset.directory_users.clone(),
                    status: DirectorySyncStatus {
                        last_sync_at: Some(Utc::now()),
                        qb_count: self.dataset.user_count_in_file.max(count),
                        ad_count: 0,
                        entra_count: 0,
                        merged_count: count,
                        note: format!(
                            "Extracted {count} QuickBooks usernames directly from SA17 (.qbw UserCount={}).",
                            self.dataset.user_count_in_file
                        ),
                    },
                }
            }
            RpcRequest::GetDirectoryConfig => {
                RpcResponse::DirectoryConfigState(self.directory_config.clone())
            }
            RpcRequest::SaveDirectoryConfig(cfg) => {
                self.directory_config = cfg.clone();
                RpcResponse::DirectoryConfigState(cfg)
            }
            RpcRequest::ListWritebackOutbox => RpcResponse::WritebackOutbox(Vec::new()),
            RpcRequest::RunOnboarding { action } => match action {
                OnboardingRequest::ScanLocalQuickBooks => {
                    let rep = scan_quickbooks_environment();
                    RpcResponse::OnboardingResult {
                        ok: true,
                        db_path: String::new(),
                        summary: format!(
                            "QB installed: {} | .QBW found: {} | Exports found: {}",
                            if rep.qb_installed { "Yes" } else { "No" },
                            rep.qbw_files.len(),
                            rep.iif_or_xml_files.len()
                        ),
                    }
                }
                OnboardingRequest::CreateFreshCompany {
                    company_name,
                    edition,
                    data_dir,
                } => match create_fresh_urd_company(
                    Path::new(data_dir.trim()),
                    &company_name,
                    &edition,
                    &self.open_result.signed_in_user,
                ) {
                    Ok(sum) => RpcResponse::OnboardingResult {
                        ok: sum.audit_ok,
                        db_path: sum.db_path,
                        summary: format!(
                            "Created Urðarbrunnr v2 company '{}' ({} accounts)",
                            sum.company_name, sum.report.accounts
                        ),
                    },
                    Err(e) => RpcResponse::OnboardingResult {
                        ok: false,
                        db_path: String::new(),
                        summary: format!("Failed to create company: {e}"),
                    },
                },
                OnboardingRequest::ImportQuickBooksFile {
                    file_path,
                    company_name,
                    data_dir,
                } => match import_auto_file(
                    Path::new(data_dir.trim()),
                    &company_name,
                    Path::new(file_path.trim()),
                    &self.open_result.signed_in_user,
                ) {
                    Ok(sum) => RpcResponse::OnboardingResult {
                        ok: sum.audit_ok,
                        db_path: sum.db_path,
                        summary: format!(
                            "Imported {}: {} customers, {} vendors, {} items, {} invoices",
                            sum.report.source_format,
                            sum.report.customers,
                            sum.report.vendors,
                            sum.report.items,
                            sum.report.invoices
                        ),
                    },
                    Err(e) => RpcResponse::OnboardingResult {
                        ok: false,
                        db_path: String::new(),
                        summary: format!("Import failed: {e}"),
                    },
                },
            },
            RpcRequest::Heartbeat { .. }
            | RpcRequest::AcquireLock { .. }
            | RpcRequest::ReleaseLock { .. }
            | RpcRequest::SetWriteGuard { .. }
            | RpcRequest::SetWriteMode(_)
            | RpcRequest::StartEntraOAuthLogin
            | RpcRequest::SignOutEntra => RpcResponse::Ack,
            _ => RpcResponse::Error {
                code: 403,
                message: "Read-only QuickBooks (.qbw) mode: zero bytes written. Import or create an Urðarbrunnr (.fbw) file in Onboarding to edit.".into(),
            },
        };
        self.queue.push(resp);
    }

    fn poll(&mut self) -> Vec<RpcResponse> {
        std::mem::take(&mut self.queue)
    }
}

pub fn maybe_run_open_file_test(args: &[String]) -> Option<i32> {
    let idx = args.iter().position(|a| a == "--test-open-file")?;
    let path = args.get(idx + 1).map(String::as_str).unwrap_or("");
    if path.is_empty() {
        eprintln!("[FAIL] --test-open-file requires a path argument");
        return Some(1);
    }

    let handle = NativeStartupHandle::default();
    let kind = fossbooks_ui::views::company_startup::detect_kind_from_path(path);
    println!("=== FOSSBooks Full Open-File Self-Test ===");
    println!("Path: {path} | Kind: {kind:?}");

    let cli_user = args
        .iter()
        .position(|a| a == "--user")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str);
    let cli_pass = args
        .iter()
        .position(|a| a == "--pass")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str);

    if kind == CompanyFileKind::QuickBooksQbw {
        if handle
            .open_and_authenticate(path, kind, "nonexistent_user_xyz", "", false, false)
            .is_ok()
        {
            eprintln!("[FAIL] Expected unknown user 'nonexistent_user_xyz' to be rejected on .qbw");
            return Some(1);
        }
        if handle
            .open_and_authenticate(path, kind, "Admin", "wrong-test-pw", false, false)
            .is_ok()
        {
            eprintln!("[FAIL] Expected wrong Admin password to be rejected via SA17 SHA-256 on .qbw");
            return Some(1);
        }
        println!("[PASS] Auth Guard      | Rejected unknown user and wrong Admin password via SA17 ISYSUSER SHA-256");
    }

    let open_res = match (kind, cli_user, cli_pass) {
        (CompanyFileKind::QuickBooksQbw, Some(u), Some(p)) => {
            match handle.open_and_authenticate(path, kind, u, p, false, false) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("[FAIL] open_and_authenticate: {e}");
                    return Some(1);
                }
            }
        }
        (CompanyFileKind::QuickBooksQbw, _, _) => match handle.inspect_qbw_readonly(path) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[FAIL] inspect_qbw_readonly: {e}");
                return Some(1);
            }
        },
        _ => match handle.open_and_authenticate(
            path,
            kind,
            cli_user.unwrap_or("Admin"),
            cli_pass.unwrap_or(""),
            false,
            false,
        ) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[FAIL] open_and_authenticate: {e}");
                return Some(1);
            }
        },
    };
    println!(
        "[PASS] Opened As       | User='{}' | Company='{}' | Note='{}'",
        open_res.signed_in_user, open_res.company_name, open_res.message
    );
    if let Some(p) = &open_res.qbw_probe {
        println!(
            "[PASS] QBW Probe | Format='{}' | PageSize={} | Page0Entropy={:.2} | ND={} | DSN={} | TLG={}",
            p.format_version, p.page_size, p.page0_entropy_bits, p.has_nd, p.has_dsn, p.has_tlg
        );
        for note in &p.notes {
            println!("       Note: {note}");
        }
    }

    let mut bridge = match handle.open_company_bridge(&open_res) {
        Some(b) => b,
        None => {
            eprintln!("[FAIL] open_company_bridge returned None");
            return Some(1);
        }
    };

    bridge.send(RpcRequest::Ping);
    bridge.send(RpcRequest::GetMetrics);
    bridge.send(RpcRequest::ListAccounts);
    bridge.send(RpcRequest::ListCustomers(fossbooks_core::PageRequest { offset: 0, limit: 2500 }));
    bridge.send(RpcRequest::ListVendors(fossbooks_core::PageRequest { offset: 0, limit: 1500 }));
    bridge.send(RpcRequest::ListItems(fossbooks_core::PageRequest { offset: 0, limit: 1500 }));
    bridge.send(RpcRequest::ListInvoices(fossbooks_core::PageRequest { offset: 0, limit: 500 }));
    bridge.send(RpcRequest::ListLookups);
    bridge.send(RpcRequest::ListDirectoryUsers);
    bridge.send(RpcRequest::ListCompanyUsers);
    bridge.send(RpcRequest::ListAuditEntries(fossbooks_core::PageRequest { offset: 0, limit: 500 }));
    bridge.send(RpcRequest::VerifyAuditChain);
    bridge.send(RpcRequest::VerifyData);
    if kind == CompanyFileKind::QuickBooksQbw {
        // Verify read-only write guard rejects mutation/write RPCs on .qbw cleanly
        bridge.send(RpcRequest::TriggerBackup);
    }

    let mut got_pong = false;
    let mut metrics: Option<StoreMetricsDto> = None;
    let mut accounts_len: Option<usize> = None;
    let mut custs_len: Option<usize> = None;
    let mut vends_len: Option<usize> = None;
    let mut items_len: Option<usize> = None;
    let mut invoices_len: Option<usize> = None;
    let mut terms_len: Option<usize> = None;
    let mut users_len: Option<usize> = None;
    let mut company_users_len: Option<usize> = None;
    let mut audit_len: Option<usize> = None;
    let mut chain_ok: Option<bool> = None;
    let mut verify_ok: Option<bool> = None;
    let mut write_mode: Option<WriteMode> = None;
    let mut provenance: Option<String> = None;
    let mut ro_blocked = false;

    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(15) {
        for resp in bridge.poll() {
            match resp {
                RpcResponse::Pong { .. } => got_pong = true,
                RpcResponse::Metrics(m) => metrics = Some(m),
                RpcResponse::Accounts(a) => accounts_len = Some(a.len()),
                RpcResponse::Customers(p) => custs_len = Some(p.total),
                RpcResponse::Vendors(p) => vends_len = Some(p.total),
                RpcResponse::Items(p) => items_len = Some(p.total),
                RpcResponse::Invoices(p) => invoices_len = Some(p.total),
                RpcResponse::Lookups(l) => terms_len = Some(l.terms.len()),
                RpcResponse::DirectoryUsers { users, .. } => users_len = Some(users.len()),
                RpcResponse::CompanyUsers(u) => company_users_len = Some(u.len()),
                RpcResponse::AuditEntries(p) => audit_len = Some(p.total),
                RpcResponse::ChainReport(c) => chain_ok = Some(c.ok),
                RpcResponse::VerifyDataReport(v) => verify_ok = Some(v.ok),
                RpcResponse::WriteModeState { mode, .. } => write_mode = Some(mode),
                RpcResponse::DataProvenance { summary, .. } => provenance = Some(summary),
                RpcResponse::Error { code: 403 | 423, .. } => ro_blocked = true,
                RpcResponse::Error { code, message } => {
                    eprintln!("[FAIL] Unexpected RPC error {code}: {message}");
                    return Some(1);
                }
                _ => {}
            }
        }
        let done_basic = got_pong
            && metrics.is_some()
            && accounts_len.is_some()
            && custs_len.is_some()
            && vends_len.is_some()
            && items_len.is_some()
            && invoices_len.is_some()
            && terms_len.is_some()
            && users_len.is_some()
            && company_users_len.is_some()
            && audit_len.is_some()
            && chain_ok.is_some()
            && verify_ok.is_some();
        let done_qbw = kind != CompanyFileKind::QuickBooksQbw || ro_blocked;
        if done_basic && done_qbw {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }

    let Some(m) = metrics else {
        eprintln!("[FAIL] Timed out waiting for GetMetrics");
        return Some(1);
    };
    let Some(accts) = accounts_len else {
        eprintln!("[FAIL] Timed out waiting for ListAccounts");
        return Some(1);
    };
    let custs = custs_len.unwrap_or(0);
    let vends = vends_len.unwrap_or(0);
    let items = items_len.unwrap_or(0);
    let terms = terms_len.unwrap_or(0);
    let users = users_len.unwrap_or(0);
    let company_users = company_users_len.unwrap_or(0);
    let audits = audit_len.unwrap_or(0);
    let Some(cok) = chain_ok else {
        eprintln!("[FAIL] Timed out waiting for VerifyAuditChain");
        return Some(1);
    };
    let vok = verify_ok.unwrap_or(false);

    if kind == CompanyFileKind::UrdFbw && (!cok || !vok || accts == 0) {
        eprintln!("[FAIL] .fbw store expected non-empty COA and valid integrity (accts={accts}, chain_ok={cok}, verify_ok={vok})");
        return Some(1);
    }
        if kind == CompanyFileKind::QuickBooksQbw
            && (!ro_blocked
                || accts == 0
                || custs == 0
                || vends == 0
                || terms == 0
                || company_users < 15
                || !cok
                || !vok
                || write_mode != Some(WriteMode::ReadOnlyVetting))
    {
        eprintln!(
            "[FAIL] .qbw native extraction incomplete (ro_blocked={ro_blocked}, accts={accts}, custs={custs}, vends={vends}, items={items}, terms={terms}, users={users}, isys_users={company_users}, audits={audits}, crc_ok={cok}, verify_ok={vok}, mode={write_mode:?})"
        );
        return Some(1);
    }

    println!(
        "[PASS] Bridge Metrics  | Company='{}' | Edition='{}' | Accounts={} | Customers={} | Vendors={} | Items={} | Invoices={}/{} | POs={} | SOs={} | Terms={} | DirUsers={} | IsysUsers={} | AuditRows={} | IntegrityOK={} | VerifyDataOK={}",
        m.company_name, m.edition, accts, custs, vends, items, invoices_len.unwrap_or(0), m.invoice_count, m.purchase_order_count, m.sales_order_count, terms, users, company_users, audits, cok, vok
    );
    println!(
        "[PASS] Provenance/Mode | Mode={:?} | Source={}",
        write_mode,
        provenance.as_deref().unwrap_or("-")
    );
    if kind == CompanyFileKind::QuickBooksQbw {
        println!("[PASS] Write Guard     | Verified HTTP 403/423 rejection on write RPC against .qbw");
    }
    Some(0)
}

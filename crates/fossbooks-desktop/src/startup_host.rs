use chrono::Utc;
use fossbooks_core::{
    CompanyFileKind, CompanyOpenResult, DirectoryConfig, DirectorySyncStatus, OnboardingRequest,
    PageResponse, QbwHeaderProbe, RecentCompanyEntry, UserSessionIdentity, WriteMode,
};
use fossbooks_db::{dispatch_rpc, ServerState};
use fossbooks_proto::rpc::LookupsBundle;
use fossbooks_proto::{
    ChainReportDto, ClientTransportKind, DataSourceEntry, DataSourceOrigin, RpcEnvelope,
    RpcRequest, RpcResponse, StoreMetricsDto,
};
use fossbooks_ui::views::company_startup::infer_company_label;
use fossbooks_ui::{BackendBridge, LocalDemoBridge, StartupHandle};
use fossbooks_urd::import_qb::{
    create_fresh_urd_company, import_auto_file, scan_quickbooks_environment,
};
use fossbooks_urd::{
    current_user_identity, load_current_user_recent_companies, load_or_create_master_key,
    probe_qbw_file, remove_current_user_recent_company, save_current_user_recent_company,
    seal_user_password, unseal_user_password, DerivedKeys, UrdStore,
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
    if sibling_keys.join("urd-master.key").exists() {
        return sibling_keys;
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let app_keys = Path::new(&local).join("FOSSBooks").join("keys");
        if app_keys.join("urd-master.key").exists() {
            return app_keys;
        }
    }
    sibling_keys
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

        let mut company_name = infer_company_label(path_trimmed, kind);
        let (qbw_probe, edition) = match kind {
            CompanyFileKind::QuickBooksQbw => {
                let probe = probe_qbw_file(Path::new(path_trimmed))?;
                let ver = probe.format_version.clone();
                (Some(probe), ver)
            }
            CompanyFileKind::UrdFbw => {
                let (store, _) = open_verified_fbw(Path::new(path_trimmed))?;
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
            CompanyFileKind::LanServer => (None, "LAN / RDS Multi-User Server".to_string()),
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

    fn open_company_bridge(&self, res: &CompanyOpenResult) -> Option<Box<dyn BackendBridge>> {
        match res.kind {
            CompanyFileKind::UrdFbw => {
                EmbeddedUrdBridge::open(Path::new(&res.file_path), &res.signed_in_user)
                    .ok()
                    .map(|b| Box::new(b) as Box<dyn BackendBridge>)
            }
            CompanyFileKind::QuickBooksQbw => {
                Some(Box::new(QbwReadOnlyBridge::new(res.clone())) as Box<dyn BackendBridge>)
            }
            CompanyFileKind::StandaloneDemo => {
                Some(Box::new(LocalDemoBridge::default()) as Box<dyn BackendBridge>)
            }
            CompanyFileKind::LanServer => None,
        }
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
    queue: Vec<RpcResponse>,
    directory_config: DirectoryConfig,
}

impl QbwReadOnlyBridge {
    pub fn new(open_result: CompanyOpenResult) -> Self {
        Self {
            open_result,
            queue: Vec::new(),
            directory_config: DirectoryConfig::default(),
        }
    }

    fn empty_page<T>() -> PageResponse<T> {
        PageResponse {
            items: Vec::new(),
            total: 0,
            offset: 0,
            limit: 0,
        }
    }
}

impl BackendBridge for QbwReadOnlyBridge {
    fn transport_kind(&self) -> ClientTransportKind {
        ClientTransportKind::RdsNamedPipe
    }

    fn send(&mut self, req: RpcRequest) {
        let probe = self.open_result.qbw_probe.as_ref();
        let file_bytes = probe.map(|p| p.file_size_bytes).unwrap_or(0);
        let edition = probe
            .map(|p| p.format_version.clone())
            .unwrap_or_else(|| "QuickBooks (.qbw) Read-Only".into());
        let ro_note = format!(
            "Read-Only .qbw Vetting Mode ({}): 0 bytes written to '{}'",
            edition, self.open_result.file_path
        );

        let resp = match req {
            RpcRequest::Ping => RpcResponse::Pong {
                server_version: format!("readonly-qbw-probe/{}", fossbooks_core::FOSSBOOKS_VERSION),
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
                let entries: Vec<DataSourceEntry> = match probe {
                    Some(p) => {
                        let mut rows = vec![DataSourceEntry {
                            entity: "QBW Container Header".into(),
                            endpoint: p.connection_string_preview.clone(),
                            origin: DataSourceOrigin::QbLiveFile,
                            row_count: p.page_size as u64,
                            freshness: format!("Read-Only ({:.2} bits/B page-0)", p.page0_entropy_bits),
                            notes: p.notes.join(" | "),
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
                self.queue.push(RpcResponse::DataProvenance {
                    summary: format!(
                        "Read-Only QBW Probe: {} ({} bytes)",
                        self.open_result.company_name, file_bytes
                    ),
                    entries,
                });
                self.queue.push(RpcResponse::LiveUrdStats {
                    company_file: self.open_result.file_path.clone(),
                    endpoint: "readonly://qbw-probe".into(),
                    entity_counts: BTreeMap::new(),
                });
                RpcResponse::Metrics(StoreMetricsDto {
                    company_name: self.open_result.company_name.clone(),
                    edition,
                    account_count: 0,
                    customer_count: 0,
                    vendor_count: 0,
                    item_count: 0,
                    invoice_count: 0,
                    sales_order_count: 0,
                    purchase_order_count: 0,
                    journal_seq: 0,
                    audit_seq: 0,
                    file_bytes,
                })
            }
            RpcRequest::ListAccounts => RpcResponse::Accounts(Vec::new()),
            RpcRequest::ListCustomers(_) => RpcResponse::Customers(Self::empty_page()),
            RpcRequest::ListVendors(_) => RpcResponse::Vendors(Self::empty_page()),
            RpcRequest::ListItems(_) => RpcResponse::Items(Self::empty_page()),
            RpcRequest::ListInvoices(_) => RpcResponse::Invoices(Self::empty_page()),
            RpcRequest::ListSalesOrders(_) => RpcResponse::SalesOrders(Self::empty_page()),
            RpcRequest::ListPurchaseOrders(_) => RpcResponse::PurchaseOrders(Self::empty_page()),
            RpcRequest::ListBills(_) => RpcResponse::Bills(Self::empty_page()),
            RpcRequest::ListLookups => RpcResponse::Lookups(LookupsBundle {
                terms: Vec::new(),
                price_levels: Vec::new(),
                tax_codes: Vec::new(),
                classes: Vec::new(),
                sites: Vec::new(),
                employees: Vec::new(),
            }),
            RpcRequest::GetCustomerTxns { .. } => RpcResponse::CustomerTxns(Vec::new()),
            RpcRequest::GetAccountRegister { account_id } => RpcResponse::AccountRegister {
                account_id,
                entries: Vec::new(),
            },
            RpcRequest::ListAuditEntries(_) => RpcResponse::AuditEntries(Self::empty_page()),
            RpcRequest::VerifyAuditChain => RpcResponse::ChainReport(ChainReportDto {
                ok: true,
                entries_checked: 0,
                tail_seq: 0,
                tail_hash: "readonly-qbw".into(),
                broken_at_seq: None,
                reason: Some(
                    "Read-only QuickBooks (.qbw) session: convert/import to .fbw in Onboarding for hash-chained ledger.".into(),
                ),
            }),
            RpcRequest::ListSessions => RpcResponse::Sessions(Vec::new()),
            RpcRequest::ListChatMessages => RpcResponse::ChatMessages(Vec::new()),
            RpcRequest::ListDirectoryUsers | RpcRequest::SyncDirectory { .. } => {
                RpcResponse::DirectoryUsers {
                    users: Vec::new(),
                    status: DirectorySyncStatus {
                        last_sync_at: Some(Utc::now()),
                        qb_count: 0,
                        ad_count: 0,
                        entra_count: 0,
                        merged_count: 0,
                        note: "Read-only .qbw mode: connect ODBC/QuickBooks host or import .IIF/.QBXML to populate users.".into(),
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

    let handle = NativeStartupHandle;
    let kind = fossbooks_ui::views::company_startup::detect_kind_from_path(path);
    println!("=== FOSSBooks Full Open-File Self-Test ===");
    println!("Path: {path} | Kind: {kind:?}");

    let open_res = match handle.open_and_authenticate(path, kind, "Admin", "", false, false) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[FAIL] open_and_authenticate: {e}");
            return Some(1);
        }
    };
    println!(
        "[PASS] Signed in as '{}' | Company='{}'",
        open_res.signed_in_user, open_res.company_name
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
    bridge.send(RpcRequest::VerifyAuditChain);
    if kind == CompanyFileKind::QuickBooksQbw {
        // Verify read-only write guard rejects mutation/write RPCs on .qbw cleanly
        bridge.send(RpcRequest::TriggerBackup);
    }

    let mut got_pong = false;
    let mut metrics: Option<StoreMetricsDto> = None;
    let mut accounts_len: Option<usize> = None;
    let mut chain_ok: Option<bool> = None;
    let mut write_mode: Option<WriteMode> = None;
    let mut provenance: Option<String> = None;
    let mut ro_blocked = false;

    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(5) {
        for resp in bridge.poll() {
            match resp {
                RpcResponse::Pong { .. } => got_pong = true,
                RpcResponse::Metrics(m) => metrics = Some(m),
                RpcResponse::Accounts(a) => accounts_len = Some(a.len()),
                RpcResponse::ChainReport(c) => chain_ok = Some(c.ok),
                RpcResponse::WriteModeState { mode, .. } => write_mode = Some(mode),
                RpcResponse::DataProvenance { summary, .. } => provenance = Some(summary),
                RpcResponse::Error { code: 403, .. } => ro_blocked = true,
                RpcResponse::Error { code, message } => {
                    eprintln!("[FAIL] Unexpected RPC error {code}: {message}");
                    return Some(1);
                }
                _ => {}
            }
        }
        let done_basic = got_pong && metrics.is_some() && accounts_len.is_some() && chain_ok.is_some();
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
    let Some(cok) = chain_ok else {
        eprintln!("[FAIL] Timed out waiting for VerifyAuditChain");
        return Some(1);
    };

    if kind == CompanyFileKind::UrdFbw && (!cok || accts == 0) {
        eprintln!("[FAIL] .fbw store expected non-empty COA and valid audit chain (accts={accts}, chain_ok={cok})");
        return Some(1);
    }
    if kind == CompanyFileKind::QuickBooksQbw && (!ro_blocked || accts != 0 || write_mode != Some(WriteMode::ReadOnlyVetting)) {
        eprintln!("[FAIL] .qbw store expected read-only vetting guard + 0 fake accounts (ro_blocked={ro_blocked}, accts={accts}, mode={write_mode:?})");
        return Some(1);
    }

    println!(
        "[PASS] Bridge Metrics  | Company='{}' | Edition='{}' | Accounts={} | AuditOK={}",
        m.company_name, m.edition, accts, cok
    );
    println!(
        "[PASS] Provenance/Mode | Mode={:?} | Source={}",
        write_mode,
        provenance.as_deref().unwrap_or("-")
    );
    if kind == CompanyFileKind::QuickBooksQbw {
        println!("[PASS] Write Guard     | Verified HTTP 403 rejection on write RPC against .qbw");
    }
    Some(0)
}

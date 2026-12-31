use crate::directory_sync;
use chrono::{DateTime, NaiveDate, Utc};
use fossbooks_core::{
    Account, AccountType, Address, ChatMessage, Class, Customer, DirectoryConfig,
    DirectorySyncStatus, DirectoryUser, Employee, HandoffStatus, IdentitySource, InventorySite,
    Invoice, Item, ItemKind, LineItem, Money, OnboardingRequest, PageResponse, QbWritebackItem,
    QbWritebackStatus, RegisterEntry, Terms, TxnHeader, TxnKind, TxnSummary, Vendor, WriteMode,
    FOSSBOOKS_VERSION,
};
use fossbooks_urd::import_qb::{
    create_fresh_urd_company, import_auto_file, scan_quickbooks_environment,
};
use fossbooks_urd::{
    extract_qbw_dataset, load_or_create_master_key, verify_qbw_crc_integrity, DerivedKeys,
    QbwExtractedDataset, QbwIsysUser, UrdStore,
};
use fossbooks_proto::rpc::LookupsBundle;
use fossbooks_proto::{
    AuditEntryDto, ChainReportDto, ClientTransportKind, DataSourceEntry, DataSourceOrigin,
    RecordLockInfo, RpcRequest, RpcResponse, SessionInfo, SessionRole, StoreMetricsDto,
};
use fossbooks_ui::BackendBridge;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{
    mpsc::{self, Receiver},
    Arc, Mutex,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

pub const DEFAULT_PIPARR_URL: &str = "";

pub struct PiparrLiveBridge {
    tx: UnboundedSender<RpcRequest>,
    rx: Receiver<RpcResponse>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
}

#[derive(Clone, Default)]
pub struct HybridCompanyContext {
    pub company_name: String,
    pub signed_in_user: String,
    pub auth_password: Option<String>,
    pub qbw_file_path: String,
    pub qbw_users: Vec<QbwIsysUser>,
    pub shared_urd_tcp: String,
}

impl BackendBridge for PiparrLiveBridge {
    fn transport_kind(&self) -> ClientTransportKind {
        ClientTransportKind::PiparrLiveVpn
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

impl PiparrLiveBridge {
    pub fn try_connect(base_url: &str, allow_live_writes: bool) -> Option<Self> {
        Self::try_connect_for_company(
            base_url,
            allow_live_writes,
            HybridCompanyContext::default(),
        )
    }

    pub fn try_connect_for_company(
        base_url: &str,
        allow_live_writes: bool,
        company_ctx: HybridCompanyContext,
    ) -> Option<Self> {
        let host_port = parse_host_port(base_url).ok()?;
        let normalized_url = base_url.trim_end_matches('/').to_string();

        let (req_tx, mut req_rx) = unbounded_channel::<RpcRequest>();
        let (resp_tx, resp_rx) = mpsc::channel::<RpcResponse>();
        let (ready_tx, ready_rx) = mpsc::channel::<bool>();
        let repaint_ctx = Arc::new(Mutex::new(None::<egui::Context>));
        let repaint_worker = repaint_ctx.clone();

        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                let _ = ready_tx.send(false);
                return;
            };

            rt.block_on(async move {
                let mut client = LiveWorker::new(
                    normalized_url,
                    host_port,
                    !allow_live_writes,
                    company_ctx,
                );

                let health_ok = match http_request_with_cookies(
                    &client.host_port,
                    "GET",
                    "/healthz",
                    None,
                    None,
                    None,
                    Duration::from_millis(2500),
                )
                .await
                {
                    Ok((200, _, cookies)) => {
                        client.ingest_cookies(cookies);
                        true
                    }
                    _ => false,
                };
                if !health_ok {
                    let _ = ready_tx.send(false);
                    return;
                }
                let _ = client.ensure_token().await;
                let _ = ready_tx.send(true);

                let _ = resp_tx.send(client.guard_state_response());
                let _ = resp_tx.send(client.write_mode_response());
                let _ = resp_tx.send(RpcResponse::WritebackOutbox(client.outbox.clone()));
                let _ = resp_tx.send(RpcResponse::DirectoryConfigState(client.dir_cfg.clone()));

                while let Some(req) = req_rx.recv().await {
                    if let RpcRequest::FetchInvoiceDetail { ref_number, txn_id } = req {
                        let cache_key = txn_id
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&ref_number)
                            .to_string();
                        if let Some(cached) = client
                            .invoice_detail_cache
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&cache_key)
                            .cloned()
                        {
                            let _ = resp_tx.send(RpcResponse::InvoiceDetail(cached));
                            if let Some(ctx) = repaint_worker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                                ctx.request_repaint();
                            }
                            continue;
                        }

                        // Check shared URD server or local URD store first so URD-posted invoices resolve cleanly
                        if let Some(RpcResponse::InvoiceDetail(inv)) = client
                            .shared_urd_call(RpcRequest::FetchInvoiceDetail {
                                ref_number: ref_number.clone(),
                                txn_id: txn_id.clone(),
                            })
                            .await
                        {
                            client
                                .invoice_detail_cache
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .insert(cache_key, inv.clone());
                            let _ = resp_tx.send(RpcResponse::InvoiceDetail(inv));
                            if let Some(ctx) = repaint_worker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                                ctx.request_repaint();
                            }
                            continue;
                        }
                        if let Some(urd) = client.urd_store.as_ref() {
                            if let Ok(Some(inv)) =
                                urd.find_invoice_by_ref_or_id(&ref_number, txn_id.as_deref())
                            {
                                client
                                    .invoice_detail_cache
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .insert(cache_key, inv.clone());
                                let _ = resp_tx.send(RpcResponse::InvoiceDetail(inv));
                                if let Some(ctx) = repaint_worker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                                    ctx.request_repaint();
                                }
                                continue;
                            }
                        }

                        let host_port = client.host_port.clone();
                        let tok = client.ensure_token().await.ok();
                        let cookie_hdr = client.cookie_header();
                        let custs_by_name = client.customers_by_name.clone();
                        let cache = client.invoice_detail_cache.clone();
                        let rtx = resp_tx.clone();
                        let rctx = repaint_worker.clone();
                        tokio::spawn(async move {
                            let resp = fetch_invoice_detail_async(
                                &host_port,
                                tok.as_deref(),
                                cookie_hdr.as_deref(),
                                &ref_number,
                                txn_id.as_deref(),
                                &cache_key,
                                &custs_by_name,
                                &cache,
                            )
                            .await;
                            let _ = rtx.send(resp);
                            if let Some(ctx) = rctx.lock().unwrap().as_ref() {
                                ctx.request_repaint();
                            }
                        });
                        continue;
                    }

                    let responses = client.handle_request(req).await;
                    for resp in responses {
                        let _ = resp_tx.send(resp);
                    }
                    if let Some(ctx) = repaint_worker.lock().unwrap().as_ref() {
                        ctx.request_repaint();
                    }
                }
            });
        });

        match ready_rx.recv_timeout(Duration::from_secs(4)) {
            Ok(true) => Some(Self {
                tx: req_tx,
                rx: resp_rx,
                repaint_ctx,
            }),
            _ => None,
        }
    }
}

struct LiveWorker {
    base_url: String,
    host_port: String,
    session_token: Option<String>,
    cookies: BTreeMap<String, String>,
    read_only: bool,
    session_id: String,
    actor: String,
    auth_password: Option<String>,
    company_display_name: String,
    qbw_file_path: String,
    qbw_users: Vec<QbwIsysUser>,
    qbw_fallback: Option<QbwExtractedDataset>,
    qbw_fallback_attempted: bool,
    shared_urd_tcp: String,
    shared_urd_stream: Option<TcpStream>,
    shared_urd_seq: u64,
    company_file: String,
    accounts_total: u64,
    cust_count: u64,
    vendor_count: u64,
    item_count: u64,
    order_total: u64,
    batches_ingested: u64,
    total_ingested_rows: u64,
    entity_counts: BTreeMap<String, u64>,
    customers_by_id: BTreeMap<String, Customer>,
    customers_by_name: BTreeMap<String, Customer>,
    dir_contacts_cache: Option<Vec<Value>>,
    orders_cache: Vec<Invoice>,
    invoice_detail_cache: Arc<Mutex<BTreeMap<String, Invoice>>>,
    sales_reps: BTreeSet<String>,
    ad_users_cache: Vec<DirectoryUser>,
    entra_users_cache: Vec<DirectoryUser>,
    last_dir_note: String,
    dir_cfg: DirectoryConfig,
    chat_messages: Vec<ChatMessage>,
    write_mode: WriteMode,
    urd_store: Option<UrdStore>,
    outbox: Vec<QbWritebackItem>,
}

impl LiveWorker {
    fn new(
        base_url: String,
        host_port: String,
        read_only: bool,
        company_ctx: HybridCompanyContext,
    ) -> Self {
        let actor = if !company_ctx.signed_in_user.trim().is_empty() {
            company_ctx.signed_in_user.trim().to_string()
        } else {
            std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .unwrap_or_else(|_| "operator".into())
        };
        let company_display_name = if !company_ctx.company_name.trim().is_empty() {
            format!("{} (LIVE QB + URD)", company_ctx.company_name.trim())
        } else {
            "FOSSBooks Live Company (QB + URD)".into()
        };
        let write_mode = if read_only {
            WriteMode::ReadOnlyVetting
        } else {
            WriteMode::UrdExclusive
        };
        Self {
            base_url,
            host_port,
            session_token: None,
            cookies: BTreeMap::new(),
            read_only,
            session_id: format!("live-vpn-{}", uuid::Uuid::new_v4()),
            actor,
            auth_password: company_ctx.auth_password,
            company_display_name,
            qbw_file_path: company_ctx.qbw_file_path,
            qbw_users: company_ctx.qbw_users,
            qbw_fallback: None,
            qbw_fallback_attempted: false,
            shared_urd_tcp: company_ctx.shared_urd_tcp,
            shared_urd_stream: None,
            shared_urd_seq: 0,
            company_file: String::new(),
            accounts_total: 0,
            cust_count: 0,
            vendor_count: 0,
            item_count: 0,
            order_total: 0,
            batches_ingested: 0,
            total_ingested_rows: 0,
            entity_counts: BTreeMap::new(),
            customers_by_id: BTreeMap::new(),
            customers_by_name: BTreeMap::new(),
            dir_contacts_cache: None,
            orders_cache: Vec::new(),
            invoice_detail_cache: Arc::new(Mutex::new(BTreeMap::new())),
            sales_reps: BTreeSet::new(),
            ad_users_cache: Vec::new(),
            entra_users_cache: Vec::new(),
            last_dir_note: "Unified QB + AD/Entra directory ready".into(),
            dir_cfg: directory_sync::load_directory_config(),
            chat_messages: load_collab_messages(),
            write_mode,
            urd_store: None,
            outbox: load_outbox_items(),
        }
    }

    fn write_mode_response(&self) -> RpcResponse {
        RpcResponse::WriteModeState {
            mode: self.write_mode,
            note: self.write_mode.description().to_string(),
        }
    }

    async fn shared_urd_send_once(&mut self, payload: RpcRequest) -> Result<RpcResponse, ()> {
        let addr = self
            .shared_urd_tcp
            .trim()
            .strip_prefix("tcp://")
            .unwrap_or(self.shared_urd_tcp.trim())
            .to_string();
        if addr.is_empty() {
            return Err(());
        }
        if self.shared_urd_stream.is_none() {
            let mut s = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&addr))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
            if let Some(pw) = self.auth_password.clone() {
                self.shared_urd_seq += 1;
                let auth_env = fossbooks_proto::RpcEnvelope {
                    request_id: self.shared_urd_seq,
                    actor: self.actor.clone(),
                    session_id: self.session_id.clone(),
                    auth: None,
                    payload: RpcRequest::AuthenticateUser {
                        username: self.actor.clone(),
                        password: pw,
                    },
                };
                let frame = fossbooks_proto::encode_frame(&auth_env).map_err(|_| ())?;
                tokio::time::timeout(Duration::from_secs(8), async {
                    s.write_all(&frame).await?;
                    s.flush().await
                })
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
                let mut lbuf = [0u8; 4];
                tokio::time::timeout(Duration::from_secs(8), s.read_exact(&mut lbuf))
                    .await
                    .map_err(|_| ())?
                    .map_err(|_| ())?;
                let len = u32::from_le_bytes(lbuf) as usize;
                if len == 0 || len > fossbooks_proto::MAX_RPC_FRAME_BYTES {
                    return Err(());
                }
                let mut rbuf = vec![0u8; len];
                tokio::time::timeout(Duration::from_secs(8), s.read_exact(&mut rbuf))
                    .await
                    .map_err(|_| ())?
                    .map_err(|_| ())?;
                match serde_json::from_slice::<RpcResponse>(&rbuf) {
                    Ok(RpcResponse::AuthenticatedUser(_)) => {}
                    _ => return Err(()),
                }
            }
            self.shared_urd_stream = Some(s);
        }

        let stream = self.shared_urd_stream.as_mut().ok_or(())?;
        self.shared_urd_seq += 1;
        let env = fossbooks_proto::RpcEnvelope {
            request_id: self.shared_urd_seq,
            actor: self.actor.clone(),
            session_id: self.session_id.clone(),
            auth: None,
            payload,
        };
        let frame = fossbooks_proto::encode_frame(&env).map_err(|_| ())?;
        if tokio::time::timeout(Duration::from_secs(10), async {
            stream.write_all(&frame).await?;
            stream.flush().await
        })
        .await
        .map_or(true, |r| r.is_err())
        {
            self.shared_urd_stream = None;
            return Err(());
        }
        let mut lbuf = [0u8; 4];
        if tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut lbuf))
            .await
            .map_or(true, |r| r.is_err())
        {
            self.shared_urd_stream = None;
            return Err(());
        }
        let len = u32::from_le_bytes(lbuf) as usize;
        if len == 0 || len > fossbooks_proto::MAX_RPC_FRAME_BYTES {
            self.shared_urd_stream = None;
            return Err(());
        }
        let mut rbuf = vec![0u8; len];
        if tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut rbuf))
            .await
            .map_or(true, |r| r.is_err())
        {
            self.shared_urd_stream = None;
            return Err(());
        }
        serde_json::from_slice::<RpcResponse>(&rbuf).map_err(|_| {
            self.shared_urd_stream = None;
        })
    }

    async fn shared_urd_call(&mut self, payload: RpcRequest) -> Option<RpcResponse> {
        if self.shared_urd_tcp.trim().is_empty() {
            return None;
        }
        if let Ok(resp) = self.shared_urd_send_once(payload.clone()).await {
            return Some(resp);
        }
        self.shared_urd_stream = None;
        self.shared_urd_send_once(payload).await.ok()
    }

    fn ingest_cookies(&mut self, set_cookies: Vec<String>) {
        for raw in set_cookies {
            let pair = raw.split(';').next().unwrap_or("").trim();
            if let Some((k, v)) = pair.split_once('=') {
                let name = k.trim();
                let val = v.trim();
                if !name.is_empty() {
                    if val.is_empty() {
                        self.cookies.remove(name);
                    } else {
                        self.cookies.insert(name.to_string(), val.to_string());
                    }
                }
            }
        }
    }

    fn cookie_header(&self) -> Option<String> {
        if self.cookies.is_empty() {
            return None;
        }
        let s = self
            .cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        Some(s)
    }

    fn ensure_qbw_fallback(&mut self) -> Option<&QbwExtractedDataset> {
        if !self.qbw_fallback_attempted {
            self.qbw_fallback_attempted = true;
            let p = self.qbw_file_path.trim();
            if !p.is_empty() && std::path::Path::new(p).exists() {
                if let Ok(ds) = extract_qbw_dataset(std::path::Path::new(p)) {
                    self.qbw_fallback = Some(ds);
                }
            }
        }
        self.qbw_fallback.as_ref()
    }

    fn ensure_urd_store(&mut self) -> Result<&UrdStore, String> {
        if self.urd_store.is_none() {
            let root = urd_primary_dir()
                .ok_or_else(|| "LOCALAPPDATA not set for Urðarbrunnr primary store".to_string())?;
            let db_path = root.join("company.fbw");
            if !db_path.exists() {
                create_fresh_urd_company(
                    &root,
                    &self.company_display_name,
                    &format!("FOSSBooks {}", FOSSBOOKS_VERSION),
                    &self.actor,
                )
                .map_err(|e| format!("Init URD store: {e}"))?;
            }
            let master = load_or_create_master_key(&root.join("keys"))
                .map_err(|e| format!("URD master key: {e}"))?;
            let keys = DerivedKeys::from_master(&master).map_err(|e| format!("URD keys: {e}"))?;
            let store = UrdStore::open(&db_path, keys).map_err(|e| format!("Open URD: {e}"))?;
            if !self.qbw_users.is_empty() {
                let _ = store.sync_qbw_isys_users(&self.qbw_users, "qbw-user-sync");
            }
            self.urd_store = Some(store);
        }
        Ok(self.urd_store.as_ref().unwrap())
    }

    fn queue_outbox_if_enabled(
        &mut self,
        entity_kind: &str,
        ref_number: &str,
        summary: String,
        payload_json: String,
    ) {
        if self.write_mode != WriteMode::UrdPrimaryWithQbOutbox {
            return;
        }
        self.outbox.insert(
            0,
            QbWritebackItem {
                id: format!("wb-{}", uuid::Uuid::new_v4()),
                created_at: Utc::now(),
                entity_kind: entity_kind.into(),
                ref_number: ref_number.into(),
                summary,
                payload_json,
                status: QbWritebackStatus::Pending,
                last_error: None,
                synced_at: None,
            },
        );
        save_outbox_items(&self.outbox);
    }

    fn guard_state_response(&self) -> RpcResponse {
        let note = if self.read_only {
            format!(
                "Read-Only Vetting Guard active against {} (writes blocked)",
                self.base_url
            )
        } else {
            format!(
                "LIVE WRITES UNLOCKED against {} (use caution)",
                self.base_url
            )
        };
        RpcResponse::WriteGuardState {
            read_only: self.read_only,
            note,
        }
    }

    async fn ensure_token(&mut self) -> Result<String, String> {
        if let Some(t) = &self.session_token {
            return Ok(t.clone());
        }
        let cookie_hdr = self.cookie_header();
        let (code, body, set_cookies) = http_request_with_cookies(
            &self.host_port,
            "GET",
            "/api/session/token",
            None,
            cookie_hdr.as_deref(),
            None,
            Duration::from_secs(5),
        )
        .await?;
        self.ingest_cookies(set_cookies);
        if code != 200 {
            return Err(format!("HTTP {code} fetching /api/session/token"));
        }
        let v: Value = serde_json::from_str(&body)
            .map_err(|e| format!("Invalid session token JSON: {e}"))?;
        let tok = v
            .get("session_token")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Missing session_token field".to_string())?
            .to_string();
        self.session_token = Some(tok.clone());
        Ok(tok)
    }

    async fn api_get_json_timeout(&mut self, path: &str, timeout: Duration) -> Result<Value, String> {
        let tok = self.ensure_token().await?;
        let cookie_hdr = self.cookie_header();
        let (mut code, mut body, sc) = http_request_with_cookies(
            &self.host_port,
            "GET",
            path,
            Some(&tok),
            cookie_hdr.as_deref(),
            None,
            timeout,
        )
        .await?;
        self.ingest_cookies(sc);
        if code == 401 || code == 403 {
            self.session_token = None;
            let new_tok = self.ensure_token().await?;
            let ch = self.cookie_header();
            let retry = http_request_with_cookies(
                &self.host_port,
                "GET",
                path,
                Some(&new_tok),
                ch.as_deref(),
                None,
                timeout,
            )
            .await?;
            self.ingest_cookies(retry.2);
            code = retry.0;
            body = retry.1;
        }
        if code != 200 {
            return Err(format!("HTTP {code} GET {path}: {body}"));
        }
        serde_json::from_str(&body).map_err(|e| format!("JSON parse error on {path}: {e}"))
    }

    async fn api_get_json(&mut self, path: &str) -> Result<Value, String> {
        self.api_get_json_timeout(path, Duration::from_secs(18)).await
    }

    async fn api_post_json(&mut self, path: &str, json_body: &str) -> Result<(u16, String), String> {
        let tok = self.ensure_token().await?;
        let cookie_hdr = self.cookie_header();
        let (mut code, mut body, sc) = http_request_with_cookies(
            &self.host_port,
            "POST",
            path,
            Some(&tok),
            cookie_hdr.as_deref(),
            Some(json_body),
            Duration::from_secs(12),
        )
        .await?;
        self.ingest_cookies(sc);
        if code == 401 || code == 403 {
            self.session_token = None;
            let new_tok = self.ensure_token().await?;
            let ch = self.cookie_header();
            let retry = http_request_with_cookies(
                &self.host_port,
                "POST",
                path,
                Some(&new_tok),
                ch.as_deref(),
                Some(json_body),
                Duration::from_secs(12),
            )
            .await?;
            self.ingest_cookies(retry.2);
            code = retry.0;
            body = retry.1;
        }
        Ok((code, body))
    }

    async fn ensure_directory_contacts(&mut self) -> Vec<Value> {
        if let Some(cached) = &self.dir_contacts_cache {
            return cached.clone();
        }
        for _attempt in 0..2 {
            if let Ok(v) = self
                .api_get_json_timeout("/api/directory", Duration::from_secs(60))
                .await
            {
                if let Some(counts) = v.get("counts") {
                    self.cust_count = counts
                        .get("customers")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(self.cust_count);
                    self.vendor_count = counts
                        .get("vendors")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(self.vendor_count);
                }
                if let Some(arr) = v.get("contacts").and_then(|x| x.as_array()) {
                    if !arr.is_empty() {
                        let list = arr.clone();
                        self.dir_contacts_cache = Some(list.clone());
                        return list;
                    }
                }
            }
        }
        Vec::new()
    }

    fn build_provenance_response(&self) -> RpcResponse {
        let summary = format!(
            "Reads come from Urðarbrunnr encrypted mirror + live QB status probes via {} (writes {})",
            self.base_url,
            if self.read_only { "BLOCKED by Read-Only Vetting Guard" } else { "UNLOCKED" }
        );
        let entries = vec![
            DataSourceEntry {
                entity: "GL Accounts & Balances".into(),
                endpoint: format!("{}/api/owner/metrics", self.base_url),
                origin: DataSourceOrigin::UrdMirror,
                row_count: self.accounts_total,
                freshness: "Live Urðarbrunnr Rollup".into(),
                notes: "Aggregated GL balances synced from legacy company file".into(),
            },
            DataSourceEntry {
                entity: "Customers & Balances".into(),
                endpoint: format!("{}/api/directory + /api/customer-profiles", self.base_url),
                origin: DataSourceOrigin::UrdMirror,
                row_count: self.cust_count,
                freshness: "Synced Mirror".into(),
                notes: "Balances, terms, addresses, sales reps, and phone/email".into(),
            },
            DataSourceEntry {
                entity: "Vendors".into(),
                endpoint: format!("{}/api/directory?type=vendor", self.base_url),
                origin: DataSourceOrigin::UrdMirror,
                row_count: self.vendor_count,
                freshness: "Synced Mirror".into(),
                notes: "Supplier contacts, billing terms, and status".into(),
            },
            DataSourceEntry {
                entity: "Items & Inventory Stock".into(),
                endpoint: format!("{}/api/inventory", self.base_url),
                origin: DataSourceOrigin::UrdMirror,
                row_count: self.item_count,
                freshness: "Synced Mirror".into(),
                notes: "SKUs, UOM, base prices, cost basis, on-hand qty".into(),
            },
            DataSourceEntry {
                entity: "Orders / Recent Invoices".into(),
                endpoint: format!("{}/api/orders", self.base_url),
                origin: DataSourceOrigin::UrdMirror,
                row_count: self.order_total,
                freshness: "Live Pipeline Ledger".into(),
                notes: "Synced order pipeline & matched invoice refs".into(),
            },
            DataSourceEntry {
                entity: "Invoice Line Items (QBXML)".into(),
                endpoint: format!("{}/api/qb/mirror/invoice", self.base_url),
                origin: DataSourceOrigin::UrdMirror,
                row_count: self
                    .entity_counts
                    .get("invoice")
                    .copied()
                    .unwrap_or(self.order_total),
                freshness: "Full Historical Mirror".into(),
                notes: "Every InvoiceLineRet (item, qty, UOM, rate, amount) read-on-demand".into(),
            },
            DataSourceEntry {
                entity: "Active .QBW Company Sessions".into(),
                endpoint: format!("{}/api/qbmux/status + /api/qb/activity", self.base_url),
                origin: DataSourceOrigin::QbLiveFile,
                row_count: 1,
                freshness: "Real-Time Host Probe".into(),
                notes: "Live RDS winsta0/QBDBMgrN presence and external sync connector telemetry".into(),
            },
            DataSourceEntry {
                entity: "Transaction Writes (Invoice/SO)".into(),
                endpoint: format!("{}/api/orders/push", self.base_url),
                origin: if self.read_only {
                    DataSourceOrigin::BlockedGuard
                } else {
                    DataSourceOrigin::BothUrdAndQb
                },
                row_count: 0,
                freshness: if self.read_only { "Blocked" } else { "Armed" }.into(),
                notes: if self.read_only {
                    "Read-Only Vetting Guard active: zero HTTP writes leave this PC".into()
                } else {
                    "Unlocked: dispatches via Piparr QBMux / svcctl".into()
                },
            },
        ];
        RpcResponse::DataProvenance { summary, entries }
    }

    async fn build_directory_users_response(&mut self) -> RpcResponse {
        let mut qb_users: BTreeMap<String, DirectoryUser> = BTreeMap::new();

        // 1. Live QB company file users from qbmux/status
        if let Ok(qbm) = self.api_get_json("/api/qbmux/status").await {
            let ws_default = qbm
                .get("target_workstation")
                .and_then(|x| x.as_str())
                .unwrap_or("RDS-HOST");
            if let Some(arr) = qbm.get("active_sessions").and_then(|x| x.as_array()) {
                for s in arr {
                    let user = val_str(s, "user_name");
                    if user.is_empty() {
                        continue;
                    }
                    let client = val_str(s, "client_name");
                    let ws = if client.is_empty() {
                        ws_default.to_string()
                    } else {
                        client
                    };
                    let key = user.to_ascii_lowercase();
                    qb_users.insert(
                        key.clone(),
                        DirectoryUser {
                            id: format!("qb-user-{key}"),
                            display_name: prettify_username(&user),
                            sam_account: user.clone(),
                            upn_email: String::new(),
                            qb_username: user.clone(),
                            rep_initials: compute_initials(&prettify_username(&user)),
                            phone: String::new(),
                            department: "Legacy Accounting".into(),
                            title: "Active .QBW Session".into(),
                            workstation: ws,
                            sources: vec![IdentitySource::QuickBooks],
                            is_active: true,
                            is_sales_rep: false,
                            can_email_invoices: true,
                        },
                    );
                }
            }
        }

        // 2. Staff logged via Cloudflare Access / RDP activity
        if let Ok(act) = self.api_get_json("/api/qb/activity").await {
            if let Some(evts) = act
                .get("rdp")
                .and_then(|r| r.get("events_7d"))
                .and_then(|e| e.as_array())
            {
                for ev in evts {
                    let email = val_str(ev, "user");
                    if email.is_empty() || !email.contains('@') {
                        continue;
                    }
                    let sam = email.split('@').next().unwrap_or("").to_string();
                    let key = sam.to_ascii_lowercase();
                    let label = val_str(ev, "target_label");
                    qb_users.entry(key.clone()).or_insert_with(|| {
                        let disp = prettify_username(&sam);
                        DirectoryUser {
                            id: format!("qb-rdp-{key}"),
                            display_name: disp.clone(),
                            sam_account: sam.clone(),
                            upn_email: email.clone(),
                            qb_username: sam,
                            rep_initials: compute_initials(&disp),
                            phone: String::new(),
                            department: "Live Bridge".into(),
                            title: if label.is_empty() {
                                "QB / RDS User".into()
                            } else {
                                format!("QB Access ({label})")
                            },
                            workstation: label,
                            sources: vec![IdentitySource::QuickBooks],
                            is_active: true,
                            is_sales_rep: false,
                            can_email_invoices: true,
                        }
                    });
                }
            }
        }

        // 3. Sales Reps seen in Customer Profiles (kept distinct unless initials already matched)
        for rep in &self.sales_reps {
            let trimmed = rep.trim();
            if trimmed.is_empty() {
                continue;
            }
            let already_matched = qb_users
                .values()
                .any(|u| u.rep_initials.eq_ignore_ascii_case(trimmed));
            if !already_matched {
                let key = format!("rep-{}", trimmed.to_ascii_lowercase());
                qb_users.entry(key).or_insert_with(|| DirectoryUser {
                    id: format!("qb-rep-{trimmed}"),
                    display_name: format!("Sales Rep {trimmed}"),
                    sam_account: String::new(),
                    upn_email: String::new(),
                    qb_username: trimmed.to_string(),
                    rep_initials: trimmed.to_string(),
                    phone: String::new(),
                    department: "Sales".into(),
                    title: "QB Sales Rep Code".into(),
                    workstation: String::new(),
                    sources: vec![IdentitySource::QuickBooks],
                    is_active: true,
                    is_sales_rep: true,
                    can_email_invoices: false,
                });
            }
        }

        let qb_vec: Vec<DirectoryUser> = qb_users.into_values().collect();
        let qb_count = qb_vec.len();
        let ad_count = self.ad_users_cache.len();
        let entra_count = self.entra_users_cache.len();
        let merged = directory_sync::merge_directory_users(
            qb_vec,
            self.ad_users_cache.clone(),
            self.entra_users_cache.clone(),
        );
        let merged_count = merged.len();

        RpcResponse::DirectoryUsers {
            users: merged,
            status: DirectorySyncStatus {
                last_sync_at: Some(Utc::now()),
                qb_count,
                ad_count,
                entra_count,
                merged_count,
                note: self.last_dir_note.clone(),
            },
        }
    }

    async fn handle_request(&mut self, req: RpcRequest) -> Vec<RpcResponse> {
        match req {
            RpcRequest::Ping | RpcRequest::Heartbeat { .. } => vec![
                RpcResponse::Pong {
                    server_version: format!("Piparr URD + QB Live ({})", self.base_url),
                },
                self.guard_state_response(),
            ],
            RpcRequest::GetMetrics => {
                if let Ok(st) = self.api_get_json("/api/status").await {
                    if let Some(cf) = st.get("company_file").and_then(|v| v.as_str()) {
                        self.company_file = cf.to_string();
                    }
                    if let Some(n) = st.get("accounts_total").and_then(|v| v.as_u64()) {
                        self.accounts_total = n;
                    }
                    let jobs = st
                        .get("total_jobs_processed")
                        .and_then(|v| v.as_u64())
                        .or_else(|| st.get("total_orders_injected").and_then(|v| v.as_u64()))
                        .unwrap_or(0);
                    if jobs > 0 {
                        self.batches_ingested = jobs;
                    }
                    let errs = st.get("total_errors").and_then(|v| v.as_u64()).unwrap_or(0);
                    self.total_ingested_rows = jobs.saturating_add(errs);
                }
                let urd_metrics = if let Some(RpcResponse::Metrics(m)) =
                    self.shared_urd_call(RpcRequest::GetMetrics).await
                {
                    Some(m)
                } else if urd_primary_dir()
                    .map(|p| p.join("company.fbw").exists())
                    .unwrap_or(false)
                {
                    self.ensure_urd_store()
                        .ok()
                        .and_then(|s| s.metrics().ok())
                        .map(|m| StoreMetricsDto {
                            company_name: m.company_name,
                            edition: m.edition,
                            account_count: m.account_count,
                            customer_count: m.customer_count,
                            vendor_count: m.vendor_count,
                            item_count: m.item_count,
                            invoice_count: m.invoice_count,
                            sales_order_count: m.sales_order_count,
                            purchase_order_count: m.purchase_order_count,
                            journal_seq: m.journal_seq,
                            audit_seq: m.audit_seq,
                            file_bytes: m.file_bytes,
                        })
                } else {
                    None
                };
                let metrics = StoreMetricsDto {
                    company_name: self.company_display_name.clone(),
                    edition: format!("FOSSBooks {} Live QB + URD", FOSSBOOKS_VERSION),
                    account_count: self
                        .accounts_total
                        .max(self.entity_counts.get("account").copied().unwrap_or(0))
                        .max(urd_metrics.as_ref().map(|m| m.account_count).unwrap_or(0)),
                    customer_count: self
                        .cust_count
                        .max(urd_metrics.as_ref().map(|m| m.customer_count).unwrap_or(0)),
                    vendor_count: self
                        .vendor_count
                        .max(urd_metrics.as_ref().map(|m| m.vendor_count).unwrap_or(0)),
                    item_count: self
                        .item_count
                        .max(urd_metrics.as_ref().map(|m| m.item_count).unwrap_or(0)),
                    invoice_count: self
                        .order_total
                        .max(urd_metrics.as_ref().map(|m| m.invoice_count).unwrap_or(0)),
                    sales_order_count: urd_metrics.as_ref().map(|m| m.sales_order_count).unwrap_or(0),
                    purchase_order_count: urd_metrics
                        .as_ref()
                        .map(|m| m.purchase_order_count)
                        .unwrap_or(0),
                    journal_seq: urd_metrics
                        .as_ref()
                        .map(|m| m.journal_seq)
                        .filter(|&n| n > 0)
                        .unwrap_or(self.batches_ingested),
                    audit_seq: urd_metrics
                        .as_ref()
                        .map(|m| m.audit_seq)
                        .filter(|&n| n > 0)
                        .unwrap_or(self.total_ingested_rows),
                    file_bytes: urd_metrics.as_ref().map(|m| m.file_bytes).unwrap_or(0),
                };
                vec![
                    RpcResponse::Metrics(metrics),
                    RpcResponse::LiveUrdStats {
                        company_file: self.company_file.clone(),
                        endpoint: self.base_url.clone(),
                        entity_counts: self.entity_counts.clone(),
                    },
                    self.build_provenance_response(),
                ]
            }
            RpcRequest::ListSessions => {
                let mut sessions = Vec::new();
                if let Ok(v) = self.api_get_json("/api/qbmux/status").await {
                    let ws_default = v
                        .get("target_workstation")
                        .and_then(|x| x.as_str())
                        .unwrap_or("RDS-HOST");
                    if let Some(arr) = v.get("active_sessions").and_then(|x| x.as_array()) {
                        for s in arr {
                            let sid = s.get("session_id").and_then(|x| x.as_u64()).unwrap_or(0);
                            let user = val_str(s, "user_name");
                            let client_name = val_str(s, "client_name");
                            let ws = if client_name.is_empty() {
                                ws_default.to_string()
                            } else {
                                client_name
                            };
                            let state = s.get("state").and_then(|x| x.as_str()).unwrap_or("Active");
                            let qb_state = s
                                .get("qb_state")
                                .and_then(|x| x.as_str())
                                .unwrap_or("company_open");
                            sessions.push(SessionInfo {
                                session_id: format!("qbmux-{sid}"),
                                username: if user.is_empty() {
                                    "qb-user".into()
                                } else {
                                    user
                                },
                                workstation: ws,
                                transport: ClientTransportKind::PiparrLiveVpn,
                                active_view: format!("{state} ({qb_state})"),
                                last_seen: Utc::now(),
                                role: SessionRole::QbLiveFileUser,
                                source_detail: format!("RDS Session {sid} on {ws_default}"),
                            });
                        }
                    }
                }
                if let Ok(act) = self.api_get_json("/api/qb/activity").await {
                    if let Some(conn) = act.get("connectors") {
                        if let Some(label) = conn.get("label").and_then(|x| x.as_str()) {
                            let acct = conn
                                .get("accounts")
                                .and_then(|x| x.as_array())
                                .and_then(|a| a.first())
                                .and_then(|x| x.as_str())
                                .unwrap_or(label);
                            let ip = conn
                                .get("ips")
                                .and_then(|x| x.as_array())
                                .and_then(|a| a.first())
                                .and_then(|x| x.as_str())
                                .unwrap_or("connector");
                            sessions.push(SessionInfo {
                                session_id: "connector-sync".into(),
                                username: acct.to_string(),
                                workstation: ip.to_string(),
                                transport: ClientTransportKind::PiparrLiveVpn,
                                active_view: "QBDBMgrN Sync Connector".into(),
                                last_seen: Utc::now(),
                                role: SessionRole::ExternalConnector,
                                source_detail: conn
                                    .get("vlan")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("Connector")
                                    .to_string(),
                            });
                        }
                    }
                }
                // Represent this FOSSBooks desktop process accurately — NOT as signed into .QBW
                sessions.push(SessionInfo {
                    session_id: self.session_id.clone(),
                    username: self.actor.clone(),
                    workstation: std::env::var("COMPUTERNAME")
                        .unwrap_or_else(|_| "ADMIN-VPN".into()),
                    transport: ClientTransportKind::PiparrLiveVpn,
                    active_view: if self.read_only {
                        "Read-Only Vetting (Not in .QBW)".into()
                    } else {
                        "R/W Armed via Piparr API (Not in .QBW)".into()
                    },
                    last_seen: Utc::now(),
                    role: if self.read_only {
                        SessionRole::FossBooksReadOnlyViewer
                    } else {
                        SessionRole::FossBooksUser
                    },
                    source_detail: format!("VPN client reading Piparr mirror ({})", self.base_url),
                });
                vec![RpcResponse::Sessions(sessions), self.build_provenance_response()]
            }
            RpcRequest::ListAccounts => match self.api_get_json("/api/owner/metrics").await {
                Ok(v) => {
                    let mut out = Vec::new();
                    if let Some(arr) = v
                        .get("metrics")
                        .and_then(|m| m.get("accounts"))
                        .and_then(|a| a.as_array())
                    {
                        for (idx, item) in arr.iter().enumerate() {
                            let name = val_str(item, "name");
                            if name.is_empty() {
                                continue;
                            }
                            let ty_str = item
                                .get("type")
                                .and_then(|x| x.as_str())
                                .unwrap_or("OtherAsset");
                            let bal = item.get("balance").and_then(|x| x.as_f64()).unwrap_or(0.0);
                            out.push(Account {
                                list_id: format!("acct-live-{idx}"),
                                edit_sequence: 1,
                                account_number: String::new(),
                                name: name.clone(),
                                full_name: name,
                                account_type: map_account_type(ty_str),
                                description: ty_str.to_string(),
                                balance: Money((bal * 100.0).round() as i64),
                                is_active: true,
                            });
                        }
                    }
                    if out.is_empty() {
                        if let Some(ds) = self.ensure_qbw_fallback() {
                            out = ds.accounts.clone();
                        }
                    }
                    self.accounts_total = out.len() as u64;
                    vec![RpcResponse::Accounts(out)]
                }
                Err(_) => {
                    let mut out = self
                        .ensure_qbw_fallback()
                        .map(|ds| ds.accounts.clone())
                        .unwrap_or_default();
                    if out.is_empty() && !self.shared_urd_tcp.is_empty() {
                        if let Some(RpcResponse::Accounts(accts)) =
                            self.shared_urd_call(RpcRequest::ListAccounts).await
                        {
                            out = accts;
                        }
                    }
                    if out.is_empty() {
                        if let Ok(s) = self.ensure_urd_store() {
                            out = s.list_accounts().unwrap_or_default();
                        }
                    }
                    self.accounts_total = out.len() as u64;
                    vec![RpcResponse::Accounts(out)]
                }
            },
            RpcRequest::ListCustomers(page) => {
                let dir_contacts = self.ensure_directory_contacts().await;
                let mut by_key: BTreeMap<String, Customer> = BTreeMap::new();

                // Seed from /api/directory (includes balance & active status across 2220 customers)
                for dc in &dir_contacts {
                    if !val_str(dc, "type").eq_ignore_ascii_case("customer") {
                        continue;
                    }
                    let c = customer_from_directory(dc);
                    by_key.insert(c.name.to_ascii_lowercase(), c);
                }

                // Enrich with /api/customer-profiles (list_id, split bill address, sales_rep)
                if let Ok(v) = self.api_get_json("/api/customer-profiles").await {
                    if let Some(obj) = v.as_object() {
                        for (key_name, prof) in obj {
                            let prof_c = customer_from_profile(key_name, prof);
                            if !prof_c.sales_rep.is_empty() {
                                self.sales_reps.insert(prof_c.sales_rep.clone());
                            }
                            let k = prof_c.name.to_ascii_lowercase();
                            if let Some(existing) = by_key.get_mut(&k) {
                                existing.list_id = prof_c.list_id;
                                if existing.balance.cents() == 0 && prof_c.balance.cents() != 0 {
                                    existing.balance = prof_c.balance;
                                }
                                if !prof_c.bill_address.city.is_empty() {
                                    existing.bill_address = prof_c.bill_address;
                                    existing.ship_address = prof_c.ship_address;
                                }
                                if !prof_c.sales_rep.is_empty() {
                                    existing.sales_rep = prof_c.sales_rep;
                                }
                                if existing.terms_name.is_empty() {
                                    existing.terms_name = prof_c.terms_name;
                                }
                                if existing.phone.is_empty() {
                                    existing.phone = prof_c.phone;
                                }
                                if existing.email.is_empty() {
                                    existing.email = prof_c.email;
                                }
                            } else {
                                by_key.insert(k, prof_c);
                            }
                        }
                    }
                }

                let mut all: Vec<Customer> = by_key.into_values().collect();
                if all.is_empty() {
                    if let Some(ds) = self.ensure_qbw_fallback() {
                        all = ds.customers.clone();
                    }
                }
                // Merge URD-created/edited customers from shared URD server or local URD store
                let urd_custs = if let Some(RpcResponse::Customers(p)) = self
                    .shared_urd_call(RpcRequest::ListCustomers(fossbooks_core::PageRequest {
                        offset: 0,
                        limit: 5000,
                    }))
                    .await
                {
                    p.items
                } else if let Some(s) = self.urd_store.as_ref() {
                    s.list_customers(fossbooks_core::PageRequest { offset: 0, limit: 5000 })
                        .map(|p| p.items)
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                if !urd_custs.is_empty() {
                    let mut idx_by_name: BTreeMap<String, usize> = BTreeMap::new();
                    for (i, c) in all.iter().enumerate() {
                        idx_by_name.insert(c.name.to_ascii_lowercase(), i);
                    }
                    for uc in urd_custs {
                        let k = uc.name.to_ascii_lowercase();
                        if let std::collections::btree_map::Entry::Vacant(e) = idx_by_name.entry(k) {
                            e.insert(all.len());
                            all.push(uc);
                        }
                    }
                }
                let mut cache_id = BTreeMap::new();
                let mut cache_name = BTreeMap::new();
                for c in &all {
                    cache_id.insert(c.list_id.clone(), c.clone());
                    cache_name.insert(c.name.to_ascii_lowercase(), c.clone());
                }
                self.customers_by_id = cache_id;
                self.customers_by_name = cache_name;
                self.cust_count = all.len() as u64;

                all.sort_by(|a, b| {
                    b.balance
                        .cents()
                        .cmp(&a.balance.cents())
                        .then_with(|| a.name.cmp(&b.name))
                });
                vec![RpcResponse::Customers(PageResponse::paginate(all, page))]
            }
            RpcRequest::ListVendors(page) => {
                let dir_contacts = self.ensure_directory_contacts().await;
                let mut all: Vec<Vendor> = dir_contacts
                    .iter()
                    .filter(|c| val_str(c, "type").eq_ignore_ascii_case("vendor"))
                    .enumerate()
                    .map(|(i, c)| vendor_from_directory(i, c))
                    .collect();
                if all.is_empty() {
                    if let Some(ds) = self.ensure_qbw_fallback() {
                        all = ds.vendors.clone();
                    }
                }
                all.sort_by(|a, b| a.name.cmp(&b.name));
                self.vendor_count = all.len() as u64;
                vec![RpcResponse::Vendors(PageResponse::paginate(all, page))]
            }
            RpcRequest::ListItems(page) => {
                match self.api_get_json("/api/inventory?limit=1000&offset=0").await {
                    Ok(v) => {
                        self.item_count = v
                            .get("total")
                            .and_then(|x| x.as_u64())
                            .unwrap_or(self.item_count);
                        let mut all = Vec::new();
                        if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
                            for (idx, it) in arr.iter().enumerate() {
                                all.push(item_from_json(idx, it));
                            }
                        }
                        if all.is_empty() {
                            if let Some(ds) = self.ensure_qbw_fallback() {
                                all = ds.items.clone();
                            }
                        }
                        if self.item_count == 0 {
                            self.item_count = all.len() as u64;
                        }
                        vec![RpcResponse::Items(PageResponse::paginate(all, page))]
                    }
                    Err(e) => {
                        if let Some(ds) = self.ensure_qbw_fallback() {
                            let all = ds.items.clone();
                            self.item_count = all.len() as u64;
                            vec![RpcResponse::Items(PageResponse::paginate(all, page))]
                        } else {
                            vec![RpcResponse::Error {
                                code: 502,
                                message: e,
                            }]
                        }
                    }
                }
            }
            RpcRequest::ListInvoices(page) => {
                let mut all = match self.api_get_json("/api/orders?limit=250").await {
                    Ok(v) => {
                        self.order_total = v
                            .get("total")
                            .and_then(|x| x.as_u64())
                            .unwrap_or(self.order_total);
                        let mut list = Vec::new();
                        if let Some(arr) = v.get("orders").and_then(|x| x.as_array()) {
                            for o in arr {
                                list.push(invoice_from_order_json(o));
                            }
                        }
                        if list.is_empty() {
                            if let Some(ds) = self.ensure_qbw_fallback() {
                                list = ds.invoices.clone();
                            }
                        }
                        list
                    }
                    Err(e) => {
                        if let Some(ds) = self.ensure_qbw_fallback() {
                            let list = ds.invoices.clone();
                            self.order_total = list.len() as u64;
                            list
                        } else if let Some(RpcResponse::Invoices(p)) = self
                            .shared_urd_call(RpcRequest::ListInvoices(page))
                            .await
                        {
                            self.order_total = p.total as u64;
                            p.items
                        } else {
                            return vec![RpcResponse::Error {
                                code: 502,
                                message: e,
                            }];
                        }
                    }
                };
                // Merge URD-posted invoices so newly posted invoices appear immediately
                let urd_invs = if let Some(RpcResponse::Invoices(p)) = self
                    .shared_urd_call(RpcRequest::ListInvoices(fossbooks_core::PageRequest {
                        offset: 0,
                        limit: 500,
                    }))
                    .await
                {
                    p.items
                } else if let Some(s) = self.urd_store.as_ref() {
                    s.list_invoices(fossbooks_core::PageRequest { offset: 0, limit: 500 })
                        .map(|p| p.items)
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                if !urd_invs.is_empty() {
                    let mut existing_refs: BTreeSet<String> = all
                        .iter()
                        .map(|i| i.header.ref_number.to_ascii_lowercase())
                        .collect();
                    let mut prepend = Vec::new();
                    for ui in urd_invs {
                        let k = ui.header.ref_number.to_ascii_lowercase();
                        if existing_refs.insert(k) {
                            prepend.push(ui);
                        }
                    }
                    if !prepend.is_empty() {
                        prepend.extend(all);
                        all = prepend;
                        self.order_total = self.order_total.max(all.len() as u64);
                    }
                }
                self.orders_cache = all.clone();
                vec![RpcResponse::Invoices(PageResponse::paginate(all, page))]
            }
            RpcRequest::GetCustomerTxns { customer_id } => {
                if self.orders_cache.is_empty() {
                    if let Ok(v) = self.api_get_json("/api/orders?limit=250").await {
                        self.order_total = v
                            .get("total")
                            .and_then(|x| x.as_u64())
                            .unwrap_or(self.order_total);
                        if let Some(arr) = v.get("orders").and_then(|x| x.as_array()) {
                            self.orders_cache = arr.iter().map(invoice_from_order_json).collect();
                        }
                    }
                }
                let cust_name = self
                    .customers_by_id
                    .get(&customer_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| customer_id.clone());
                let needle = cust_name.trim().to_ascii_lowercase();
                let mut txns: Vec<TxnSummary> = self
                    .orders_cache
                    .iter()
                    .filter(|inv| {
                        inv.header.entity_id == customer_id
                            || (!needle.is_empty()
                                && inv.header.entity_name.trim().to_ascii_lowercase() == needle)
                    })
                    .map(|inv| TxnSummary {
                        txn_id: inv.header.txn_id.clone(),
                        kind: TxnKind::Invoice,
                        ref_number: inv.header.ref_number.clone(),
                        txn_date: inv.header.txn_date,
                        entity_id: customer_id.clone(),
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
                txns.sort_by_key(|a| std::cmp::Reverse(a.txn_date));
                vec![RpcResponse::CustomerTxns(txns)]
            }
            RpcRequest::FetchInvoiceDetail { .. } => Vec::new(),
            RpcRequest::ListSalesOrders(page) => {
                if let Some(RpcResponse::SalesOrders(r)) = self
                    .shared_urd_call(RpcRequest::ListSalesOrders(page))
                    .await
                {
                    return vec![RpcResponse::SalesOrders(r)];
                }
                let exists = urd_primary_dir()
                    .map(|p| p.join("company.fbw").exists())
                    .unwrap_or(false);
                if exists {
                    if let Ok(s) = self.ensure_urd_store() {
                        if let Ok(res) = s.list_sales_orders(page) {
                            return vec![RpcResponse::SalesOrders(res)];
                        }
                    }
                }
                vec![RpcResponse::SalesOrders(PageResponse::paginate(
                    Vec::new(),
                    page,
                ))]
            }
            RpcRequest::ListPurchaseOrders(page) => {
                if let Some(RpcResponse::PurchaseOrders(r)) = self
                    .shared_urd_call(RpcRequest::ListPurchaseOrders(page))
                    .await
                {
                    return vec![RpcResponse::PurchaseOrders(r)];
                }
                let exists = urd_primary_dir()
                    .map(|p| p.join("company.fbw").exists())
                    .unwrap_or(false);
                if exists {
                    if let Ok(s) = self.ensure_urd_store() {
                        if let Ok(res) = s.list_purchase_orders(page) {
                            return vec![RpcResponse::PurchaseOrders(res)];
                        }
                    }
                }
                vec![RpcResponse::PurchaseOrders(PageResponse::paginate(
                    Vec::new(),
                    page,
                ))]
            }
            RpcRequest::ListBills(page) => {
                if let Some(RpcResponse::Bills(r)) = self
                    .shared_urd_call(RpcRequest::ListBills(page))
                    .await
                {
                    return vec![RpcResponse::Bills(r)];
                }
                let exists = urd_primary_dir()
                    .map(|p| p.join("company.fbw").exists())
                    .unwrap_or(false);
                if exists {
                    if let Ok(s) = self.ensure_urd_store() {
                        if let Ok(res) = s.list_bills(page) {
                            return vec![RpcResponse::Bills(res)];
                        }
                    }
                }
                vec![RpcResponse::Bills(PageResponse::paginate(Vec::new(), page))]
            }
            RpcRequest::GetAccountRegister { account_id } => {
                let mut entries: Vec<RegisterEntry> = Vec::new();
                if let Some(RpcResponse::AccountRegister { entries: e, .. }) = self
                    .shared_urd_call(RpcRequest::GetAccountRegister {
                        account_id: account_id.clone(),
                    })
                    .await
                {
                    entries = e;
                }
                if entries.is_empty() {
                    let exists = urd_primary_dir()
                        .map(|p| p.join("company.fbw").exists())
                        .unwrap_or(false);
                    if exists {
                        if let Ok(s) = self.ensure_urd_store() {
                            if let Ok(e) = s.get_account_register(&account_id) {
                                entries = e;
                            }
                        }
                    }
                }
                if entries.is_empty() && account_id.to_ascii_lowercase().contains("receiv") {
                    let mut run = 0i64;
                    for inv in self.orders_cache.iter().take(40).rev() {
                        run += inv.total.cents();
                        entries.push(RegisterEntry {
                            txn_id: inv.header.txn_id.clone(),
                            txn_date: inv.header.txn_date,
                            txn_kind: TxnKind::Invoice,
                            ref_number: inv.header.ref_number.clone(),
                            payee: inv.header.entity_name.clone(),
                            memo: inv.header.terms_name.clone(),
                            debit: inv.total,
                            credit: Money::ZERO,
                            running_balance: Money(run),
                        });
                    }
                }
                vec![RpcResponse::AccountRegister { account_id, entries }]
            }
            RpcRequest::ListLookups => {
                let employees = self
                    .sales_reps
                    .iter()
                    .enumerate()
                    .map(|(i, rep)| Employee {
                        list_id: format!("emp-rep-{i}"),
                        edit_sequence: 1,
                        name: rep.clone(),
                        initials: rep.chars().take(3).collect(),
                        phone: String::new(),
                        email: String::new(),
                        is_sales_rep: true,
                        is_active: true,
                    })
                    .collect();
                let bundle = LookupsBundle {
                    terms: vec![
                        Terms {
                            list_id: "t-cod".into(),
                            name: "C.O.D.".into(),
                            net_days: 0,
                            discount_pct_bps: 0,
                            discount_days: 0,
                            is_active: true,
                        },
                        Terms {
                            list_id: "t-7".into(),
                            name: "Net 7".into(),
                            net_days: 7,
                            discount_pct_bps: 0,
                            discount_days: 0,
                            is_active: true,
                        },
                        Terms {
                            list_id: "t-14".into(),
                            name: "Net 14".into(),
                            net_days: 14,
                            discount_pct_bps: 0,
                            discount_days: 0,
                            is_active: true,
                        },
                        Terms {
                            list_id: "t-30".into(),
                            name: "Net 30".into(),
                            net_days: 30,
                            discount_pct_bps: 0,
                            discount_days: 0,
                            is_active: true,
                        },
                    ],
                    price_levels: Vec::new(),
                    tax_codes: Vec::new(),
                    classes: vec![
                        Class {
                            list_id: "cls-wholesale".into(),
                            name: "Wholesale".into(),
                            full_name: "Wholesale".into(),
                            is_active: true,
                        },
                        Class {
                            list_id: "cls-produce".into(),
                            name: "Produce".into(),
                            full_name: "Produce".into(),
                            is_active: true,
                        },
                    ],
                    sites: vec![InventorySite {
                        list_id: "site-main".into(),
                        name: "Main Warehouse".into(),
                        description: "Primary Inventory Location".into(),
                        is_active: true,
                    }],
                    employees,
                };
                vec![RpcResponse::Lookups(bundle)]
            }
            RpcRequest::ListDirectoryUsers => {
                vec![self.build_directory_users_response().await]
            }
            RpcRequest::GetDirectoryConfig => {
                vec![RpcResponse::DirectoryConfigState(self.dir_cfg.clone())]
            }
            RpcRequest::SaveDirectoryConfig(cfg) => {
                self.dir_cfg = cfg.clone();
                if let Err(e) = directory_sync::save_directory_config(&cfg) {
                    self.last_dir_note = format!("Save config error: {e}");
                } else {
                    self.last_dir_note = "Saved Local AD / Entra ID config".into();
                }
                vec![
                    RpcResponse::DirectoryConfigState(self.dir_cfg.clone()),
                    self.build_directory_users_response().await,
                ]
            }
            RpcRequest::SyncDirectory {
                sync_ad,
                sync_entra,
            } => {
                let mut notes = Vec::new();
                if sync_ad {
                    match directory_sync::sync_local_ad(&self.dir_cfg) {
                        Ok(list) => {
                            notes.push(format!("AD: {} users", list.len()));
                            self.ad_users_cache = list;
                        }
                        Err(e) => notes.push(format!("AD skipped ({e})")),
                    }
                }
                if sync_entra {
                    match directory_sync::sync_entra_id(&self.dir_cfg) {
                        Ok(list) => {
                            notes.push(format!("Entra/M365: {} users", list.len()));
                            self.entra_users_cache = list;
                        }
                        Err(e) => notes.push(format!("Entra skipped ({e})")),
                    }
                }
                if !notes.is_empty() {
                    self.last_dir_note = notes.join(" | ");
                }
                vec![self.build_directory_users_response().await]
            }
            RpcRequest::ListChatMessages => {
                if let Some(RpcResponse::ChatMessages(msgs)) =
                    self.shared_urd_call(RpcRequest::ListChatMessages).await
                {
                    self.chat_messages = msgs.clone();
                    return vec![RpcResponse::ChatMessages(msgs)];
                }
                vec![RpcResponse::ChatMessages(self.chat_messages.clone())]
            }
            RpcRequest::SendChatMessage {
                channel,
                to_user,
                body,
                attachment,
            } => {
                if let Some(RpcResponse::ChatMessages(msgs)) = self
                    .shared_urd_call(RpcRequest::SendChatMessage {
                        channel: channel.clone(),
                        to_user: to_user.clone(),
                        body: body.clone(),
                        attachment: attachment.clone(),
                    })
                    .await
                {
                    self.chat_messages = msgs.clone();
                    return vec![RpcResponse::ChatMessages(msgs)];
                }
                let id = format!("msg-{}-{}", Utc::now().timestamp_millis(), self.chat_messages.len() + 1);
                self.chat_messages.push(ChatMessage {
                    id,
                    timestamp: Utc::now(),
                    channel,
                    from_user: self.actor.clone(),
                    to_user,
                    body,
                    attachment,
                });
                save_collab_messages(&self.chat_messages);
                vec![RpcResponse::ChatMessages(self.chat_messages.clone())]
            }
            RpcRequest::ClaimHandoff { message_id } => {
                if let Some(RpcResponse::ChatMessages(msgs)) = self
                    .shared_urd_call(RpcRequest::ClaimHandoff {
                        message_id: message_id.clone(),
                    })
                    .await
                {
                    self.chat_messages = msgs.clone();
                    return vec![RpcResponse::ChatMessages(msgs)];
                }
                if let Some(m) = self.chat_messages.iter_mut().find(|m| m.id == message_id) {
                    if let Some(att) = &mut m.attachment {
                        att.status = HandoffStatus::Claimed;
                        att.claimed_by = Some(self.actor.clone());
                    }
                }
                save_collab_messages(&self.chat_messages);
                vec![RpcResponse::ChatMessages(self.chat_messages.clone())]
            }
            RpcRequest::CompleteHandoff { message_id } => {
                if let Some(RpcResponse::ChatMessages(msgs)) = self
                    .shared_urd_call(RpcRequest::CompleteHandoff {
                        message_id: message_id.clone(),
                    })
                    .await
                {
                    self.chat_messages = msgs.clone();
                    return vec![RpcResponse::ChatMessages(msgs)];
                }
                if let Some(m) = self.chat_messages.iter_mut().find(|m| m.id == message_id) {
                    if let Some(att) = &mut m.attachment {
                        att.status = HandoffStatus::Completed;
                    }
                }
                save_collab_messages(&self.chat_messages);
                vec![RpcResponse::ChatMessages(self.chat_messages.clone())]
            }
            RpcRequest::EmailInvoice {
                invoice_ref,
                to_email,
                subject,
                body,
                use_o365_graph,
            } => {
                if use_o365_graph {
                    if self.read_only {
                        return vec![self.blocked_write_error("EmailInvoice(O365Graph)")];
                    }
                    match directory_sync::send_email_via_graph(&self.dir_cfg, &to_email, &subject, &body, None) {
                        Ok(msg) => vec![RpcResponse::EmailResult {
                            ok: true,
                            mode: "M365 Graph".into(),
                            message: msg,
                        }],
                        Err(e) => vec![RpcResponse::EmailResult {
                            ok: false,
                            mode: "M365 Graph".into(),
                            message: e,
                        }],
                    }
                } else {
                    match directory_sync::open_outlook_draft(&to_email, &subject, &body, None) {
                        Ok(msg) => vec![RpcResponse::EmailResult {
                            ok: true,
                            mode: "Outlook Draft".into(),
                            message: format!("Invoice #{invoice_ref}: {msg}"),
                        }],
                        Err(e) => vec![RpcResponse::EmailResult {
                            ok: false,
                            mode: "Outlook Draft".into(),
                            message: e,
                        }],
                    }
                }
            }
            RpcRequest::StartEntraOAuthLogin => {
                let mut cfg = self.dir_cfg.clone();
                match directory_sync::run_entra_oauth_pkce_login(&mut cfg) {
                    Ok(msg) => {
                        self.dir_cfg = cfg;
                        self.last_dir_note = msg;
                        vec![
                            RpcResponse::DirectoryConfigState(self.dir_cfg.clone()),
                            self.build_directory_users_response().await,
                        ]
                    }
                    Err(e) => {
                        self.last_dir_note = format!("Microsoft sign-in note: {e}");
                        vec![
                            RpcResponse::DirectoryConfigState(self.dir_cfg.clone()),
                            self.build_directory_users_response().await,
                        ]
                    }
                }
            }
            RpcRequest::SignOutEntra => {
                self.dir_cfg.entra_signed_in_user.clear();
                self.dir_cfg.entra_refresh_token.clear();
                self.entra_users_cache.clear();
                let _ = directory_sync::save_directory_config(&self.dir_cfg);
                self.last_dir_note = "Signed out of per-user Microsoft Entra session".into();
                vec![
                    RpcResponse::DirectoryConfigState(self.dir_cfg.clone()),
                    self.build_directory_users_response().await,
                ]
            }
            RpcRequest::RunOnboarding { action } => {
                let actor = self.actor.clone();
                match action {
                    OnboardingRequest::ScanLocalQuickBooks => {
                        let rep = scan_quickbooks_environment();
                        let summary = format!(
                            "Legacy accounting desktop installed: {} | .QBW found: {} | .IIF/.XML exports found: {}{}{}",
                            if rep.qb_installed { "Yes" } else { "No" },
                            rep.qbw_files.len(),
                            rep.iif_or_xml_files.len(),
                            if rep.qbw_files.is_empty() { "" } else { "\n.QBW:\n- " },
                            rep.qbw_files.join("\n- ")
                        );
                        vec![RpcResponse::OnboardingResult {
                            ok: true,
                            db_path: String::new(),
                            summary,
                        }]
                    }
                    OnboardingRequest::CreateFreshCompany {
                        company_name,
                        edition,
                        data_dir,
                    } => match create_fresh_urd_company(
                        std::path::Path::new(data_dir.trim()),
                        &company_name,
                        &edition,
                        &actor,
                    ) {
                        Ok(sum) => vec![RpcResponse::OnboardingResult {
                            ok: sum.audit_ok,
                            db_path: sum.db_path,
                            summary: format!(
                                "Created Urðarbrunnr v2 company '{}' ({} accounts, SHA-512 chain {} entries).",
                                sum.company_name, sum.report.accounts, sum.audit_entries
                            ),
                        }],
                        Err(e) => vec![RpcResponse::OnboardingResult {
                            ok: false,
                            db_path: String::new(),
                            summary: format!("Onboarding failed: {e}"),
                        }],
                    },
                    OnboardingRequest::ImportQuickBooksFile {
                        file_path,
                        company_name,
                        data_dir,
                    } => match import_auto_file(
                        std::path::Path::new(data_dir.trim()),
                        &company_name,
                        std::path::Path::new(file_path.trim()),
                        &actor,
                    ) {
                        Ok(sum) => vec![RpcResponse::OnboardingResult {
                            ok: sum.audit_ok,
                            db_path: sum.db_path,
                            summary: format!(
                                "Imported {}: {} accounts, {} customers, {} vendors, {} items, {} invoices. {}",
                                sum.report.source_format,
                                sum.report.accounts,
                                sum.report.customers,
                                sum.report.vendors,
                                sum.report.items,
                                sum.report.invoices,
                                sum.report.notes.join(" ")
                            ),
                        }],
                        Err(e) => vec![RpcResponse::OnboardingResult {
                            ok: false,
                            db_path: String::new(),
                            summary: format!("Import failed: {e}"),
                        }],
                    },
                }
            }
            RpcRequest::ListAuditEntries(page) => {
                if let Some(resp) = self
                    .shared_urd_call(RpcRequest::ListAuditEntries(page))
                    .await
                {
                    return vec![resp];
                }
                if urd_primary_dir()
                    .map(|p| p.join("company.fbw").exists())
                    .unwrap_or(false)
                {
                    if let Ok(s) = self.ensure_urd_store() {
                        if let Ok(ap) = s.list_audit_entries(page) {
                            let items = ap
                                .items
                                .into_iter()
                                .map(|a| AuditEntryDto {
                                    seq: a.seq,
                                    timestamp: a.timestamp,
                                    actor: a.actor,
                                    action: a.action,
                                    entity_ref: a.entity_ref,
                                    payload_sha512: a.payload_sha512,
                                    prev_hash: a.prev_hash,
                                    entry_hash: a.entry_hash,
                                    hmac_hex: a.hmac_hex,
                                })
                                .collect();
                            return vec![RpcResponse::AuditEntries(PageResponse {
                                items,
                                total: ap.total,
                                offset: ap.offset,
                                limit: ap.limit,
                            })];
                        }
                    }
                }
                vec![RpcResponse::AuditEntries(PageResponse::paginate(
                    Vec::new(),
                    page,
                ))]
            }
            RpcRequest::VerifyAuditChain => {
                if let Some(resp) = self.shared_urd_call(RpcRequest::VerifyAuditChain).await {
                    return vec![resp];
                }
                if urd_primary_dir()
                    .map(|p| p.join("company.fbw").exists())
                    .unwrap_or(false)
                {
                    if let Ok(s) = self.ensure_urd_store() {
                        if let Ok(r) = s.verify_audit_chain() {
                            return vec![RpcResponse::ChainReport(ChainReportDto {
                                ok: r.ok,
                                entries_checked: r.entries_checked,
                                tail_seq: r.tail_seq,
                                tail_hash: r.tail_hash,
                                broken_at_seq: r.broken_at_seq,
                                reason: r.reason,
                            })];
                        }
                    }
                }
                vec![RpcResponse::ChainReport(ChainReportDto {
                    ok: true,
                    entries_checked: 0,
                    tail_seq: 0,
                    tail_hash: "none".into(),
                    broken_at_seq: None,
                    reason: Some("No Urðarbrunnr audit store connected yet (read-only mirror)".into()),
                })]
            }
            RpcRequest::AcquireLock { record_key } => {
                vec![RpcResponse::LockAcquired(RecordLockInfo {
                    record_key,
                    holder_session_id: self.session_id.clone(),
                    holder_user: self.actor.clone(),
                    acquired_at: Utc::now(),
                })]
            }
            RpcRequest::ReleaseLock { .. } => vec![RpcResponse::Ack],
            RpcRequest::SetWriteGuard { read_only } => {
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp @ RpcResponse::Error { .. }) = self
                        .shared_urd_call(RpcRequest::SetWriteGuard { read_only })
                        .await
                    {
                        return vec![resp];
                    }
                }
                self.read_only = read_only;
                self.write_mode = if read_only {
                    WriteMode::ReadOnlyVetting
                } else {
                    WriteMode::UrdExclusive
                };
                vec![
                    self.guard_state_response(),
                    self.write_mode_response(),
                    self.build_provenance_response(),
                ]
            }
            RpcRequest::SetWriteMode(mode) => {
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp @ RpcResponse::Error { .. }) = self
                        .shared_urd_call(RpcRequest::SetWriteMode(mode))
                        .await
                    {
                        return vec![resp];
                    }
                }
                self.write_mode = mode;
                self.read_only = mode == WriteMode::ReadOnlyVetting;
                vec![
                    self.guard_state_response(),
                    self.write_mode_response(),
                    self.build_provenance_response(),
                ]
            }
            RpcRequest::ListWritebackOutbox => {
                vec![RpcResponse::WritebackOutbox(self.outbox.clone())]
            }
            RpcRequest::SkipWritebackItem { item_id } => {
                if let Some(it) = self.outbox.iter_mut().find(|x| x.id == item_id) {
                    it.status = QbWritebackStatus::Skipped;
                    it.last_error = Some("Skipped by operator".into());
                }
                save_outbox_items(&self.outbox);
                vec![RpcResponse::WritebackOutbox(self.outbox.clone())]
            }
            RpcRequest::PushWritebackItem { item_id } => {
                let Some(idx) = self.outbox.iter().position(|x| x.id == item_id) else {
                    return vec![RpcResponse::WritebackOutbox(self.outbox.clone())];
                };
                let payload = self.outbox[idx].payload_json.clone();
                match self.api_post_json("/api/orders/push", &payload).await {
                    Ok((code, _)) if (200..300).contains(&code) => {
                        self.outbox[idx].status = QbWritebackStatus::Synced;
                        self.outbox[idx].synced_at = Some(Utc::now());
                        self.outbox[idx].last_error = None;
                    }
                    Ok((code, body)) => {
                        self.outbox[idx].status = QbWritebackStatus::Failed;
                        self.outbox[idx].last_error = Some(format!("HTTP {code}: {body}"));
                    }
                    Err(e) => {
                        self.outbox[idx].status = QbWritebackStatus::Failed;
                        self.outbox[idx].last_error = Some(e);
                    }
                }
                save_outbox_items(&self.outbox);
                vec![RpcResponse::WritebackOutbox(self.outbox.clone())]
            }
            RpcRequest::PushAllWritebackPending => {
                let ids: Vec<String> = self
                    .outbox
                    .iter()
                    .filter(|x| x.status == QbWritebackStatus::Pending)
                    .map(|x| x.id.clone())
                    .collect();
                for id in ids {
                    if let Some(idx) = self.outbox.iter().position(|x| x.id == id) {
                        let payload = self.outbox[idx].payload_json.clone();
                        match self.api_post_json("/api/orders/push", &payload).await {
                            Ok((code, _)) if (200..300).contains(&code) => {
                                self.outbox[idx].status = QbWritebackStatus::Synced;
                                self.outbox[idx].synced_at = Some(Utc::now());
                                self.outbox[idx].last_error = None;
                            }
                            Ok((code, body)) => {
                                self.outbox[idx].status = QbWritebackStatus::Failed;
                                self.outbox[idx].last_error = Some(format!("HTTP {code}: {body}"));
                            }
                            Err(e) => {
                                self.outbox[idx].status = QbWritebackStatus::Failed;
                                self.outbox[idx].last_error = Some(e);
                            }
                        }
                    }
                }
                save_outbox_items(&self.outbox);
                vec![RpcResponse::WritebackOutbox(self.outbox.clone())]
            }
            RpcRequest::PostInvoice(inv) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("PostInvoice")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::PostInvoice(inv.clone())).await {
                        if let RpcResponse::InvoicePosted(ref saved) = resp {
                            let summary = format!("{} | {} | {} lines", saved.header.entity_name, saved.total, saved.lines.len());
                            let payload = serde_json::json!({ "order_ref": saved.header.ref_number }).to_string();
                            self.queue_outbox_if_enabled("Invoice", &saved.header.ref_number, summary, payload);
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                let res = self
                    .ensure_urd_store()
                    .and_then(|s| s.post_invoice(inv, &actor).map_err(|e| e.to_string()));
                match res {
                    Ok(saved) => {
                        let summary = format!("{} | {} | {} lines", saved.header.entity_name, saved.total, saved.lines.len());
                        let payload = serde_json::json!({ "order_ref": saved.header.ref_number }).to_string();
                        self.queue_outbox_if_enabled("Invoice", &saved.header.ref_number, summary, payload);
                        vec![
                            RpcResponse::InvoicePosted(saved),
                            RpcResponse::WritebackOutbox(self.outbox.clone()),
                        ]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::SaveSalesOrder(so) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("SaveSalesOrder")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::SaveSalesOrder(so.clone())).await {
                        if let RpcResponse::SalesOrderSaved(ref saved) = resp {
                            let summary = format!("{} | {}", saved.header.entity_name, saved.total);
                            let payload = serde_json::json!({ "order_ref": saved.header.ref_number }).to_string();
                            self.queue_outbox_if_enabled("SalesOrder", &saved.header.ref_number, summary, payload);
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                let res = self
                    .ensure_urd_store()
                    .and_then(|s| s.save_sales_order(so, &actor).map_err(|e| e.to_string()));
                match res {
                    Ok(saved) => {
                        let summary = format!("{} | {}", saved.header.entity_name, saved.total);
                        let payload = serde_json::json!({ "order_ref": saved.header.ref_number }).to_string();
                        self.queue_outbox_if_enabled("SalesOrder", &saved.header.ref_number, summary, payload);
                        vec![
                            RpcResponse::SalesOrderSaved(saved),
                            RpcResponse::WritebackOutbox(self.outbox.clone()),
                        ]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::SaveCustomer(c) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("SaveCustomer")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::SaveCustomer(c.clone())).await {
                        if let RpcResponse::CustomerSaved(ref saved) = resp {
                            let summary = format!("Customer '{}'", saved.name);
                            self.queue_outbox_if_enabled("Customer", &saved.name, summary, serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.save_customer(c, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        let summary = format!("Customer '{}'", saved.name);
                        self.queue_outbox_if_enabled("Customer", &saved.name, summary, serde_json::to_string(&saved).unwrap_or_default());
                        vec![
                            RpcResponse::CustomerSaved(saved),
                            RpcResponse::WritebackOutbox(self.outbox.clone()),
                        ]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::SaveItem(it) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("SaveItem")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::SaveItem(it.clone())).await {
                        if let RpcResponse::ItemSaved(ref saved) = resp {
                            let summary = format!("Item '{}'", saved.name);
                            self.queue_outbox_if_enabled("Item", &saved.name, summary, serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.save_item(it, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        let summary = format!("Item '{}'", saved.name);
                        self.queue_outbox_if_enabled("Item", &saved.name, summary, serde_json::to_string(&saved).unwrap_or_default());
                        vec![
                            RpcResponse::ItemSaved(saved),
                            RpcResponse::WritebackOutbox(self.outbox.clone()),
                        ]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::SavePurchaseOrder(po) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("SavePurchaseOrder")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::SavePurchaseOrder(po.clone())).await {
                        if let RpcResponse::PurchaseOrderSaved(ref saved) = resp {
                            let summary = format!("PO #{} ({})", saved.header.ref_number, saved.total);
                            self.queue_outbox_if_enabled("PurchaseOrder", &saved.header.ref_number, summary, serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.save_purchase_order(po, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        let summary = format!("PO #{} ({})", saved.header.ref_number, saved.total);
                        self.queue_outbox_if_enabled("PurchaseOrder", &saved.header.ref_number, summary, serde_json::to_string(&saved).unwrap_or_default());
                        vec![
                            RpcResponse::PurchaseOrderSaved(saved),
                            RpcResponse::WritebackOutbox(self.outbox.clone()),
                        ]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::PostReceivePayment(rp) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("PostReceivePayment")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::PostReceivePayment(rp.clone())).await {
                        if let RpcResponse::PaymentPosted(ref saved) = resp {
                            self.queue_outbox_if_enabled("ReceivePayment", &saved.header.ref_number, format!("Payment {} ({})", saved.header.entity_name, saved.total_amount), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.post_receive_payment(rp, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("ReceivePayment", &saved.header.ref_number, format!("Payment {} ({})", saved.header.entity_name, saved.total_amount), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::PaymentPosted(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::PostBill(b) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("PostBill")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::PostBill(b.clone())).await {
                        if let RpcResponse::BillPosted(ref saved) = resp {
                            self.queue_outbox_if_enabled("Bill", &saved.header.ref_number, format!("Bill #{} {} ({})", saved.header.ref_number, saved.header.entity_name, saved.total), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.post_bill(b, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("Bill", &saved.header.ref_number, format!("Bill #{} {} ({})", saved.header.ref_number, saved.header.entity_name, saved.total), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::BillPosted(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::SaveVendor(v) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("SaveVendor")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::SaveVendor(v.clone())).await {
                        if let RpcResponse::VendorSaved(ref saved) = resp {
                            self.queue_outbox_if_enabled("Vendor", &saved.name, format!("Vendor '{}'", saved.name), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.save_vendor(v, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("Vendor", &saved.name, format!("Vendor '{}'", saved.name), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::VendorSaved(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::SaveAccount(a) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("SaveAccount")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::SaveAccount(a.clone())).await {
                        if let RpcResponse::AccountSaved(ref saved) = resp {
                            self.queue_outbox_if_enabled("Account", &saved.name, format!("Account '{}'", saved.name), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.save_account(a, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("Account", &saved.name, format!("Account '{}'", saved.name), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::AccountSaved(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::PayBills(bp) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("PayBills")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::PayBills(bp.clone())).await {
                        if let RpcResponse::BillPaymentPosted(ref saved) = resp {
                            self.queue_outbox_if_enabled("BillPayment", &saved.header.ref_number, format!("Pay Bills {} ({})", saved.header.ref_number, saved.total_amount), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.pay_bills(bp, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("BillPayment", &saved.header.ref_number, format!("Pay Bills {} ({})", saved.header.ref_number, saved.total_amount), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::BillPaymentPosted(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::PostCheck(chk) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("PostCheck")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::PostCheck(chk.clone())).await {
                        if let RpcResponse::CheckPosted(ref saved) = resp {
                            self.queue_outbox_if_enabled("Check", &saved.header.ref_number, format!("Check #{} {} ({})", saved.header.ref_number, saved.payee_name, saved.total), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.post_check(chk, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("Check", &saved.header.ref_number, format!("Check #{} {} ({})", saved.header.ref_number, saved.payee_name, saved.total), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::CheckPosted(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::PostDeposit(dep) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("PostDeposit")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::PostDeposit(dep.clone())).await {
                        if let RpcResponse::DepositPosted(ref saved) = resp {
                            self.queue_outbox_if_enabled("Deposit", &saved.header.ref_number, format!("Deposit #{} ({})", saved.header.ref_number, saved.total), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.post_deposit(dep, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("Deposit", &saved.header.ref_number, format!("Deposit #{} ({})", saved.header.ref_number, saved.total), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::DepositPosted(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::AdjustInventory(adj) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("AdjustInventory")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::AdjustInventory(adj.clone())).await {
                        if let RpcResponse::InventoryAdjusted { adj: ref saved, .. } = resp {
                            self.queue_outbox_if_enabled("InventoryAdjustment", &saved.item_name, format!("Adj {} ({:+0.2})", saved.item_name, saved.qty_diff_millis as f64 / 1000.0), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.adjust_inventory(adj, &actor).map_err(|e| e.to_string()))
                {
                    Ok((item, adj)) => {
                        self.queue_outbox_if_enabled("InventoryAdjustment", &adj.item_name, format!("Adj {} ({:+0.2})", adj.item_name, adj.qty_diff_millis as f64 / 1000.0), serde_json::to_string(&adj).unwrap_or_default());
                        vec![RpcResponse::InventoryAdjusted { item, adj }, RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::BuildAssembly(b) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("BuildAssembly")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::BuildAssembly(b.clone())).await {
                        if let RpcResponse::AssemblyBuilt { ref assembly, ref build } = resp {
                            self.queue_outbox_if_enabled("BuildAssembly", &assembly.name, format!("Build {} ({:.2})", assembly.name, build.qty_to_build_millis as f64 / 1000.0), serde_json::to_string(build).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.build_assembly(b, &actor).map_err(|e| e.to_string()))
                {
                    Ok((assembly, build)) => {
                        self.queue_outbox_if_enabled("BuildAssembly", &assembly.name, format!("Build {} ({:.2})", assembly.name, build.qty_to_build_millis as f64 / 1000.0), serde_json::to_string(&build).unwrap_or_default());
                        vec![RpcResponse::AssemblyBuilt { assembly, build }, RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::PostJournalEntry(je) => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("PostJournalEntry")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self.shared_urd_call(RpcRequest::PostJournalEntry(je.clone())).await {
                        if let RpcResponse::JournalPosted(ref saved) = resp {
                            self.queue_outbox_if_enabled("JournalEntry", &saved.header.ref_number, format!("JE #{} ({} lines)", saved.header.ref_number, saved.lines.len()), serde_json::to_string(saved).unwrap_or_default());
                            return vec![resp, RpcResponse::WritebackOutbox(self.outbox.clone())];
                        }
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.post_journal_entry(je, &actor).map_err(|e| e.to_string()))
                {
                    Ok(saved) => {
                        self.queue_outbox_if_enabled("JournalEntry", &saved.header.ref_number, format!("JE #{} ({} lines)", saved.header.ref_number, saved.lines.len()), serde_json::to_string(&saved).unwrap_or_default());
                        vec![RpcResponse::JournalPosted(saved), RpcResponse::WritebackOutbox(self.outbox.clone())]
                    }
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::TriggerBackup => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("TriggerBackup")];
                }
                if let Some(resp) = self.shared_urd_call(RpcRequest::TriggerBackup).await {
                    return vec![resp];
                }
                let Some(root) = urd_primary_dir() else {
                    return vec![RpcResponse::Error { code: 500, message: "LOCALAPPDATA unset".into() }];
                };
                let bdir = root.join("backup");
                let _ = std::fs::create_dir_all(&bdir);
                let bpath = bdir.join(format!("urd-beta-{}.fbwbak", Utc::now().format("%Y%m%d-%H%M%S")));
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.backup_sealed(&bpath, 64 * 1024 * 1024).map_err(|e| e.to_string()))
                {
                    Ok(rep) => vec![RpcResponse::BackupReport(fossbooks_proto::BackupReportDto {
                        path: rep.path,
                        bytes_written: rep.bytes_written,
                        entity_count: rep.entity_count,
                        audit_seq: rep.audit_seq,
                        verified_decrypt: rep.verified_decrypt,
                    })],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::VerifyData => {
                let mut urd_rep = if let Some(RpcResponse::VerifyDataReport(rep)) =
                    self.shared_urd_call(RpcRequest::VerifyData).await
                {
                    Ok(rep)
                } else {
                    self.ensure_urd_store()
                        .and_then(|s| s.verify_data_full().map_err(|e| e.to_string()))
                };
                if !self.qbw_file_path.trim().is_empty()
                    && std::path::Path::new(self.qbw_file_path.trim()).exists()
                {
                    if let Ok((checked, failures)) =
                        verify_qbw_crc_integrity(std::path::Path::new(self.qbw_file_path.trim()), Some(512))
                    {
                        if let Ok(ref mut rep) = urd_rep {
                            rep.pages_or_entries_checked += checked;
                            if failures > 0 {
                                rep.ok = false;
                                rep.issues.push(format!("{failures} SA17 page CRC-32 failures on '{}'", self.qbw_file_path));
                            }
                            rep.summary = format!(
                                "{} | Live .qbw CRC: {checked} pages checked, {failures} failures",
                                rep.summary
                            );
                        }
                    }
                }
                match urd_rep {
                    Ok(rep) => vec![RpcResponse::VerifyDataReport(rep)],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::RebuildData => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("RebuildData")];
                }
                if let Some(resp) = self.shared_urd_call(RpcRequest::RebuildData).await {
                    return vec![resp];
                }
                let Some(root) = urd_primary_dir() else {
                    return vec![RpcResponse::Error { code: 500, message: "LOCALAPPDATA unset".into() }];
                };
                let bdir = root.join("backup");
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.rebuild_data_full(&bdir, &actor).map_err(|e| e.to_string()))
                {
                    Ok(rep) => vec![RpcResponse::RebuildDataReport(rep)],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::RestoreBackup {
                backup_path,
                target_path,
            } => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("RestoreBackup")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self
                        .shared_urd_call(RpcRequest::RestoreBackup {
                            backup_path: backup_path.clone(),
                            target_path: target_path.clone(),
                        })
                        .await
                    {
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self.ensure_urd_store().and_then(|s| {
                    s.restore_backup_with_current_keys(
                        std::path::Path::new(backup_path.trim()),
                        std::path::Path::new(target_path.trim()),
                        &actor,
                    )
                    .map_err(|e| e.to_string())
                }) {
                    Ok(rep) => vec![RpcResponse::RestoreReport(rep)],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::ListCompanyUsers => {
                if let Some(RpcResponse::CompanyUsers(users)) =
                    self.shared_urd_call(RpcRequest::ListCompanyUsers).await
                {
                    if !users.is_empty() {
                        return vec![RpcResponse::CompanyUsers(users)];
                    }
                }
                let qbw_mapped: Vec<fossbooks_core::CompanyUserAccount> = self
                    .qbw_users
                    .iter()
                    .filter(|u| u.is_hex_qb_user)
                    .map(|u| fossbooks_core::CompanyUserAccount {
                        username: u.display_username.clone(),
                        role: u.role_hint.clone(),
                        is_active: true,
                        has_password: u.has_password_hash,
                        auth_origin: "SA17 ISYSUSER".into(),
                        created_at: Utc::now(),
                        last_login_at: None,
                    })
                    .collect();
                if !qbw_mapped.is_empty() {
                    return vec![RpcResponse::CompanyUsers(qbw_mapped)];
                }
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.list_company_users().map_err(|e| e.to_string()))
                {
                    Ok(users) => vec![RpcResponse::CompanyUsers(users)],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::AuthenticateUser { username, password } => {
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = call_tcp_rpc(
                        &self.shared_urd_tcp,
                        &username,
                        RpcRequest::AuthenticateUser {
                            username: username.clone(),
                            password: password.clone(),
                        },
                    ) {
                        return vec![resp];
                    }
                }
                match self.ensure_urd_store().and_then(|s| {
                    s.authenticate_user(&username, &password)
                        .map_err(|e| e.to_string())
                }) {
                    Ok(acct) => vec![RpcResponse::AuthenticatedUser(acct)],
                    Err(e) => vec![RpcResponse::Error { code: 401, message: e }],
                }
            }
            RpcRequest::SaveCompanyUser {
                username,
                role,
                password,
                is_active,
            } => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("SaveCompanyUser")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self
                        .shared_urd_call(RpcRequest::SaveCompanyUser {
                            username: username.clone(),
                            role: role.clone(),
                            password: password.clone(),
                            is_active,
                        })
                        .await
                    {
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self.ensure_urd_store().and_then(|s| {
                    s.upsert_company_user(&username, &role, password.as_deref(), is_active, &actor)
                        .map_err(|e| e.to_string())?;
                    s.list_company_users().map_err(|e| e.to_string())
                }) {
                    Ok(users) => vec![RpcResponse::CompanyUsers(users)],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::DeleteCompanyUser { username } => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("DeleteCompanyUser")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self
                        .shared_urd_call(RpcRequest::DeleteCompanyUser {
                            username: username.clone(),
                        })
                        .await
                    {
                        return vec![resp];
                    }
                }
                let actor = self.actor.clone();
                match self.ensure_urd_store().and_then(|s| {
                    s.delete_company_user(&username, &actor)
                        .map_err(|e| e.to_string())?;
                    s.list_company_users().map_err(|e| e.to_string())
                }) {
                    Ok(users) => vec![RpcResponse::CompanyUsers(users)],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
            RpcRequest::CondenseData { cutoff_date } => {
                if self.write_mode == WriteMode::ReadOnlyVetting {
                    return vec![self.blocked_write_error("CondenseData")];
                }
                if !self.shared_urd_tcp.is_empty() {
                    if let Some(resp) = self
                        .shared_urd_call(RpcRequest::CondenseData {
                            cutoff_date: cutoff_date.clone(),
                        })
                        .await
                    {
                        return vec![resp];
                    }
                }
                let Ok(dt) = chrono::NaiveDate::parse_from_str(cutoff_date.trim(), "%Y-%m-%d") else {
                    return vec![RpcResponse::Error {
                        code: 400,
                        message: format!("Invalid condense cutoff date '{cutoff_date}' (expected YYYY-MM-DD)"),
                    }];
                };
                let actor = self.actor.clone();
                match self
                    .ensure_urd_store()
                    .and_then(|s| s.condense_before(dt, &actor).map_err(|e| e.to_string()))
                {
                    Ok(rep) => vec![RpcResponse::CondenseReport(fossbooks_proto::CondenseReportDto {
                        cutoff_date: rep.cutoff_date,
                        invoices_condensed: rep.invoices_condensed,
                        bills_condensed: rep.bills_condensed,
                        payments_condensed: rep.payments_condensed,
                        summary_je_ref: rep.summary_je_ref,
                        bytes_before: rep.bytes_before,
                        bytes_after: rep.bytes_after,
                        audit_seq: rep.audit_seq,
                    })],
                    Err(e) => vec![RpcResponse::Error { code: 500, message: e }],
                }
            }
        }
    }

    fn blocked_write_error(&self, op: &str) -> RpcResponse {
        RpcResponse::Error {
            code: 423,
            message: format!(
                "READ-ONLY VETTING GUARD ACTIVE: blocked {op} against live bridge server ({}). Unlock writes in DB Server & Audit after vetting.",
                self.base_url
            ),
        }
    }
}

async fn get_json_standalone(
    host_port: &str,
    tok: Option<&str>,
    cookie_hdr: Option<&str>,
    path: &str,
    timeout: Duration,
) -> Result<Value, String> {
    let (code, body, _) =
        http_request_with_cookies(host_port, "GET", path, tok, cookie_hdr, None, timeout).await?;
    if code != 200 {
        return Err(format!("HTTP {code} GET {path}: {body}"));
    }
    serde_json::from_str(&body).map_err(|e| format!("JSON parse error on {path}: {e}"))
}

fn hydrate_invoice_customer_fields(
    customers_by_name: &BTreeMap<String, Customer>,
    inv: &mut Invoice,
) {
    let key = inv.header.entity_name.trim().to_ascii_lowercase();
    if let Some(c) = customers_by_name.get(&key) {
        if inv.bill_address.addr1.is_empty() && !c.bill_address.addr1.is_empty() {
            inv.bill_address = c.bill_address.clone();
        }
        if inv.ship_address.addr1.is_empty() && !c.ship_address.addr1.is_empty() {
            inv.ship_address = c.ship_address.clone();
        }
        if inv.header.terms_name.is_empty() {
            inv.header.terms_name = c.terms_name.clone();
        }
        if inv.header.sales_rep.is_empty() {
            inv.header.sales_rep = c.sales_rep.clone();
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn fetch_invoice_detail_async(
    host_port: &str,
    tok: Option<&str>,
    cookie_hdr: Option<&str>,
    ref_number: &str,
    txn_id: Option<&str>,
    cache_key: &str,
    customers_by_name: &BTreeMap<String, Customer>,
    cache: &Arc<Mutex<BTreeMap<String, Invoice>>>,
) -> RpcResponse {
    // Prefer direct TxnID query (?txn=) on QBXML mirror, fallback to ?ref=
    let mut rec_opt: Option<Value> = None;
    if let Some(tid) = txn_id.filter(|s| !s.is_empty()) {
        let path = format!("/api/qb/mirror/invoice?txn={}", url_encode(tid));
        if let Ok(v) =
            get_json_standalone(host_port, tok, cookie_hdr, &path, Duration::from_secs(30)).await
        {
            rec_opt = v
                .get("records")
                .and_then(|x| x.as_array())
                .and_then(|a| a.first())
                .cloned();
        }
    }
    if rec_opt.is_none() {
        let path = format!("/api/qb/mirror/invoice?ref={}", url_encode(ref_number));
        if let Ok(v) =
            get_json_standalone(host_port, tok, cookie_hdr, &path, Duration::from_secs(30)).await
        {
            rec_opt = v
                .get("records")
                .and_then(|x| x.as_array())
                .and_then(|a| a.first())
                .cloned();
        }
    }

    if let Some(rec) = rec_opt {
        let mut inv = invoice_from_mirror_record(ref_number, &rec);
        hydrate_invoice_customer_fields(customers_by_name, &mut inv);
        cache
            .lock()
            .unwrap()
            .insert(cache_key.to_string(), inv.clone());
        return RpcResponse::InvoiceDetail(inv);
    }

    let detail_path = format!("/api/orders/detail?ref={}", url_encode(ref_number));
    match get_json_standalone(host_port, tok, cookie_hdr, &detail_path, Duration::from_secs(15)).await
    {
        Ok(det) => {
            let mut inv = invoice_from_order_detail(ref_number, &det);
            hydrate_invoice_customer_fields(customers_by_name, &mut inv);
            cache
                .lock()
                .unwrap()
                .insert(cache_key.to_string(), inv.clone());
            RpcResponse::InvoiceDetail(inv)
        }
        Err(e) => RpcResponse::Error {
            code: 502,
            message: format!("Invoice #{ref_number} detail failed: {e}"),
        },
    }
}

fn urd_primary_dir() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    Some(PathBuf::from(base).join("FOSSBooks").join("urd_primary"))
}

fn outbox_path() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    Some(
        PathBuf::from(base)
            .join("FOSSBooks")
            .join("qb_writeback_outbox.json"),
    )
}

fn load_outbox_items() -> Vec<QbWritebackItem> {
    let Some(path) = outbox_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_outbox_items(items: &[QbWritebackItem]) {
    let Some(path) = outbox_path() else {
        return;
    };
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if let Ok(json) = serde_json::to_string_pretty(items) {
        let _ = std::fs::write(path, json);
    }
}

fn collab_path() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    Some(
        PathBuf::from(base)
            .join("FOSSBooks")
            .join("collab_handoffs.json"),
    )
}

fn load_collab_messages() -> Vec<ChatMessage> {
    let Some(path) = collab_path() else {
        return seed_default_collab();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return seed_default_collab();
    };
    let parsed: Vec<ChatMessage> = serde_json::from_str(&raw).unwrap_or_default();
    if parsed.is_empty() {
        seed_default_collab()
    } else {
        parsed
    }
}

fn save_collab_messages(msgs: &[ChatMessage]) {
    let Some(path) = collab_path() else {
        return;
    };
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if let Ok(json) = serde_json::to_string_pretty(msgs) {
        let _ = std::fs::write(path, json);
    }
}

fn seed_default_collab() -> Vec<ChatMessage> {
    vec![ChatMessage {
        id: "seed-1".into(),
        timestamp: Utc::now(),
        channel: "#floor-dispatch".into(),
        from_user: "system".into(),
        to_user: None,
        body: "Team Chat & Handoffs ready. Attach any customer, invoice, or order to hand work off to a teammate.".into(),
        attachment: None,
    }]
}

fn parse_host_port(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let host_port = without_scheme.split('/').next().unwrap_or("").trim();
    if host_port.is_empty() {
        return Err("Empty host in Piparr URL".into());
    }
    if host_port.contains(':') {
        Ok(host_port.to_string())
    } else {
        Ok(format!("{host_port}:80"))
    }
}

/// Sends a single synchronous length-prefixed RPC frame to a remote `fossbooks-db` TCP endpoint.
pub fn call_tcp_rpc(addr: &str, actor: &str, payload: RpcRequest) -> Option<RpcResponse> {
    use std::io::{Read, Write};
    use std::net::ToSocketAddrs;
    let clean = addr.trim().strip_prefix("tcp://").unwrap_or(addr.trim());
    let sock_addr = clean.to_socket_addrs().ok()?.next()?;
    let mut stream = std::net::TcpStream::connect_timeout(&sock_addr, Duration::from_secs(3)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let env = fossbooks_proto::RpcEnvelope {
        request_id: 1,
        actor: actor.to_string(),
        session_id: format!("sync-{}", uuid::Uuid::new_v4()),
        auth: None,
        payload,
    };
    let frame = fossbooks_proto::encode_frame(&env).ok()?;
    stream.write_all(&frame).ok()?;
    stream.flush().ok()?;
    let mut lbuf = [0u8; 4];
    stream.read_exact(&mut lbuf).ok()?;
    let len = u32::from_le_bytes(lbuf) as usize;
    if len == 0 || len > 16 * 1024 * 1024 {
        return None;
    }
    let mut rbuf = vec![0u8; len];
    stream.read_exact(&mut rbuf).ok()?;
    serde_json::from_slice::<RpcResponse>(&rbuf).ok()
}

async fn http_request_with_cookies(
    host_port: &str,
    method: &str,
    path: &str,
    session_token: Option<&str>,
    cookie_hdr: Option<&str>,
    body: Option<&str>,
    timeout_dur: Duration,
) -> Result<(u16, String, Vec<String>), String> {
    let mut stream = tokio::time::timeout(timeout_dur, TcpStream::connect(host_port))
        .await
        .map_err(|_| format!("Connect timeout to {host_port}"))?
        .map_err(|e| format!("TCP connect failed to {host_port}: {e}"))?;

    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nUser-Agent: FOSSBooks/{FOSSBOOKS_VERSION}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if let Some(tok) = session_token {
        req.push_str(&format!("X-Piparr-Session-Token: {tok}\r\n"));
    }
    if let Some(ck) = cookie_hdr {
        if !ck.trim().is_empty() {
            req.push_str(&format!("Cookie: {ck}\r\n"));
        }
    }
    if let Some(b) = body {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    if let Some(b) = body {
        req.push_str(b);
    }

    tokio::time::timeout(timeout_dur, async {
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("Write failed: {e}"))?;
        let mut raw = Vec::with_capacity(16 * 1024);
        stream
            .read_to_end(&mut raw)
            .await
            .map_err(|e| format!("Read failed: {e}"))?;
        parse_http_response_with_cookies(&raw)
    })
    .await
    .map_err(|_| format!("HTTP request timeout on {method} {path}"))?
}

fn parse_http_response_with_cookies(raw: &[u8]) -> Result<(u16, String, Vec<String>), String> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "Malformed HTTP response (no header terminator)".to_string())?;
    let header_str = String::from_utf8_lossy(&raw[..sep]);
    let status_line = header_str.lines().next().unwrap_or("");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("Bad HTTP status line: {status_line}"))?;

    let mut set_cookies = Vec::new();
    let mut is_chunked = false;
    for l in header_str.lines().skip(1) {
        let lower = l.to_ascii_lowercase();
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            is_chunked = true;
        } else if lower.starts_with("set-cookie:") {
            if let Some((_, val)) = l.split_once(':') {
                set_cookies.push(val.trim().to_string());
            }
        }
    }
    let raw_body = &raw[sep + 4..];
    let body_bytes = if is_chunked {
        decode_chunked(raw_body)
    } else {
        raw_body.to_vec()
    };
    Ok((code, String::from_utf8_lossy(&body_bytes).into_owned(), set_cookies))
}

fn decode_chunked(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < input.len() {
        let Some(rel_end) = input[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let line = String::from_utf8_lossy(&input[pos..pos + rel_end]);
        let size_hex = line.split(';').next().unwrap_or("").trim();
        let Ok(sz) = usize::from_str_radix(size_hex, 16) else {
            break;
        };
        pos += rel_end + 2;
        if sz == 0 {
            break;
        }
        let end = (pos + sz).min(input.len());
        out.extend_from_slice(&input[pos..end]);
        pos = end;
        if pos + 2 <= input.len() && &input[pos..pos + 2] == b"\r\n" {
            pos += 2;
        }
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn val_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn money_from_val(v: Option<&Value>) -> Money {
    let Some(val) = v else {
        return Money::ZERO;
    };
    if let Some(f) = val.as_f64() {
        return Money((f * 100.0).round() as i64);
    }
    if let Some(s) = val.as_str() {
        if let Ok(m) = Money::from_str_dollars(s) {
            return m;
        }
        if let Ok(f) = s.trim().parse::<f64>() {
            return Money((f * 100.0).round() as i64);
        }
    }
    Money::ZERO
}

fn map_account_type(s: &str) -> AccountType {
    match s.trim() {
        "Bank" => AccountType::Bank,
        "AccountsReceivable" | "Accounts Receivable" => AccountType::AccountsReceivable,
        "OtherCurrentAsset" | "Other Current Asset" => AccountType::OtherCurrentAsset,
        "FixedAsset" | "Fixed Asset" => AccountType::FixedAsset,
        "OtherAsset" | "Other Asset" => AccountType::OtherAsset,
        "AccountsPayable" | "Accounts Payable" => AccountType::AccountsPayable,
        "CreditCard" | "Credit Card" => AccountType::CreditCard,
        "OtherCurrentLiability" | "Other Current Liability" => AccountType::OtherCurrentLiability,
        "LongTermLiability" | "Long Term Liability" => AccountType::LongTermLiability,
        "Equity" => AccountType::Equity,
        "Income" => AccountType::Income,
        "CostOfGoodsSold" | "Cost of Goods Sold" => AccountType::CostOfGoodsSold,
        "Expense" => AccountType::Expense,
        "OtherIncome" | "Other Income" => AccountType::OtherIncome,
        "OtherExpense" | "Other Expense" => AccountType::OtherExpense,
        _ => AccountType::OtherAsset,
    }
}

fn customer_from_directory(v: &Value) -> Customer {
    let name = val_str(v, "name");
    let serial = val_str(v, "serial");
    let addr_line = val_str(v, "address");
    let addr = Address {
        addr1: addr_line,
        ..Default::default()
    };
    Customer {
        list_id: if serial.is_empty() {
            format!("cust-{name}")
        } else {
            serial
        },
        edit_sequence: 1,
        name: name.clone(),
        full_name: name.clone(),
        company_name: name,
        phone: val_str(v, "phone"),
        alt_phone: String::new(),
        email: val_str(v, "email"),
        contact: String::new(),
        bill_address: addr.clone(),
        ship_address: addr,
        terms_id: None,
        terms_name: val_str(v, "terms"),
        price_level_id: None,
        price_level_name: String::new(),
        sales_rep: String::new(),
        resale_number: String::new(),
        credit_limit: Money::ZERO,
        balance: money_from_val(v.get("balance")),
        customer_type: "Wholesale".into(),
        is_active: v.get("active").and_then(|x| x.as_bool()).unwrap_or(true),
        notes: String::new(),
    }
}

fn vendor_from_directory(idx: usize, v: &Value) -> Vendor {
    let name = val_str(v, "name");
    let serial = val_str(v, "serial");
    Vendor {
        list_id: if serial.is_empty() {
            format!("vend-{idx}")
        } else {
            serial
        },
        edit_sequence: 1,
        name: name.clone(),
        company_name: name,
        phone: val_str(v, "phone"),
        email: val_str(v, "email"),
        contact: String::new(),
        address: Address {
            addr1: val_str(v, "address"),
            ..Default::default()
        },
        terms_name: val_str(v, "terms"),
        account_number: String::new(),
        balance: money_from_val(v.get("balance")),
        is_1099: false,
        is_active: v.get("active").and_then(|x| x.as_bool()).unwrap_or(true),
    }
}

fn customer_from_profile(key_name: &str, v: &Value) -> Customer {
    let name = {
        let s = val_str(v, "name");
        if s.is_empty() {
            key_name.trim().to_string()
        } else {
            s
        }
    };
    let list_id = {
        let s = val_str(v, "list_id");
        if s.is_empty() {
            format!("cust-{name}")
        } else {
            s
        }
    };
    let street = val_str(v, "street");
    let city = val_str(v, "city");
    let state = val_str(v, "state");
    let postal_code = val_str(v, "postal_code");
    let formatted = val_str(v, "formatted_address");
    let addr = Address {
        addr1: if street.is_empty() { formatted } else { street },
        addr2: String::new(),
        city,
        state,
        postal_code,
        country: "USA".into(),
    };
    Customer {
        list_id,
        edit_sequence: 1,
        name: name.clone(),
        full_name: name.clone(),
        company_name: name,
        phone: val_str(v, "phone"),
        alt_phone: String::new(),
        email: val_str(v, "email"),
        contact: String::new(),
        bill_address: addr.clone(),
        ship_address: addr,
        terms_id: None,
        terms_name: val_str(v, "terms"),
        price_level_id: None,
        price_level_name: String::new(),
        sales_rep: val_str(v, "sales_rep"),
        resale_number: String::new(),
        credit_limit: Money::ZERO,
        balance: money_from_val(v.get("total_balance")),
        customer_type: "Wholesale".into(),
        is_active: true,
        notes: String::new(),
    }
}

fn item_from_json(idx: usize, v: &Value) -> Item {
    let code = val_str(v, "item_code");
    let item_name = val_str(v, "item_name");
    let display = if !code.is_empty() {
        code.clone()
    } else if !item_name.is_empty() {
        item_name.clone()
    } else {
        format!("ITEM-{idx}")
    };
    let desc = val_str(v, "description");
    let list_id = {
        let s = val_str(v, "list_id");
        if s.is_empty() {
            format!("item-{idx}")
        } else {
            s
        }
    };
    let stock = v
        .get("stock_on_hand")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0);
    let mut uom = val_str(v, "default_uom");
    if uom.is_empty() {
        uom = "case".into();
    }
    Item {
        list_id,
        edit_sequence: 1,
        name: display.clone(),
        full_name: if item_name.is_empty() {
            display
        } else {
            item_name
        },
        sku: code,
        kind: ItemKind::Inventory,
        sales_desc: if desc.is_empty() {
            val_str(v, "item_name")
        } else {
            desc.clone()
        },
        purchase_desc: desc,
        sales_price: money_from_val(v.get("base_price")),
        purchase_cost: money_from_val(v.get("cost_basis")),
        uom,
        income_account_id: "acct-sales".into(),
        cogs_account_id: "acct-cogs".into(),
        asset_account_id: "acct-inv".into(),
        preferred_vendor_id: None,
        qty_on_hand_millis: (stock * 1000.0).round() as i64,
        qty_on_sales_order_millis: 0,
        qty_on_po_millis: 0,
        reorder_point_millis: 0,
        site_quantities_millis: BTreeMap::new(),
        bom: Vec::new(),
        lot_tracking: false,
        is_taxable: false,
        is_active: true,
    }
}

fn invoice_from_order_json(v: &Value) -> Invoice {
    let qb_ref = val_str(v, "qb_ref_number");
    let order_ref = val_str(v, "order_ref");
    let ref_number = if qb_ref.is_empty() {
        order_ref.clone()
    } else {
        qb_ref
    };
    let txn_id = {
        let id = val_str(v, "qb_txn_id");
        if id.is_empty() {
            ref_number.clone()
        } else {
            id
        }
    };
    let customer = val_str(v, "customer");
    let txn_date = NaiveDate::parse_from_str(&val_str(v, "txn_date"), "%Y-%m-%d")
        .unwrap_or_else(|_| Utc::now().date_naive());
    let total = money_from_val(v.get("total_amount"));
    let now: DateTime<Utc> = Utc::now();
    Invoice {
        header: TxnHeader {
            txn_id,
            edit_sequence: 1,
            kind: TxnKind::Invoice,
            ref_number,
            txn_date,
            due_date: None,
            ship_date: None,
            entity_id: format!("cust-{customer}"),
            entity_name: customer,
            account_id: "acct-ar".into(),
            class_name: "Wholesale".into(),
            po_number: order_ref,
            terms_name: val_str(v, "terms"),
            sales_rep: String::new(),
            ship_via: String::new(),
            fob: String::new(),
            memo: val_str(v, "status"),
            created_at: now,
            updated_at: now,
            is_closed: false,
        },
        bill_address: Address::default(),
        ship_address: Address::default(),
        template_name: "Wholesale Invoice".into(),
        lines: Vec::new(),
        subtotal: total,
        tax_rate_bps: 0,
        tax_amount: Money::ZERO,
        total,
        applied_payments: Money::ZERO,
        balance_remaining: total,
        customer_message: String::new(),
        source_sales_order_id: None,
    }
}

fn address_from_qb(v: Option<&Value>) -> Address {
    let Some(obj) = v else {
        return Address::default();
    };
    Address {
        addr1: val_str(obj, "Addr1"),
        addr2: val_str(obj, "Addr2"),
        city: val_str(obj, "City"),
        state: val_str(obj, "State"),
        postal_code: val_str(obj, "PostalCode"),
        country: val_str(obj, "Country"),
    }
}

fn invoice_from_mirror_record(fallback_ref: &str, rec: &Value) -> Invoice {
    let txn_id = {
        let s = val_str(rec, "TxnID");
        if s.is_empty() {
            fallback_ref.to_string()
        } else {
            s
        }
    };
    let ref_number = {
        let s = val_str(rec, "RefNumber");
        if s.is_empty() {
            fallback_ref.to_string()
        } else {
            s
        }
    };
    let cust_id = rec
        .get("CustomerRef")
        .map(|c| val_str(c, "ListID"))
        .unwrap_or_default();
    let cust_name = rec
        .get("CustomerRef")
        .map(|c| val_str(c, "FullName"))
        .unwrap_or_default();
    let template_name = rec
        .get("TemplateRef")
        .map(|t| val_str(t, "FullName"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Wholesale Invoice".into());
    let terms_name = rec
        .get("TermsRef")
        .map(|t| val_str(t, "FullName"))
        .unwrap_or_default();
    let sales_rep = rec
        .get("SalesRepRef")
        .map(|t| val_str(t, "FullName"))
        .unwrap_or_default();
    let txn_date = NaiveDate::parse_from_str(&val_str(rec, "TxnDate"), "%Y-%m-%d")
        .unwrap_or_else(|_| Utc::now().date_naive());
    let ship_date = NaiveDate::parse_from_str(&val_str(rec, "ShipDate"), "%Y-%m-%d").ok();

    let mut line_vals: Vec<&Value> = Vec::new();
    if let Some(ilr) = rec.get("InvoiceLineRet") {
        if let Some(arr) = ilr.as_array() {
            line_vals.extend(arr.iter());
        } else if ilr.is_object() {
            line_vals.push(ilr);
        }
    }

    let mut lines = Vec::with_capacity(line_vals.len());
    let mut sum_cents = 0i64;
    for (idx, lv) in line_vals.into_iter().enumerate() {
        let item_id = lv
            .get("ItemRef")
            .map(|r| val_str(r, "ListID"))
            .unwrap_or_default();
        let item_name = lv
            .get("ItemRef")
            .map(|r| val_str(r, "FullName"))
            .unwrap_or_default();
        let qty = lv
            .get("Quantity")
            .and_then(|x| {
                x.as_f64()
                    .or_else(|| x.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
            })
            .unwrap_or(1.0);
        let qty_millis = (qty * 1000.0).round() as i64;
        let rate = money_from_val(lv.get("Rate"));
        let amount = money_from_val(lv.get("Amount"));
        sum_cents = sum_cents.saturating_add(amount.cents());
        lines.push(LineItem {
            line_id: {
                let id = val_str(lv, "TxnLineID");
                if id.is_empty() {
                    format!("l-{}", idx + 1)
                } else {
                    id
                }
            },
            item_id,
            item_name,
            description: val_str(lv, "Desc"),
            qty_millis,
            uom: val_str(lv, "UnitOfMeasure"),
            rate,
            amount,
            taxable: false,
            lot_number: String::new(),
            site_name: String::new(),
            invoiced_qty_millis: qty_millis,
            class_name: "Wholesale".into(),
        });
    }

    let subtotal = {
        let s = money_from_val(rec.get("Subtotal"));
        if s.cents() == 0 {
            Money(sum_cents)
        } else {
            s
        }
    };
    let bal = money_from_val(rec.get("BalanceRemaining"));
    let now = Utc::now();

    Invoice {
        header: TxnHeader {
            txn_id,
            edit_sequence: 1,
            kind: TxnKind::Invoice,
            ref_number,
            txn_date,
            due_date: None,
            ship_date,
            entity_id: cust_id,
            entity_name: cust_name,
            account_id: "acct-ar".into(),
            class_name: "Wholesale".into(),
            po_number: val_str(rec, "PONumber"),
            terms_name,
            sales_rep,
            ship_via: String::new(),
            fob: String::new(),
            memo: val_str(rec, "Memo"),
            created_at: now,
            updated_at: now,
            is_closed: bal.cents() == 0,
        },
        bill_address: address_from_qb(rec.get("BillAddress")),
        ship_address: address_from_qb(rec.get("ShipAddress")),
        template_name,
        lines,
        subtotal,
        tax_rate_bps: 0,
        tax_amount: Money::ZERO,
        total: subtotal,
        applied_payments: Money(subtotal.cents().saturating_sub(bal.cents())),
        balance_remaining: bal,
        customer_message: String::new(),
        source_sales_order_id: None,
    }
}

fn invoice_from_order_detail(fallback_ref: &str, det: &Value) -> Invoice {
    let cust = val_str(det, "customer");
    let ord = det.get("order");
    let loc = det.get("location");
    let contact = det.get("contact");
    let total = money_from_val(ord.and_then(|o| o.get("total_amount")));
    let txn_date = ord
        .map(|o| val_str(o, "txn_date"))
        .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
        .unwrap_or_else(|| Utc::now().date_naive());
    let addr = Address {
        addr1: loc
            .map(|l| val_str(l, "formatted_address"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| contact.map(|c| val_str(c, "address")).unwrap_or_default()),
        ..Default::default()
    };
    let terms = contact
        .map(|c| val_str(c, "terms"))
        .unwrap_or_default();
    let rep = contact
        .map(|c| val_str(c, "sales_rep"))
        .unwrap_or_default();
    let mut lines = Vec::new();
    if let Some(recent) = det.get("recent_orders").and_then(|r| r.as_array()) {
        if let Some(match_ord) = recent.first() {
            if let Some(items) = match_ord.get("line_items").and_then(|l| l.as_array()) {
                for (i, it) in items.iter().enumerate() {
                    let desc = val_str(it, "item_desc");
                    let qty = it.get("quantity").and_then(|x| x.as_f64()).unwrap_or(1.0);
                    let qm = (qty * 1000.0).round() as i64;
                    let amt = money_from_val(it.get("amount"));
                    lines.push(LineItem {
                        line_id: format!("det-{}", i + 1),
                        item_id: String::new(),
                        item_name: desc.clone(),
                        description: desc,
                        qty_millis: qm,
                        uom: "case".into(),
                        rate: if qty > 0.0 {
                            Money(((amt.cents() as f64) / qty).round() as i64)
                        } else {
                            amt
                        },
                        amount: amt,
                        taxable: false,
                        lot_number: String::new(),
                        site_name: String::new(),
                        invoiced_qty_millis: qm,
                        class_name: "Wholesale".into(),
                    });
                }
            }
        }
    }
    let now = Utc::now();
    Invoice {
        header: TxnHeader {
            txn_id: ord.map(|o| val_str(o, "qb_txn_id")).unwrap_or_default(),
            edit_sequence: 1,
            kind: TxnKind::Invoice,
            ref_number: fallback_ref.to_string(),
            txn_date,
            due_date: None,
            ship_date: Some(txn_date),
            entity_id: format!("cust-{cust}"),
            entity_name: cust,
            account_id: "acct-ar".into(),
            class_name: "Wholesale".into(),
            po_number: ord.map(|o| val_str(o, "order_ref")).unwrap_or_default(),
            terms_name: terms,
            sales_rep: rep,
            ship_via: String::new(),
            fob: String::new(),
            memo: ord.map(|o| val_str(o, "status")).unwrap_or_default(),
            created_at: now,
            updated_at: now,
            is_closed: false,
        },
        bill_address: addr.clone(),
        ship_address: addr,
        template_name: "Wholesale Invoice".into(),
        lines,
        subtotal: total,
        tax_rate_bps: 0,
        tax_amount: Money::ZERO,
        total,
        applied_payments: Money::ZERO,
        balance_remaining: total,
        customer_message: String::new(),
        source_sales_order_id: None,
    }
}

fn prettify_username(raw: &str) -> String {
    raw.split(['.', '-', '_'])
        .filter(|s| !s.is_empty())
        .map(|w| {
            let mut ch = w.chars();
            match ch.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + ch.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn compute_initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .map(|c| c.to_ascii_uppercase())
        .take(3)
        .collect()
}

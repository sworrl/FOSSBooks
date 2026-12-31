use axum::extract::State;
use axum::http::{HeaderValue, Method, StatusCode};
use axum::response::{Html, IntoResponse, Json};
use axum::routing::{get, post};
use axum::Router;
use chrono::{Duration, Utc};
use fossbooks_core::{
    ChatMessage, DirectoryConfig, DirectorySyncStatus, DirectoryUser, HandoffStatus,
    IdentitySource, OnboardingRequest, WriteMode,
};
use fossbooks_urd::import_qb::{
    create_fresh_urd_company, import_auto_file, scan_quickbooks_environment,
};
use fossbooks_proto::rpc::LookupsBundle;
use fossbooks_proto::{
    encode_frame, AuditEntryDto, BackupReportDto, ChainReportDto, ClientTransportKind,
    CondenseReportDto, RecordLockInfo, RpcEnvelope, RpcRequest, RpcResponse, SessionInfo,
    SessionRole, StoreMetricsDto,
};
use fossbooks_urd::UrdStore;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, RwLock};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::ServeDir;

pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\fossbooks-db";
pub const DEFAULT_TCP_ADDR: &str = "127.0.0.1:24840";
pub const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:24841";
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_CONCURRENT_CONNS: usize = 256;
const FRAME_READ_TIMEOUT_SECS: u64 = 15;

#[derive(Debug, Clone)]
pub struct AuthenticatedSession {
    pub username: String,
    pub role: String,
    pub authenticated_at: chrono::DateTime<Utc>,
}

fn is_admin_role(role: &str) -> bool {
    let lower = role.to_ascii_lowercase();
    lower.contains("admin") || lower.contains("owner")
}

fn is_mutating_request(req: &RpcRequest) -> bool {
    matches!(
        req,
        RpcRequest::SaveCustomer(_)
            | RpcRequest::SaveVendor(_)
            | RpcRequest::SaveAccount(_)
            | RpcRequest::SaveItem(_)
            | RpcRequest::PostInvoice(_)
            | RpcRequest::PostReceivePayment(_)
            | RpcRequest::SaveSalesOrder(_)
            | RpcRequest::SavePurchaseOrder(_)
            | RpcRequest::PostBill(_)
            | RpcRequest::PayBills(_)
            | RpcRequest::PostCheck(_)
            | RpcRequest::PostDeposit(_)
            | RpcRequest::AdjustInventory(_)
            | RpcRequest::BuildAssembly(_)
            | RpcRequest::PostJournalEntry(_)
            | RpcRequest::TriggerBackup
            | RpcRequest::RebuildData
            | RpcRequest::RestoreBackup { .. }
            | RpcRequest::CondenseData { .. }
            | RpcRequest::SaveCompanyUser { .. }
            | RpcRequest::DeleteCompanyUser { .. }
            | RpcRequest::RunOnboarding {
                action: OnboardingRequest::CreateFreshCompany { .. }
                    | OnboardingRequest::ImportQuickBooksFile { .. }
            }
    )
}

fn is_admin_only_request(req: &RpcRequest) -> bool {
    matches!(
        req,
        RpcRequest::SaveCompanyUser { .. }
            | RpcRequest::DeleteCompanyUser { .. }
            | RpcRequest::CondenseData { .. }
            | RpcRequest::RebuildData
            | RpcRequest::RestoreBackup { .. }
            | RpcRequest::SetWriteMode(_)
            | RpcRequest::SetWriteGuard { .. }
            | RpcRequest::RunOnboarding {
                action: OnboardingRequest::CreateFreshCompany { .. }
                    | OnboardingRequest::ImportQuickBooksFile { .. }
            }
    )
}

fn has_path_traversal(p: &Path) -> bool {
    p.components().any(|c| matches!(c, Component::ParentDir))
}

fn is_forbidden_qbw_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "qbw" | "adr" | "qbb" | "qbm" | "tlg" | "nd" | "dsn"
            )
        })
        .unwrap_or(false)
}

#[derive(Default)]
pub struct SessionRegistry {
    sessions: HashMap<String, SessionInfo>,
    locks: HashMap<String, RecordLockInfo>,
}

impl SessionRegistry {
    pub fn heartbeat(
        &mut self,
        session_id: String,
        username: String,
        workstation: String,
        transport: ClientTransportKind,
        active_view: String,
    ) {
        let now = Utc::now();
        self.sessions.insert(
            session_id.clone(),
            SessionInfo {
                session_id,
                username,
                workstation,
                transport,
                active_view,
                last_seen: now,
                role: SessionRole::FossBooksUser,
                source_detail: "Direct FOSSBooks DB client".into(),
            },
        );
        self.prune(now);
    }

    pub fn list_active(&mut self) -> Vec<SessionInfo> {
        let now = Utc::now();
        self.prune(now);
        let mut out: Vec<_> = self.sessions.values().cloned().collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.last_seen));
        out
    }

    pub fn list_locks(&mut self) -> Vec<RecordLockInfo> {
        let now = Utc::now();
        self.prune(now);
        let mut out: Vec<_> = self.locks.values().cloned().collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.acquired_at));
        out
    }

    pub fn acquire_lock(
        &mut self,
        record_key: String,
        session_id: String,
        user: String,
    ) -> Result<RecordLockInfo, String> {
        let now = Utc::now();
        self.prune(now);
        if let Some(existing) = self.locks.get(&record_key) {
            if existing.holder_session_id != session_id {
                return Err(format!(
                    "record {} is locked by {} ({})",
                    record_key, existing.holder_user, existing.holder_session_id
                ));
            }
        }
        let info = RecordLockInfo {
            record_key: record_key.clone(),
            holder_session_id: session_id,
            holder_user: user,
            acquired_at: now,
        };
        self.locks.insert(record_key, info.clone());
        Ok(info)
    }

    pub fn release_lock(&mut self, record_key: &str, session_id: &str) {
        if let Some(existing) = self.locks.get(record_key) {
            if existing.holder_session_id == session_id {
                self.locks.remove(record_key);
            }
        }
    }

    fn prune(&mut self, now: chrono::DateTime<Utc>) {
        let cutoff = now - Duration::minutes(5);
        self.sessions.retain(|_, s| s.last_seen >= cutoff);
        self.locks
            .retain(|_, l| self.sessions.contains_key(&l.holder_session_id) && l.acquired_at >= now - Duration::minutes(30));
    }
}

pub struct ServerState {
    pub store: Arc<UrdStore>,
    pub registry: RwLock<SessionRegistry>,
    pub auth_sessions: RwLock<HashMap<String, AuthenticatedSession>>,
    pub write_mode: RwLock<WriteMode>,
    pub require_auth: bool,
    pub directory_config: RwLock<DirectoryConfig>,
    pub backup_dir: PathBuf,
    pub web_dist_dir: Option<PathBuf>,
    pub conn_limiter: Arc<Semaphore>,
}

impl ServerState {
    pub fn new(store: Arc<UrdStore>, backup_dir: PathBuf, web_dist_dir: Option<PathBuf>) -> Self {
        Self {
            store,
            registry: RwLock::new(SessionRegistry::default()),
            auth_sessions: RwLock::new(HashMap::new()),
            write_mode: RwLock::new(WriteMode::UrdExclusive),
            require_auth: false,
            directory_config: RwLock::new(DirectoryConfig::default()),
            backup_dir,
            web_dist_dir,
            conn_limiter: Arc::new(Semaphore::new(MAX_CONCURRENT_CONNS)),
        }
    }

    pub fn with_require_auth(mut self, require_auth: bool) -> Self {
        self.require_auth = require_auth;
        self
    }

    pub fn with_write_mode(self, mode: WriteMode) -> Self {
        *self.write_mode.write().unwrap_or_else(|e| e.into_inner()) = mode;
        self
    }
}

pub async fn dispatch_rpc(state: Arc<ServerState>, env: RpcEnvelope) -> RpcResponse {
    let session_id = env.session_id.clone();

    if let RpcRequest::Ping = &env.payload {
        return RpcResponse::Pong {
            server_version: format!("fossbooks-db/{}", env!("CARGO_PKG_VERSION")),
        };
    }

    if let RpcRequest::AuthenticateUser { username, password } = env.payload {
        let st = state.clone();
        let sid = session_id.clone();
        return tokio::task::spawn_blocking(move || {
            match st.store.authenticate_user(&username, &password) {
                Ok(acct) => {
                    let mut auths = st.auth_sessions.write().unwrap_or_else(|e| e.into_inner());
                    if auths.len() > 2048 {
                        let cutoff = Utc::now() - Duration::hours(12);
                        auths.retain(|_, v| v.authenticated_at >= cutoff);
                    }
                    auths.insert(
                        sid,
                        AuthenticatedSession {
                            username: acct.username.clone(),
                            role: acct.role.clone(),
                            authenticated_at: Utc::now(),
                        },
                    );
                    RpcResponse::AuthenticatedUser(acct)
                }
                Err(e) => RpcResponse::Error {
                    code: 401,
                    message: e.to_string(),
                },
            }
        })
        .await
        .unwrap_or_else(|e| RpcResponse::Error {
            code: 500,
            message: format!("worker panic: {e}"),
        });
    }

    let authed_sess = state
        .auth_sessions
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(&session_id)
        .cloned();

    if state.require_auth {
        let Some(ref sess) = authed_sess else {
            return RpcResponse::Error {
                code: 401,
                message: "Authentication required. Sign in with your company account or Windows domain credentials.".into(),
            };
        };
        if is_admin_only_request(&env.payload) && !is_admin_role(&sess.role) {
            return RpcResponse::Error {
                code: 403,
                message: format!(
                    "Administrator privilege required (signed in as '{}' / '{}').",
                    sess.username, sess.role
                ),
            };
        }
    }

    let actor = authed_sess
        .as_ref()
        .map(|s| s.username.clone())
        .unwrap_or_else(|| {
            if env.actor.trim().is_empty() {
                "system".to_string()
            } else {
                env.actor.clone()
            }
        });

    let cur_mode = *state.write_mode.read().unwrap_or_else(|e| e.into_inner());
    if cur_mode == WriteMode::ReadOnlyVetting && is_mutating_request(&env.payload) {
        return RpcResponse::Error {
            code: 423,
            message: "READ-ONLY VETTING GUARD ACTIVE on FOSSBooks DB server: writes are blocked until unlocked by an Administrator in Server & Audit.".into(),
        };
    }

    match env.payload {
        RpcRequest::Heartbeat {
            username,
            workstation,
            transport,
            active_view,
        } => {
            let effective_user = authed_sess
                .as_ref()
                .map(|s| s.username.clone())
                .unwrap_or(username);
            state
                .registry
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .heartbeat(session_id, effective_user, workstation, transport, active_view);
            RpcResponse::Ack
        }
        RpcRequest::ListSessions => {
            let list = state
                .registry
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .list_active();
            RpcResponse::Sessions(list)
        }
        RpcRequest::AcquireLock { record_key } => {
            match state
                .registry
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .acquire_lock(record_key, session_id, actor)
            {
                Ok(info) => RpcResponse::LockAcquired(info),
                Err(msg) => RpcResponse::Error {
                    code: 409,
                    message: msg,
                },
            }
        }
        RpcRequest::ReleaseLock { record_key } => {
            state
                .registry
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .release_lock(&record_key, &session_id);
            RpcResponse::Ack
        }
        RpcRequest::SetWriteGuard { read_only } => {
            let next = if read_only {
                WriteMode::ReadOnlyVetting
            } else {
                WriteMode::UrdExclusive
            };
            *state.write_mode.write().unwrap_or_else(|e| e.into_inner()) = next;
            RpcResponse::WriteGuardState {
                read_only,
                note: if read_only {
                    "Read-Only Vetting Guard active on FOSSBooks DB server".into()
                } else {
                    "Urðarbrunnr Read/Write unlocked on FOSSBooks DB server".into()
                },
            }
        }
        RpcRequest::SetWriteMode(mode) => {
            *state.write_mode.write().unwrap_or_else(|e| e.into_inner()) = mode;
            RpcResponse::WriteModeState {
                mode,
                note: mode.description().to_string(),
            }
        }
        req => {
            let st = state.clone();
            tokio::task::spawn_blocking(move || dispatch_blocking(&st, &actor, req))
                .await
                .unwrap_or_else(|e| RpcResponse::Error {
                    code: 500,
                    message: format!("worker panic: {e}"),
                })
        }
    }
}

fn dispatch_blocking(state: &ServerState, actor: &str, req: RpcRequest) -> RpcResponse {
    let res: Result<RpcResponse, fossbooks_urd::UrdError> = (|| match req {
        RpcRequest::GetMetrics => {
            let m = state.store.metrics()?;
            Ok(RpcResponse::Metrics(StoreMetricsDto {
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
            }))
        }
        RpcRequest::ListAccounts => Ok(RpcResponse::Accounts(state.store.list_accounts()?)),
        RpcRequest::ListCustomers(p) => Ok(RpcResponse::Customers(state.store.list_customers(p)?)),
        RpcRequest::ListVendors(p) => Ok(RpcResponse::Vendors(state.store.list_vendors(p)?)),
        RpcRequest::ListItems(p) => Ok(RpcResponse::Items(state.store.list_items(p)?)),
        RpcRequest::ListInvoices(p) => Ok(RpcResponse::Invoices(state.store.list_invoices(p)?)),
        RpcRequest::ListSalesOrders(p) => {
            Ok(RpcResponse::SalesOrders(state.store.list_sales_orders(p)?))
        }
        RpcRequest::ListPurchaseOrders(p) => Ok(RpcResponse::PurchaseOrders(
            state.store.list_purchase_orders(p)?,
        )),
        RpcRequest::ListBills(p) => Ok(RpcResponse::Bills(state.store.list_bills(p)?)),
        RpcRequest::ListLookups => Ok(RpcResponse::Lookups(LookupsBundle {
            terms: state.store.list_terms()?,
            price_levels: state.store.list_price_levels()?,
            tax_codes: state.store.list_tax_codes()?,
            classes: state.store.list_classes()?,
            sites: state.store.list_sites()?,
            employees: state.store.list_employees()?,
        })),
        RpcRequest::GetCustomerTxns { customer_id } => {
            Ok(RpcResponse::CustomerTxns(state.store.get_customer_txns(&customer_id)?))
        }
        RpcRequest::GetAccountRegister { account_id } => {
            let entries = state.store.get_account_register(&account_id)?;
            Ok(RpcResponse::AccountRegister { account_id, entries })
        }
        RpcRequest::SaveCustomer(c) => {
            Ok(RpcResponse::CustomerSaved(state.store.save_customer(c, actor)?))
        }
        RpcRequest::SaveVendor(v) => {
            Ok(RpcResponse::VendorSaved(state.store.save_vendor(v, actor)?))
        }
        RpcRequest::SaveAccount(a) => {
            Ok(RpcResponse::AccountSaved(state.store.save_account(a, actor)?))
        }
        RpcRequest::SaveItem(it) => Ok(RpcResponse::ItemSaved(state.store.save_item(it, actor)?)),
        RpcRequest::PostInvoice(inv) => {
            Ok(RpcResponse::InvoicePosted(state.store.post_invoice(inv, actor)?))
        }
        RpcRequest::PostReceivePayment(pmt) => Ok(RpcResponse::PaymentPosted(
            state.store.post_receive_payment(pmt, actor)?,
        )),
        RpcRequest::SaveSalesOrder(so) => Ok(RpcResponse::SalesOrderSaved(
            state.store.save_sales_order(so, actor)?,
        )),
        RpcRequest::SavePurchaseOrder(po) => Ok(RpcResponse::PurchaseOrderSaved(
            state.store.save_purchase_order(po, actor)?,
        )),
        RpcRequest::PostBill(b) => Ok(RpcResponse::BillPosted(state.store.post_bill(b, actor)?)),
        RpcRequest::PayBills(bp) => Ok(RpcResponse::BillPaymentPosted(state.store.pay_bills(bp, actor)?)),
        RpcRequest::PostCheck(chk) => Ok(RpcResponse::CheckPosted(state.store.post_check(chk, actor)?)),
        RpcRequest::PostDeposit(dep) => Ok(RpcResponse::DepositPosted(state.store.post_deposit(dep, actor)?)),
        RpcRequest::AdjustInventory(adj) => {
            let (item, adj) = state.store.adjust_inventory(adj, actor)?;
            Ok(RpcResponse::InventoryAdjusted { item, adj })
        }
        RpcRequest::BuildAssembly(b) => {
            let (assembly, build) = state.store.build_assembly(b, actor)?;
            Ok(RpcResponse::AssemblyBuilt { assembly, build })
        }
        RpcRequest::PostJournalEntry(je) => Ok(RpcResponse::JournalPosted(
            state.store.post_journal_entry(je, actor)?,
        )),
        RpcRequest::ListAuditEntries(p) => {
            let page = state.store.list_audit_entries(p)?;
            let items = page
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
            Ok(RpcResponse::AuditEntries(fossbooks_core::PageResponse {
                items,
                total: page.total,
                offset: page.offset,
                limit: page.limit,
            }))
        }
        RpcRequest::VerifyAuditChain => {
            let r = state.store.verify_audit_chain()?;
            Ok(RpcResponse::ChainReport(ChainReportDto {
                ok: r.ok,
                entries_checked: r.entries_checked,
                tail_seq: r.tail_seq,
                tail_hash: r.tail_hash,
                broken_at_seq: r.broken_at_seq,
                reason: r.reason,
            }))
        }
        RpcRequest::VerifyData => Ok(RpcResponse::VerifyDataReport(state.store.verify_data_full()?)),
        RpcRequest::RebuildData => Ok(RpcResponse::RebuildDataReport(
            state.store.rebuild_data_full(&state.backup_dir, actor)?,
        )),
        RpcRequest::RestoreBackup {
            backup_path,
            target_path,
        } => {
            let bp = Path::new(backup_path.trim());
            let tp = Path::new(target_path.trim());
            if has_path_traversal(bp) || has_path_traversal(tp) || is_forbidden_qbw_path(tp) {
                return Ok(RpcResponse::Error {
                    code: 403,
                    message: "Refused restore path (path traversal or protected .qbw target).".into(),
                });
            }
            if state.require_auth {
                let data_root = state.backup_dir.parent().unwrap_or(&state.backup_dir);
                if !tp.starts_with(data_root) && !tp.starts_with(&state.backup_dir) {
                    return Ok(RpcResponse::Error {
                        code: 403,
                        message: format!(
                            "Restore target must stay inside server data directory '{}'.",
                            data_root.display()
                        ),
                    });
                }
            }
            let r = state.store.restore_backup_with_current_keys(bp, tp, actor)?;
            Ok(RpcResponse::RestoreReport(r))
        }
        RpcRequest::ListCompanyUsers => Ok(RpcResponse::CompanyUsers(
            state.store.list_company_users()?,
        )),
        RpcRequest::AuthenticateUser { username, password } => {
            let acct = state.store.authenticate_user(&username, &password)?;
            Ok(RpcResponse::AuthenticatedUser(acct))
        }
        RpcRequest::SaveCompanyUser {
            username,
            role,
            password,
            is_active,
        } => {
            state.store.upsert_company_user(
                &username,
                &role,
                password.as_deref(),
                is_active,
                actor,
            )?;
            Ok(RpcResponse::CompanyUsers(
                state.store.list_company_users()?,
            ))
        }
        RpcRequest::DeleteCompanyUser { username } => {
            state.store.delete_company_user(&username, actor)?;
            Ok(RpcResponse::CompanyUsers(
                state.store.list_company_users()?,
            ))
        }
        RpcRequest::TriggerBackup => {
            let name = format!("urdarbrunnr-{}.fbwbak", Utc::now().format("%Y%m%d-%H%M%S"));
            let path = state.backup_dir.join(name);
            let r = state.store.backup_sealed(&path, 64 * 1024 * 1024)?;
            Ok(RpcResponse::BackupReport(BackupReportDto {
                path: r.path,
                bytes_written: r.bytes_written,
                entity_count: r.entity_count,
                audit_seq: r.audit_seq,
                verified_decrypt: r.verified_decrypt,
            }))
        }
        RpcRequest::CondenseData { cutoff_date } => {
            let dt = chrono::NaiveDate::parse_from_str(cutoff_date.trim(), "%Y-%m-%d").map_err(
                |_| {
                    fossbooks_urd::UrdError::NotFound(format!(
                        "Invalid condense cutoff date '{cutoff_date}' (expected YYYY-MM-DD)"
                    ))
                },
            )?;
            let r = state.store.condense_before(dt, actor)?;
            Ok(RpcResponse::CondenseReport(CondenseReportDto {
                cutoff_date: r.cutoff_date,
                invoices_condensed: r.invoices_condensed,
                bills_condensed: r.bills_condensed,
                payments_condensed: r.payments_condensed,
                summary_je_ref: r.summary_je_ref,
                bytes_before: r.bytes_before,
                bytes_after: r.bytes_after,
                audit_seq: r.audit_seq,
            }))
        }
        RpcRequest::FetchInvoiceDetail { ref_number, txn_id } => {
            if let Some(inv) = state
                .store
                .find_invoice_by_ref_or_id(&ref_number, txn_id.as_deref())?
            {
                Ok(RpcResponse::InvoiceDetail(inv))
            } else {
                Ok(RpcResponse::Error {
                    code: 404,
                    message: format!("Invoice #{ref_number} not found"),
                })
            }
        }
        RpcRequest::SetWriteGuard { read_only } => Ok(RpcResponse::WriteGuardState {
            read_only,
            note: if read_only {
                "Read-Only Vetting Mode active".into()
            } else {
                "Read/Write unlocked".into()
            },
        }),
        RpcRequest::ListChatMessages => {
            let msgs = state.store.list_chat_messages()?;
            Ok(RpcResponse::ChatMessages(msgs))
        }
        RpcRequest::SendChatMessage {
            channel,
            to_user,
            body,
            attachment,
        } => {
            let id = format!("msg-{}-{}", Utc::now().timestamp_millis(), uuid::Uuid::new_v4());
            let msg = ChatMessage {
                id,
                timestamp: Utc::now(),
                channel,
                from_user: actor.to_string(),
                to_user,
                body,
                attachment,
            };
            state.store.save_chat_message(&msg)?;
            let msgs = state.store.list_chat_messages()?;
            Ok(RpcResponse::ChatMessages(msgs))
        }
        RpcRequest::ClaimHandoff { message_id } => {
            state.store.update_chat_handoff(
                &message_id,
                HandoffStatus::Claimed,
                Some(actor.to_string()),
            )?;
            let msgs = state.store.list_chat_messages()?;
            Ok(RpcResponse::ChatMessages(msgs))
        }
        RpcRequest::CompleteHandoff { message_id } => {
            state
                .store
                .update_chat_handoff(&message_id, HandoffStatus::Completed, None)?;
            let msgs = state.store.list_chat_messages()?;
            Ok(RpcResponse::ChatMessages(msgs))
        }
        RpcRequest::ListDirectoryUsers | RpcRequest::SyncDirectory { .. } => {
            let emps = state.store.list_employees()?;
            let users: Vec<DirectoryUser> = emps
                .into_iter()
                .map(|e| DirectoryUser {
                    id: e.list_id,
                    display_name: e.name.clone(),
                    sam_account: e.initials.to_ascii_lowercase(),
                    upn_email: e.email,
                    qb_username: e.name,
                    rep_initials: e.initials,
                    phone: e.phone,
                    department: "Wholesale".into(),
                    title: if e.is_sales_rep { "Sales Rep" } else { "Staff" }.into(),
                    workstation: String::new(),
                    sources: vec![IdentitySource::QuickBooks],
                    is_active: e.is_active,
                    is_sales_rep: e.is_sales_rep,
                    can_email_invoices: true,
                })
                .collect();
            let count = users.len();
            Ok(RpcResponse::DirectoryUsers {
                users,
                status: DirectorySyncStatus {
                    last_sync_at: Some(Utc::now()),
                    qb_count: count,
                    ad_count: 0,
                    entra_count: 0,
                    merged_count: count,
                    note: "Served from FOSSBooks DB employee store".into(),
                },
            })
        }
        RpcRequest::GetDirectoryConfig => Ok(RpcResponse::DirectoryConfigState(
            state
                .directory_config
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        )),
        RpcRequest::SaveDirectoryConfig(cfg) => {
            *state
                .directory_config
                .write()
                .unwrap_or_else(|e| e.into_inner()) = cfg.clone();
            Ok(RpcResponse::DirectoryConfigState(cfg))
        }
        RpcRequest::EmailInvoice { invoice_ref, .. } => Ok(RpcResponse::EmailResult {
            ok: false,
            mode: "Local Outlook / Print Preview".into(),
            message: format!(
                "Invoice #{invoice_ref}: open Print Preview -> Outlook PDF Draft on this desktop to attach the PDF directly."
            ),
        }),
        RpcRequest::SetWriteMode(mode) => Ok(RpcResponse::WriteModeState {
            mode,
            note: mode.description().to_string(),
        }),
        RpcRequest::ListWritebackOutbox
        | RpcRequest::PushWritebackItem { .. }
        | RpcRequest::SkipWritebackItem { .. }
        | RpcRequest::PushAllWritebackPending => Ok(RpcResponse::WritebackOutbox(Vec::new())),
        RpcRequest::StartEntraOAuthLogin | RpcRequest::SignOutEntra => {
            Ok(RpcResponse::DirectoryConfigState(
                state
                    .directory_config
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            ))
        }
        RpcRequest::RunOnboarding { action } => match action {
            OnboardingRequest::ScanLocalQuickBooks => {
                let rep = scan_quickbooks_environment();
                Ok(RpcResponse::OnboardingResult {
                    ok: true,
                    db_path: String::new(),
                    summary: format!(
                        "QB installed: {} | .QBW found: {} | Exports found: {}",
                        if rep.qb_installed { "Yes" } else { "No" },
                        rep.qbw_files.len(),
                        rep.iif_or_xml_files.len()
                    ),
                })
            }
            OnboardingRequest::CreateFreshCompany {
                company_name,
                edition,
                data_dir,
            } => {
                let sum = create_fresh_urd_company(
                    std::path::Path::new(data_dir.trim()),
                    &company_name,
                    &edition,
                    actor,
                )?;
                Ok(RpcResponse::OnboardingResult {
                    ok: sum.audit_ok,
                    db_path: sum.db_path,
                    summary: format!(
                        "Created Urðarbrunnr v2 company '{}' ({} accounts)",
                        sum.company_name, sum.report.accounts
                    ),
                })
            }
            OnboardingRequest::ImportQuickBooksFile {
                file_path,
                company_name,
                data_dir,
            } => {
                let sum = import_auto_file(
                    std::path::Path::new(data_dir.trim()),
                    &company_name,
                    std::path::Path::new(file_path.trim()),
                    actor,
                )?;
                Ok(RpcResponse::OnboardingResult {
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
                })
            }
        },
        RpcRequest::Ping
        | RpcRequest::Heartbeat { .. }
        | RpcRequest::ListSessions
        | RpcRequest::AcquireLock { .. }
        | RpcRequest::ReleaseLock { .. } => Ok(RpcResponse::Ack),
    })();

    res.unwrap_or_else(|e| RpcResponse::Error {
        code: 500,
        message: e.to_string(),
    })
}

pub fn build_http_router(state: Arc<ServerState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _| {
            let s = origin.to_str().unwrap_or("");
            s.starts_with("http://127.0.0.1")
                || s.starts_with("http://localhost")
                || s.starts_with("https://127.0.0.1")
                || s.starts_with("https://localhost")
        }))
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([axum::http::header::CONTENT_TYPE]);

    let mut router = Router::new()
        .route("/api/health", get(http_health))
        .route("/api/rpc", post(http_rpc))
        .with_state(state.clone())
        .layer(cors);

    if let Some(dir) = &state.web_dist_dir {
        if dir.exists() {
            router = router.fallback_service(ServeDir::new(dir));
            return router;
        }
    }
    router.route("/", get(http_web_placeholder))
}

async fn http_health(State(state): State<Arc<ServerState>>) -> impl IntoResponse {
    match state.store.metrics() {
        Ok(m) => {
            let users = state
                .store
                .list_company_users()
                .map(|u| u.len())
                .unwrap_or(0);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "ok",
                    "company": m.company_name,
                    "audit_seq": m.audit_seq,
                    "accounts": m.account_count,
                    "customers": m.customer_count,
                    "vendors": m.vendor_count,
                    "items": m.item_count,
                    "invoices": m.invoice_count,
                    "users": users,
                })),
            )
                .into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn http_rpc(
    State(state): State<Arc<ServerState>>,
    Json(env): Json<RpcEnvelope>,
) -> impl IntoResponse {
    let resp = dispatch_rpc(state, env).await;
    Json(resp)
}

async fn http_web_placeholder() -> Html<&'static str> {
    Html(
        r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>FOSSBooks&#8482; Web</title></head>
<body style="font-family:Segoe UI,Arial,sans-serif;background:#ECE9D8;color:#111;padding:24px;">
  <h2>Ur&#240;arbrunnr&#8482; Server Running</h2>
  <p>Fj&#246;lsvi&#240;r&#8482; JSON-RPC endpoint active at <code>POST /api/rpc</code>.</p>
  <p>Build <code>crates/fossbooks-web</code> with trunk/wasm-bindgen into <code>web-dist/</code> to serve FOSSBooks&#8482; Web directly from this port.</p>
</body>
</html>"#,
    )
}

pub async fn serve_stream<S>(state: Arc<ServerState>, mut stream: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Ok(_permit) = state.conn_limiter.clone().try_acquire_owned() else {
        return;
    };
    loop {
        let mut len_buf = [0u8; 4];
        if stream.read_exact(&mut len_buf).await.is_err() {
            break;
        }
        let len = u32::from_le_bytes(len_buf) as usize;
        if len == 0 || len > MAX_FRAME_BYTES {
            break;
        }
        let mut body = vec![0u8; len];
        let read_res = tokio::time::timeout(
            std::time::Duration::from_secs(FRAME_READ_TIMEOUT_SECS),
            stream.read_exact(&mut body),
        )
        .await;
        if !matches!(read_res, Ok(Ok(_))) {
            break;
        }
        let resp = match serde_json::from_slice::<RpcEnvelope>(&body) {
            Ok(env) => dispatch_rpc(state.clone(), env).await,
            Err(e) => RpcResponse::Error {
                code: 400,
                message: format!("invalid rpc envelope: {e}"),
            },
        };
        let Ok(frame) = encode_frame(&resp) else {
            break;
        };
        if stream.write_all(&frame).await.is_err() {
            break;
        }
        if stream.flush().await.is_err() {
            break;
        }
    }
}

pub async fn spawn_tcp_listener(
    state: Arc<ServerState>,
    addr: &str,
) -> std::io::Result<std::net::SocketAddr> {
    let (_tx, rx) = tokio::sync::watch::channel(false);
    spawn_tcp_listener_with_shutdown(state, addr, rx).await
}

pub async fn spawn_tcp_listener_with_shutdown(
    state: Arc<ServerState>,
    addr: &str,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> std::io::Result<std::net::SocketAddr> {
    let listener = TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?;
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                res = listener.accept() => {
                    match res {
                        Ok((sock, _)) => {
                            let st = state.clone();
                            tokio::spawn(serve_stream(st, sock));
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    });
    Ok(bound)
}

#[cfg(windows)]
pub fn spawn_named_pipe_listener(state: Arc<ServerState>, pipe_name: &str) -> std::io::Result<()> {
    let (_tx, rx) = tokio::sync::watch::channel(false);
    spawn_named_pipe_listener_with_shutdown(state, pipe_name, rx)
}

#[cfg(windows)]
pub fn spawn_named_pipe_listener_with_shutdown(
    state: Arc<ServerState>,
    pipe_name: &str,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> std::io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let name = pipe_name.to_string();
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(&name)?;

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                res = server.connect() => {
                    if res.is_err() {
                        break;
                    }
                    let connected = server;
                    let st = state.clone();
                    tokio::spawn(serve_stream(st, connected));
                    match ServerOptions::new().reject_remote_clients(true).create(&name) {
                        Ok(next) => server = next,
                        Err(_) => break,
                    }
                }
            }
        }
    });
    Ok(())
}

#[cfg(unix)]
pub fn spawn_unix_socket_listener(state: Arc<ServerState>, sock_path: &str) -> std::io::Result<()> {
    let (_tx, rx) = tokio::sync::watch::channel(false);
    spawn_unix_socket_listener_with_shutdown(state, sock_path, rx)
}

#[cfg(unix)]
pub fn spawn_unix_socket_listener_with_shutdown(
    state: Arc<ServerState>,
    sock_path: &str,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> std::io::Result<()> {
    let _ = std::fs::remove_file(sock_path);
    let listener = tokio::net::UnixListener::bind(sock_path)?;
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                res = listener.accept() => {
                    match res {
                        Ok((stream, _)) => {
                            let st = state.clone();
                            tokio::spawn(serve_stream(st, stream));
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fossbooks_core::starter::demo_dataset;
    use fossbooks_core::{Money, TxnKind};
    use fossbooks_urd::DerivedKeys;

    async fn pipe_or_tcp_roundtrip(
        pipe_or_addr: &str,
        use_pipe: bool,
        env: &RpcEnvelope,
    ) -> RpcResponse {
        let frame = encode_frame(env).unwrap();
        #[cfg(windows)]
        if use_pipe {
            use tokio::net::windows::named_pipe::ClientOptions;
            let mut client = ClientOptions::new().open(pipe_or_addr).unwrap();
            client.write_all(&frame).await.unwrap();
            client.flush().await.unwrap();
            let mut lbuf = [0u8; 4];
            client.read_exact(&mut lbuf).await.unwrap();
            let len = u32::from_le_bytes(lbuf) as usize;
            let mut rbuf = vec![0u8; len];
            client.read_exact(&mut rbuf).await.unwrap();
            return serde_json::from_slice(&rbuf).unwrap();
        }
        let _ = use_pipe;
        let mut client = tokio::net::TcpStream::connect(pipe_or_addr).await.unwrap();
        client.write_all(&frame).await.unwrap();
        client.flush().await.unwrap();
        let mut lbuf = [0u8; 4];
        client.read_exact(&mut lbuf).await.unwrap();
        let len = u32::from_le_bytes(lbuf) as usize;
        let mut rbuf = vec![0u8; len];
        client.read_exact(&mut rbuf).await.unwrap();
        serde_json::from_slice(&rbuf).unwrap()
    }

    #[tokio::test]
    async fn server_named_pipe_and_http_invoice_flow() {
        let keys = DerivedKeys::from_passphrase_for_test("db-test-secret").unwrap();
        let store = Arc::new(UrdStore::open_in_memory(keys).unwrap());
        let seed = demo_dataset();
        store.seed_if_empty(&seed, "server-init").unwrap();

        let state = Arc::new(ServerState::new(
            store.clone(),
            std::env::temp_dir().join("fossbooks_test_bak"),
            None,
        ));

        let tcp_addr = spawn_tcp_listener(state.clone(), "127.0.0.1:0").await.unwrap();
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let router = build_http_router(state.clone());
        tokio::spawn(async move {
            axum::serve(http_listener, router).await.unwrap();
        });

        #[cfg(windows)]
        let pipe_name = format!(r"\\.\pipe\fossbooks-test-{}", uuid::Uuid::new_v4());
        #[cfg(windows)]
        spawn_named_pipe_listener(state.clone(), &pipe_name).unwrap();

        // 1. Ping over Named Pipe (Windows) or TCP
        #[cfg(windows)]
        let target = pipe_name.as_str();
        #[cfg(not(windows))]
        let target = &tcp_addr.to_string();

        let pong = pipe_or_tcp_roundtrip(
            target,
            cfg!(windows),
            &RpcEnvelope {
                request_id: 1,
                actor: "alex.morgan".into(),
                session_id: "sess-rds-1".into(),
                auth: None,
                payload: RpcRequest::Ping,
            },
        )
        .await;
        assert!(matches!(pong, RpcResponse::Pong { .. }));

        // 2. Post an invoice over Named Pipe / stream
        let mut new_inv = seed.invoices[0].clone();
        new_inv.header.txn_id = "inv-pipe-test".into();
        new_inv.header.ref_number = "36699".into();
        new_inv.header.kind = TxnKind::Invoice;
        new_inv.applied_payments = Money::ZERO;
        new_inv.balance_remaining = new_inv.total;

        let posted = pipe_or_tcp_roundtrip(
            target,
            cfg!(windows),
            &RpcEnvelope {
                request_id: 2,
                actor: "alex.morgan".into(),
                session_id: "sess-rds-1".into(),
                auth: None,
                payload: RpcRequest::PostInvoice(new_inv.clone()),
            },
        )
        .await;
        assert!(matches!(posted, RpcResponse::InvoicePosted(_)));

        // 3. Query metrics over TCP/HTTP to verify live update + audit chain
        let metrics = pipe_or_tcp_roundtrip(
            &tcp_addr.to_string(),
            false,
            &RpcEnvelope {
                request_id: 3,
                actor: "web-user".into(),
                session_id: "sess-web-1".into(),
                auth: None,
                payload: RpcRequest::GetMetrics,
            },
        )
        .await;
        match metrics {
            RpcResponse::Metrics(m) => {
                assert_eq!(m.invoice_count, 3);
                assert_eq!(m.audit_seq, 2);
            }
            other => panic!("unexpected response: {other:?}"),
        }

        // 4. Verify HTTP /api/health returns 200 OK
        let mut http_sock = tokio::net::TcpStream::connect(http_addr).await.unwrap();
        http_sock
            .write_all(b"GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp_bytes = Vec::new();
        http_sock.read_to_end(&mut resp_bytes).await.unwrap();
        let resp_str = String::from_utf8_lossy(&resp_bytes);
        assert!(resp_str.contains("200 OK"), "unexpected http response: {resp_str}");

        // 5. Verify SHA-512 audit chain is intact
        let chain = store.verify_audit_chain().unwrap();
        assert!(chain.ok);
        assert_eq!(chain.entries_checked, 2);
    }

    #[tokio::test]
    async fn server_enforces_session_auth_rbac_and_read_only_guard() {
        let keys = DerivedKeys::from_passphrase_for_test("auth-guard-test").unwrap();
        let store = Arc::new(UrdStore::open_in_memory(keys).unwrap());
        let seed = demo_dataset();
        store.seed_if_empty(&seed, "init").unwrap();
        store
            .upsert_company_user("Admin", "Company Administrator", Some("Adm#1"), true, "init")
            .unwrap();
        store
            .upsert_company_user("clerk", "Company User", Some("Clk#1"), true, "init")
            .unwrap();

        let state = Arc::new(
            ServerState::new(
                store.clone(),
                std::env::temp_dir().join("fossbooks_auth_test_bak"),
                None,
            )
            .with_require_auth(true)
            .with_write_mode(WriteMode::ReadOnlyVetting),
        );

        // Unauthenticated metrics must be rejected with 401
        let unauth = dispatch_rpc(
            state.clone(),
            RpcEnvelope {
                request_id: 1,
                actor: "Admin".into(),
                session_id: "sess-unauth".into(),
                auth: None,
                payload: RpcRequest::GetMetrics,
            },
        )
        .await;
        assert!(matches!(unauth, RpcResponse::Error { code: 401, .. }));

        // Clerk authenticates -> can read metrics, CANNOT unlock write mode (403) or post invoice (423)
        let clk_auth = dispatch_rpc(
            state.clone(),
            RpcEnvelope {
                request_id: 2,
                actor: "clerk".into(),
                session_id: "sess-clerk".into(),
                auth: None,
                payload: RpcRequest::AuthenticateUser {
                    username: "clerk".into(),
                    password: "Clk#1".into(),
                },
            },
        )
        .await;
        assert!(matches!(clk_auth, RpcResponse::AuthenticatedUser(_)));

        let clk_metrics = dispatch_rpc(
            state.clone(),
            RpcEnvelope {
                request_id: 3,
                actor: "spoofed-admin".into(),
                session_id: "sess-clerk".into(),
                auth: None,
                payload: RpcRequest::GetMetrics,
            },
        )
        .await;
        assert!(matches!(clk_metrics, RpcResponse::Metrics(_)));

        let clk_unlock = dispatch_rpc(
            state.clone(),
            RpcEnvelope {
                request_id: 4,
                actor: "clerk".into(),
                session_id: "sess-clerk".into(),
                auth: None,
                payload: RpcRequest::SetWriteMode(WriteMode::UrdExclusive),
            },
        )
        .await;
        assert!(matches!(clk_unlock, RpcResponse::Error { code: 403, .. }));

        let mut inv = seed.invoices[0].clone();
        inv.header.txn_id = "inv-blocked-ro".into();
        let clk_write = dispatch_rpc(
            state.clone(),
            RpcEnvelope {
                request_id: 5,
                actor: "clerk".into(),
                session_id: "sess-clerk".into(),
                auth: None,
                payload: RpcRequest::PostInvoice(inv),
            },
        )
        .await;
        assert!(matches!(clk_write, RpcResponse::Error { code: 423, .. }));

        // Admin authenticates -> can unlock write mode
        let adm_auth = dispatch_rpc(
            state.clone(),
            RpcEnvelope {
                request_id: 6,
                actor: "Admin".into(),
                session_id: "sess-admin".into(),
                auth: None,
                payload: RpcRequest::AuthenticateUser {
                    username: "Admin".into(),
                    password: "Adm#1".into(),
                },
            },
        )
        .await;
        assert!(matches!(adm_auth, RpcResponse::AuthenticatedUser(_)));

        let adm_unlock = dispatch_rpc(
            state.clone(),
            RpcEnvelope {
                request_id: 7,
                actor: "Admin".into(),
                session_id: "sess-admin".into(),
                auth: None,
                payload: RpcRequest::SetWriteMode(WriteMode::UrdExclusive),
            },
        )
        .await;
        assert!(matches!(
            adm_unlock,
            RpcResponse::WriteModeState {
                mode: WriteMode::UrdExclusive,
                ..
            }
        ));
    }
}

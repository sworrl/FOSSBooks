use chrono::Utc;
use fossbooks_core::ledger::{
    apply_posting_to_accounts, post_bill, post_bill_payment, post_check, post_deposit,
    post_inventory_adjustment, post_invoice, post_journal_entry, post_receive_payment,
    JournalPosting,
};
use fossbooks_core::starter::demo_dataset;
use fossbooks_core::{
    Account, Bill, ChatMessage, Class, CompanyUserAccount, Customer, DirectoryConfig,
    DirectorySyncStatus, DirectoryUser, Employee, HandoffStatus, IdentitySource, InventorySite,
    Invoice, Item, Money, OnboardingRequest, PageRequest, PriceLevel, PurchaseOrder,
    QbWritebackItem, QbWritebackStatus, RebuildDataReport, RegisterEntry, RestoreReport,
    SalesOrder, SalesTaxCode, Terms, TxnKind, TxnSummary, Vendor, VerifyDataReport, WriteMode,
    FOSSBOOKS_VERSION,
};
use fossbooks_proto::{
    AuditEntryDto, BackupReportDto, ChainReportDto, ClientTransportKind, CondenseReportDto,
    DataSourceEntry, DataSourceOrigin, RpcRequest, RpcResponse, SessionInfo, SessionRole,
    StoreMetricsDto,
};
use std::collections::BTreeMap;

pub const CUSTOMERS_PAGE: PageRequest = PageRequest { offset: 0, limit: 5000 };
pub const VENDORS_PAGE: PageRequest = PageRequest { offset: 0, limit: 2000 };
pub const ITEMS_PAGE: PageRequest = PageRequest { offset: 0, limit: 5000 };
pub const TXNS_PAGE: PageRequest = PageRequest { offset: 0, limit: 500 };

/// Inert bridge used before company sign-in and after Close Company so zero demo/DB data leaks.
#[derive(Default)]
pub struct DisconnectedBridge;

impl BackendBridge for DisconnectedBridge {
    fn transport_kind(&self) -> ClientTransportKind {
        ClientTransportKind::RdsNamedPipe
    }
    fn send(&mut self, _req: RpcRequest) {}
    fn poll(&mut self) -> Vec<RpcResponse> {
        Vec::new()
    }
}

#[derive(Debug, Clone)]
pub struct AppSnapshot {
    pub transport: ClientTransportKind,
    pub connected: bool,
    pub status_message: String,
    pub metrics: StoreMetricsDto,
    pub accounts: Vec<Account>,
    pub customers: Vec<Customer>,
    pub vendors: Vec<Vendor>,
    pub items: Vec<Item>,
    pub invoices: Vec<Invoice>,
    pub sales_orders: Vec<SalesOrder>,
    pub purchase_orders: Vec<PurchaseOrder>,
    pub bills: Vec<Bill>,
    pub register_account_id: String,
    pub account_register: Vec<RegisterEntry>,
    pub terms: Vec<Terms>,
    pub price_levels: Vec<PriceLevel>,
    pub tax_codes: Vec<SalesTaxCode>,
    pub classes: Vec<Class>,
    pub sites: Vec<InventorySite>,
    pub employees: Vec<Employee>,
    pub selected_customer_txns: Vec<TxnSummary>,
    pub sessions: Vec<SessionInfo>,
    pub audit_entries: Vec<AuditEntryDto>,
    pub chain_report: Option<ChainReportDto>,
    pub last_verify: Option<VerifyDataReport>,
    pub last_rebuild: Option<RebuildDataReport>,
    pub last_restore: Option<RestoreReport>,
    pub company_users: Vec<CompanyUserAccount>,
    pub last_backup: Option<BackupReportDto>,
    pub last_condense: Option<CondenseReportDto>,
    pub write_guard_read_only: bool,
    pub write_guard_note: String,
    pub last_error: Option<String>,
    pub live_endpoint: String,
    pub live_company_file: String,
    pub urd_entity_counts: BTreeMap<String, u64>,
    pub blocked_writes: Vec<String>,
    pub pending_invoice_detail: Option<Invoice>,
    pub invoice_loading_ref: Option<String>,
    pub chat_messages: Vec<ChatMessage>,
    pub directory_users: Vec<DirectoryUser>,
    pub directory_status: DirectorySyncStatus,
    pub directory_config: DirectoryConfig,
    pub provenance_summary: String,
    pub provenance_entries: Vec<DataSourceEntry>,
    pub last_email_result: Option<(bool, String, String)>,
    pub write_mode: WriteMode,
    pub writeback_outbox: Vec<QbWritebackItem>,
    pub last_onboarding_result: Option<(bool, String, String)>,
}

impl Default for AppSnapshot {
    fn default() -> Self {
        Self {
            transport: ClientTransportKind::LocalDemo,
            connected: false,
            status_message: "Initializing...".into(),
            metrics: StoreMetricsDto {
                company_name: "FOSSBooks".into(),
                edition: format!("{FOSSBOOKS_VERSION} Manufacturing & Wholesale"),
                account_count: 0,
                customer_count: 0,
                vendor_count: 0,
                item_count: 0,
                invoice_count: 0,
                sales_order_count: 0,
                purchase_order_count: 0,
                journal_seq: 0,
                audit_seq: 0,
                file_bytes: 0,
            },
            accounts: Vec::new(),
            customers: Vec::new(),
            vendors: Vec::new(),
            items: Vec::new(),
            invoices: Vec::new(),
            sales_orders: Vec::new(),
            purchase_orders: Vec::new(),
            bills: Vec::new(),
            register_account_id: String::new(),
            account_register: Vec::new(),
            terms: Vec::new(),
            price_levels: Vec::new(),
            tax_codes: Vec::new(),
            classes: Vec::new(),
            sites: Vec::new(),
            employees: Vec::new(),
            selected_customer_txns: Vec::new(),
            sessions: Vec::new(),
            audit_entries: Vec::new(),
            chain_report: None,
            last_verify: None,
            last_rebuild: None,
            last_restore: None,
            company_users: Vec::new(),
            last_backup: None,
            last_condense: None,
            last_error: None,
            write_guard_read_only: true,
            write_guard_note: "Read-Only Vetting Guard active".into(),
            live_endpoint: String::new(),
            live_company_file: String::new(),
            urd_entity_counts: BTreeMap::new(),
            blocked_writes: Vec::new(),
            pending_invoice_detail: None,
            invoice_loading_ref: None,
            chat_messages: Vec::new(),
            directory_users: Vec::new(),
            directory_status: DirectorySyncStatus::default(),
            directory_config: DirectoryConfig::default(),
            provenance_summary: String::new(),
            provenance_entries: Vec::new(),
            last_email_result: None,
            write_mode: WriteMode::ReadOnlyVetting,
            writeback_outbox: Vec::new(),
            last_onboarding_result: None,
        }
    }
}

pub trait BackendBridge {
    fn transport_kind(&self) -> ClientTransportKind;
    fn set_repaint_ctx(&mut self, _ctx: egui::Context) {}
    fn send(&mut self, req: RpcRequest);
    fn poll(&mut self) -> Vec<RpcResponse>;
    fn snapshot(&mut self, snap: &mut AppSnapshot) {
        for resp in self.poll() {
            apply_response(snap, resp);
        }
    }
}

pub fn apply_response(snap: &mut AppSnapshot, resp: RpcResponse) {
    snap.connected = true;
    match resp {
        RpcResponse::Pong { server_version } => {
            snap.status_message = format!("Connected ({server_version})");
        }
        RpcResponse::Ack => {}
        RpcResponse::Metrics(m) => snap.metrics = m,
        RpcResponse::Sessions(s) => snap.sessions = s,
        RpcResponse::Accounts(a) => snap.accounts = a,
        RpcResponse::Customers(p) => snap.customers = p.items,
        RpcResponse::Vendors(p) => snap.vendors = p.items,
        RpcResponse::Items(p) => snap.items = p.items,
        RpcResponse::Invoices(p) => snap.invoices = p.items,
        RpcResponse::SalesOrders(p) => snap.sales_orders = p.items,
        RpcResponse::PurchaseOrders(p) => snap.purchase_orders = p.items,
        RpcResponse::Bills(p) => snap.bills = p.items,
        RpcResponse::AccountRegister { account_id, entries } => {
            snap.register_account_id = account_id;
            snap.account_register = entries;
        }
        RpcResponse::Lookups(l) => {
            snap.terms = l.terms;
            snap.price_levels = l.price_levels;
            snap.tax_codes = l.tax_codes;
            snap.classes = l.classes;
            snap.sites = l.sites;
            snap.employees = l.employees;
        }
        RpcResponse::CustomerTxns(txns) => snap.selected_customer_txns = txns,
        RpcResponse::CustomerSaved(c) => {
            if let Some(slot) = snap.customers.iter_mut().find(|x| x.list_id == c.list_id) {
                *slot = c.clone();
            } else {
                snap.customers.push(c.clone());
            }
            snap.status_message = format!("Saved customer {}", c.name);
        }
        RpcResponse::VendorSaved(v) => {
            if let Some(slot) = snap.vendors.iter_mut().find(|x| x.list_id == v.list_id) {
                *slot = v.clone();
            } else {
                snap.vendors.push(v.clone());
            }
            snap.status_message = format!("Saved vendor {}", v.name);
        }
        RpcResponse::AccountSaved(a) => {
            if let Some(slot) = snap.accounts.iter_mut().find(|x| x.list_id == a.list_id) {
                *slot = a.clone();
            } else {
                snap.accounts.push(a.clone());
            }
            snap.status_message = format!("Saved account {}", a.name);
        }
        RpcResponse::ItemSaved(it) => {
            if let Some(slot) = snap.items.iter_mut().find(|x| x.list_id == it.list_id) {
                *slot = it.clone();
            } else {
                snap.items.push(it.clone());
            }
            snap.status_message = format!("Saved item {}", it.name);
        }
        RpcResponse::InvoicePosted(inv) => {
            if let Some(slot) = snap.invoices.iter_mut().find(|x| x.header.txn_id == inv.header.txn_id) {
                *slot = inv.clone();
            } else {
                snap.invoices.insert(0, inv.clone());
            }
            snap.status_message = format!("Posted Invoice #{} ({})", inv.header.ref_number, inv.total);
        }
        RpcResponse::PaymentPosted(pmt) => {
            for app in &pmt.applied {
                if let Some(inv) = snap.invoices.iter_mut().find(|i| i.header.txn_id == app.invoice_txn_id) {
                    inv.applied_payments = inv.applied_payments + app.amount;
                    inv.balance_remaining = Money((inv.balance_remaining.cents() - app.amount.cents()).max(0));
                    inv.header.is_closed = inv.balance_remaining.cents() == 0;
                }
            }
            snap.status_message = format!("Recorded Payment ({})", pmt.total_amount);
        }
        RpcResponse::SalesOrderSaved(so) => {
            if let Some(slot) = snap.sales_orders.iter_mut().find(|x| x.header.txn_id == so.header.txn_id) {
                *slot = so.clone();
            } else {
                snap.sales_orders.insert(0, so.clone());
            }
            snap.status_message = format!("Saved Sales Order {}", so.header.ref_number);
        }
        RpcResponse::PurchaseOrderSaved(po) => {
            if let Some(slot) = snap.purchase_orders.iter_mut().find(|x| x.header.txn_id == po.header.txn_id) {
                *slot = po.clone();
            } else {
                snap.purchase_orders.insert(0, po.clone());
            }
            snap.status_message = format!("Saved Purchase Order {}", po.header.ref_number);
        }
        RpcResponse::BillPosted(b) => {
            if let Some(slot) = snap.bills.iter_mut().find(|x| x.header.txn_id == b.header.txn_id) {
                *slot = b.clone();
            } else {
                snap.bills.insert(0, b.clone());
            }
            snap.status_message = format!("Posted Bill #{} ({})", b.header.ref_number, b.total);
        }
        RpcResponse::BillPaymentPosted(bp) => {
            for app in &bp.applied {
                if let Some(b) = snap.bills.iter_mut().find(|x| x.header.txn_id == app.bill_txn_id) {
                    b.amount_paid = b.amount_paid + app.amount;
                    b.balance_remaining = Money((b.balance_remaining.cents() - app.amount.cents()).max(0));
                    b.header.is_closed = b.balance_remaining.cents() == 0;
                }
            }
            snap.status_message = format!("Paid Bills #{} ({})", bp.header.ref_number, bp.total_amount);
        }
        RpcResponse::CheckPosted(chk) => {
            snap.status_message = format!("Recorded Check #{} to {} ({})", chk.header.ref_number, chk.payee_name, chk.total);
        }
        RpcResponse::DepositPosted(dep) => {
            snap.status_message = format!("Recorded Deposit #{} ({})", dep.header.ref_number, dep.total);
        }
        RpcResponse::InventoryAdjusted { item, adj } => {
            if let Some(slot) = snap.items.iter_mut().find(|x| x.list_id == item.list_id) {
                *slot = item.clone();
            }
            snap.status_message = format!("Adjusted {} ({:+0.2} units)", adj.item_name, adj.qty_diff_millis as f64 / 1000.0);
        }
        RpcResponse::AssemblyBuilt { assembly, build } => {
            if let Some(slot) = snap.items.iter_mut().find(|x| x.list_id == assembly.list_id) {
                *slot = assembly.clone();
            }
            snap.status_message = format!("Built {:.2}x {}", build.qty_to_build_millis as f64 / 1000.0, assembly.name);
        }
        RpcResponse::JournalPosted(j) => {
            snap.status_message = format!("Posted Journal Entry #{}", j.header.ref_number);
        }
        RpcResponse::AuditEntries(p) => snap.audit_entries = p.items,
        RpcResponse::ChainReport(r) => {
            snap.status_message = if r.ok {
                format!("Audit chain OK ({} entries)", r.entries_checked)
            } else {
                format!("AUDIT CHAIN BROKEN at seq {:?}", r.broken_at_seq)
            };
            snap.chain_report = Some(r);
        }
        RpcResponse::VerifyDataReport(v) => {
            snap.status_message = v.summary.clone();
            snap.last_verify = Some(v);
        }
        RpcResponse::RebuildDataReport(r) => {
            snap.status_message = r.summary.clone();
            snap.last_rebuild = Some(r);
        }
        RpcResponse::RestoreReport(r) => {
            snap.status_message = r.summary.clone();
            snap.last_restore = Some(r);
        }
        RpcResponse::CompanyUsers(users) => {
            snap.company_users = users;
        }
        RpcResponse::AuthenticatedUser(u) => {
            snap.status_message = format!("Authenticated {} ({})", u.username, u.role);
        }
        RpcResponse::BackupReport(b) => {
            snap.status_message = format!(
                "Sealed backup verified ({} bytes, {} entities)",
                b.bytes_written, b.entity_count
            );
            snap.last_backup = Some(b);
        }
        RpcResponse::CondenseReport(c) => {
            snap.status_message = format!(
                "Condensed pre-{} ({} inv, {} bill, {} pmt) -> JE {}",
                c.cutoff_date, c.invoices_condensed, c.bills_condensed, c.payments_condensed, c.summary_je_ref
            );
            snap.last_condense = Some(c);
        }
        RpcResponse::LockAcquired(_) => {}
        RpcResponse::WriteGuardState { read_only, note } => {
            snap.write_guard_read_only = read_only;
            snap.write_guard_note = note.clone();
            snap.status_message = note;
        }
        RpcResponse::InvoiceDetail(inv) => {
            if snap.invoice_loading_ref.as_deref() == Some(inv.header.ref_number.as_str()) {
                snap.invoice_loading_ref = None;
            }
            if let Some(slot) = snap
                .invoices
                .iter_mut()
                .find(|x| x.header.ref_number == inv.header.ref_number)
            {
                *slot = inv.clone();
            } else {
                snap.invoices.insert(0, inv.clone());
            }
            snap.pending_invoice_detail = Some(inv);
        }
        RpcResponse::LiveUrdStats {
            company_file,
            endpoint,
            entity_counts,
        } => {
            snap.live_company_file = company_file;
            snap.live_endpoint = endpoint;
            snap.urd_entity_counts = entity_counts;
        }
        RpcResponse::ChatMessages(msgs) => {
            snap.chat_messages = msgs;
        }
        RpcResponse::DirectoryUsers { users, status } => {
            snap.directory_users = users;
            snap.directory_status = status;
        }
        RpcResponse::DirectoryConfigState(cfg) => {
            snap.directory_config = cfg;
        }
        RpcResponse::DataProvenance { summary, entries } => {
            snap.provenance_summary = summary;
            snap.provenance_entries = entries;
        }
        RpcResponse::EmailResult { ok, mode, message } => {
            snap.last_email_result = Some((ok, mode, message.clone()));
            snap.status_message = message;
        }
        RpcResponse::WriteModeState { mode, note } => {
            snap.write_mode = mode;
            snap.write_guard_read_only = mode == WriteMode::ReadOnlyVetting;
            snap.write_guard_note = note.clone();
            snap.status_message = note;
        }
        RpcResponse::WritebackOutbox(items) => {
            snap.writeback_outbox = items;
        }
        RpcResponse::OnboardingResult {
            ok,
            db_path,
            summary,
        } => {
            snap.last_onboarding_result = Some((ok, db_path, summary.clone()));
            snap.status_message = summary;
        }
        RpcResponse::Error { code, message } => {
            snap.invoice_loading_ref = None;
            let upper = message.to_ascii_uppercase();
            if code == 403 || code == 423 || upper.contains("READ-ONLY") {
                snap.blocked_writes.insert(0, message.clone());
                if snap.blocked_writes.len() > 25 {
                    snap.blocked_writes.truncate(25);
                }
            }
            let err_txt = format!("Error {code}: {message}");
            snap.last_error = Some(err_txt.clone());
            snap.status_message = err_txt;
        }
    }
}

/// In-process standalone demo bridge (used when no `fossbooks-db` server is running).
pub struct LocalDemoBridge {
    seed: fossbooks_core::starter::CompanySeed,
    bills: Vec<Bill>,
    postings: Vec<JournalPosting>,
    audits: Vec<AuditEntryDto>,
    chat: Vec<ChatMessage>,
    dir_cfg: DirectoryConfig,
    write_mode: WriteMode,
    outbox: Vec<QbWritebackItem>,
    queue: Vec<RpcResponse>,
    seq: u64,
}

impl Default for LocalDemoBridge {
    fn default() -> Self {
        let seed = demo_dataset();
        let audits = vec![AuditEntryDto {
            seq: 1,
            timestamp: Utc::now(),
            actor: "standalone".into(),
            action: "SEED_COMPANY".into(),
            entity_ref: "company:root".into(),
            payload_sha512: "0000demo".into(),
            prev_hash: "0".repeat(64),
            entry_hash: "a1b2demo".into(),
            hmac_hex: "hmacdemo".into(),
        }];
        let chat = vec![ChatMessage {
            id: "demo-chat-1".into(),
            timestamp: Utc::now(),
            channel: "#floor-dispatch".into(),
            from_user: "alex.morgan".into(),
            to_user: None,
            body: "Demo mode ready. Attach any customer or invoice here to hand it off to another user.".into(),
            attachment: None,
        }];
        Self {
            seed,
            bills: Vec::new(),
            postings: Vec::new(),
            audits,
            chat,
            dir_cfg: DirectoryConfig::default(),
            write_mode: WriteMode::UrdExclusive,
            outbox: Vec::new(),
            queue: Vec::new(),
            seq: 1,
        }
    }
}

impl BackendBridge for LocalDemoBridge {
    fn transport_kind(&self) -> ClientTransportKind {
        ClientTransportKind::LocalDemo
    }

    fn send(&mut self, req: RpcRequest) {
        let is_metrics = matches!(req, RpcRequest::GetMetrics);
        let resp = match req {
            RpcRequest::Ping => RpcResponse::Pong {
                server_version: "standalone-demo".into(),
            },
            RpcRequest::Heartbeat { .. } | RpcRequest::ReleaseLock { .. } => RpcResponse::Ack,
            RpcRequest::GetMetrics => RpcResponse::Metrics(StoreMetricsDto {
                company_name: self.seed.company_name.clone(),
                edition: self.seed.edition.clone(),
                account_count: self.seed.accounts.len() as u64,
                customer_count: self.seed.customers.len() as u64,
                vendor_count: self.seed.vendors.len() as u64,
                item_count: self.seed.items.len() as u64,
                invoice_count: self.seed.invoices.len() as u64,
                sales_order_count: self.seed.sales_orders.len() as u64,
                purchase_order_count: self.seed.purchase_orders.len() as u64,
                journal_seq: self.seq,
                audit_seq: self.audits.len() as u64,
                file_bytes: 0,
            }),
            RpcRequest::ListSessions => RpcResponse::Sessions(vec![SessionInfo {
                session_id: "local-demo".into(),
                username: "sam.taylor".into(),
                workstation: "LOCAL".into(),
                transport: ClientTransportKind::LocalDemo,
                active_view: "Home".into(),
                last_seen: Utc::now(),
                role: SessionRole::FossBooksUser,
                source_detail: "In-process Demo Dataset".into(),
            }]),
            RpcRequest::ListAccounts => RpcResponse::Accounts(self.seed.accounts.clone()),
            RpcRequest::ListCustomers(p) => RpcResponse::Customers(
                fossbooks_core::PageResponse::paginate(self.seed.customers.clone(), p),
            ),
            RpcRequest::ListVendors(p) => RpcResponse::Vendors(
                fossbooks_core::PageResponse::paginate(self.seed.vendors.clone(), p),
            ),
            RpcRequest::ListItems(p) => RpcResponse::Items(
                fossbooks_core::PageResponse::paginate(self.seed.items.clone(), p),
            ),
            RpcRequest::ListInvoices(p) => RpcResponse::Invoices(
                fossbooks_core::PageResponse::paginate(self.seed.invoices.clone(), p),
            ),
            RpcRequest::ListSalesOrders(p) => RpcResponse::SalesOrders(
                fossbooks_core::PageResponse::paginate(self.seed.sales_orders.clone(), p),
            ),
            RpcRequest::ListPurchaseOrders(p) => RpcResponse::PurchaseOrders(
                fossbooks_core::PageResponse::paginate(self.seed.purchase_orders.clone(), p),
            ),
            RpcRequest::ListBills(p) => RpcResponse::Bills(
                fossbooks_core::PageResponse::paginate(self.bills.clone(), p),
            ),
            RpcRequest::GetAccountRegister { account_id } => {
                let acct = self.seed.accounts.iter().find(|a| a.list_id == account_id);
                let is_dr = acct.map(|a| a.account_type.is_debit_normal()).unwrap_or(true);
                let end_bal = acct.map(|a| a.balance.cents()).unwrap_or(0);
                let mut total_delta = 0i64;
                for p in &self.postings {
                    for l in &p.lines {
                        if l.account_id == account_id {
                            total_delta += if is_dr { l.debit.cents() - l.credit.cents() } else { l.credit.cents() - l.debit.cents() };
                        }
                    }
                }
                let mut run = end_bal - total_delta;
                let mut entries = Vec::new();
                for p in &self.postings {
                    for l in p.lines.iter().filter(|l| l.account_id == account_id) {
                        run += if is_dr { l.debit.cents() - l.credit.cents() } else { l.credit.cents() - l.debit.cents() };
                        entries.push(RegisterEntry {
                            txn_id: p.txn_id.clone(),
                            txn_date: p.txn_date,
                            txn_kind: p.txn_kind,
                            ref_number: p.txn_id.clone(),
                            payee: l.entity_id.clone().unwrap_or_default(),
                            memo: l.memo.clone(),
                            debit: l.debit,
                            credit: l.credit,
                            running_balance: Money(run),
                        });
                    }
                }
                RpcResponse::AccountRegister { account_id, entries }
            }
            RpcRequest::ListLookups => RpcResponse::Lookups(fossbooks_proto::rpc::LookupsBundle {
                terms: self.seed.terms.clone(),
                price_levels: self.seed.price_levels.clone(),
                tax_codes: self.seed.tax_codes.clone(),
                classes: self.seed.classes.clone(),
                sites: self.seed.sites.clone(),
                employees: self.seed.employees.clone(),
            }),
            RpcRequest::GetCustomerTxns { customer_id } => {
                let mut txns = Vec::new();
                for inv in &self.seed.invoices {
                    if inv.header.entity_id == customer_id {
                        txns.push(TxnSummary {
                            txn_id: inv.header.txn_id.clone(),
                            kind: TxnKind::Invoice,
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
                        });
                    }
                }
                for so in &self.seed.sales_orders {
                    if so.header.entity_id == customer_id {
                        txns.push(TxnSummary {
                            txn_id: so.header.txn_id.clone(),
                            kind: TxnKind::SalesOrder,
                            ref_number: so.header.ref_number.clone(),
                            txn_date: so.header.txn_date,
                            entity_id: so.header.entity_id.clone(),
                            entity_name: so.header.entity_name.clone(),
                            account_name: "Non-Posting".into(),
                            amount: so.total,
                            open_balance: so.total,
                            memo: so.header.memo.clone(),
                            sales_rep: so.header.sales_rep.clone(),
                            terms_name: so.header.terms_name.clone(),
                            due_date: so.header.due_date,
                        });
                    }
                }
                RpcResponse::CustomerTxns(txns)
            }
            RpcRequest::PostInvoice(mut inv) => {
                if inv.header.txn_id.is_empty() {
                    inv.header.txn_id = format!("inv-demo-{}", self.seed.invoices.len() + 36650);
                }
                if inv.balance_remaining.cents() == 0 && inv.applied_payments.cents() == 0 {
                    inv.balance_remaining = inv.total;
                }
                let items_map: BTreeMap<String, Item> = self
                    .seed
                    .items
                    .iter()
                    .map(|i| (i.list_id.clone(), i.clone()))
                    .collect();
                let mut accts_map: BTreeMap<String, Account> = self
                    .seed
                    .accounts
                    .iter()
                    .map(|a| (a.list_id.clone(), a.clone()))
                    .collect();
                match post_invoice(self.seq + 1, &inv, &items_map, "acct-ar", "acct-salestax", "demo")
                    .and_then(|p| apply_posting_to_accounts(&mut accts_map, &p))
                {
                    Ok(()) => {
                        self.seq += 1;
                        self.seed.accounts = accts_map.into_values().collect();
                        if let Some(c) = self.seed.customers.iter_mut().find(|c| c.list_id == inv.header.entity_id) {
                            c.balance = c.balance + inv.balance_remaining;
                        }
                        self.seed.invoices.insert(0, inv.clone());
                        RpcResponse::InvoicePosted(inv)
                    }
                    Err(e) => RpcResponse::Error {
                        code: 400,
                        message: e.to_string(),
                    },
                }
            }
            RpcRequest::PostReceivePayment(pmt) => {
                let mut accts_map: BTreeMap<String, Account> = self
                    .seed
                    .accounts
                    .iter()
                    .map(|a| (a.list_id.clone(), a.clone()))
                    .collect();
                match post_receive_payment(self.seq + 1, &pmt, "acct-ar", "demo")
                    .and_then(|p| apply_posting_to_accounts(&mut accts_map, &p))
                {
                    Ok(()) => {
                        self.seq += 1;
                        self.seed.accounts = accts_map.into_values().collect();
                        if let Some(c) = self.seed.customers.iter_mut().find(|c| c.list_id == pmt.header.entity_id) {
                            c.balance = Money((c.balance.cents() - pmt.total_amount.cents()).max(0));
                        }
                        RpcResponse::PaymentPosted(pmt)
                    }
                    Err(e) => RpcResponse::Error {
                        code: 400,
                        message: e.to_string(),
                    },
                }
            }
            RpcRequest::SaveSalesOrder(mut so) => {
                if so.header.txn_id.is_empty() {
                    so.header.txn_id = format!("so-demo-{}", self.seed.sales_orders.len() + 10413);
                }
                self.seed.sales_orders.insert(0, so.clone());
                RpcResponse::SalesOrderSaved(so)
            }
            RpcRequest::SavePurchaseOrder(mut po) => {
                if po.header.txn_id.is_empty() {
                    po.header.txn_id = format!("po-demo-{}", self.seed.purchase_orders.len() + 5519);
                }
                self.seed.purchase_orders.insert(0, po.clone());
                RpcResponse::PurchaseOrderSaved(po)
            }
            RpcRequest::ListAuditEntries(p) => RpcResponse::AuditEntries(
                fossbooks_core::PageResponse::paginate(self.audits.clone(), p),
            ),
            RpcRequest::VerifyAuditChain => RpcResponse::ChainReport(ChainReportDto {
                ok: true,
                entries_checked: self.audits.len() as u64,
                tail_seq: self.audits.len() as u64,
                tail_hash: "standalone-demo".into(),
                broken_at_seq: None,
                reason: None,
            }),
            RpcRequest::CondenseData { cutoff_date } => {
                if let Ok(dt) = chrono::NaiveDate::parse_from_str(cutoff_date.trim(), "%Y-%m-%d") {
                    let before = self.seed.invoices.len() + self.bills.len();
                    self.seed.invoices.retain(|i| i.header.txn_date >= dt || !i.header.is_closed);
                    self.bills.retain(|b| b.header.txn_date >= dt || !b.header.is_closed);
                    let after = self.seed.invoices.len() + self.bills.len();
                    let removed = before.saturating_sub(after) as u64;
                    self.seq += 1;
                    RpcResponse::CondenseReport(CondenseReportDto {
                        cutoff_date,
                        invoices_condensed: removed,
                        bills_condensed: 0,
                        payments_condensed: 0,
                        summary_je_ref: format!("CONDENSE-DEMO-{}", self.seq),
                        bytes_before: 0,
                        bytes_after: 0,
                        audit_seq: self.audits.len() as u64,
                    })
                } else {
                    RpcResponse::Error {
                        code: 400,
                        message: format!("Invalid cutoff date '{cutoff_date}' (use YYYY-MM-DD)"),
                    }
                }
            }
            RpcRequest::SaveCustomer(mut c) => {
                if c.list_id.is_empty() {
                    c.list_id = format!("cust-demo-{}", self.seed.customers.len() + 1);
                }
                if let Some(s) = self.seed.customers.iter_mut().find(|x| x.list_id == c.list_id) {
                    *s = c.clone();
                } else {
                    self.seed.customers.push(c.clone());
                }
                RpcResponse::CustomerSaved(c)
            }
            RpcRequest::SaveVendor(mut v) => {
                if v.list_id.is_empty() {
                    v.list_id = format!("vend-demo-{}", self.seed.vendors.len() + 1);
                }
                if let Some(s) = self.seed.vendors.iter_mut().find(|x| x.list_id == v.list_id) {
                    *s = v.clone();
                } else {
                    self.seed.vendors.push(v.clone());
                }
                RpcResponse::VendorSaved(v)
            }
            RpcRequest::SaveAccount(mut a) => {
                if a.list_id.is_empty() {
                    a.list_id = format!("acct-demo-{}", self.seed.accounts.len() + 1);
                }
                if let Some(s) = self.seed.accounts.iter_mut().find(|x| x.list_id == a.list_id) {
                    *s = a.clone();
                } else {
                    self.seed.accounts.push(a.clone());
                }
                RpcResponse::AccountSaved(a)
            }
            RpcRequest::SaveItem(mut it) => {
                if it.list_id.is_empty() {
                    it.list_id = format!("item-demo-{}", self.seed.items.len() + 1);
                }
                if let Some(s) = self.seed.items.iter_mut().find(|x| x.list_id == it.list_id) {
                    *s = it.clone();
                } else {
                    self.seed.items.push(it.clone());
                }
                RpcResponse::ItemSaved(it)
            }
            RpcRequest::PostBill(mut b) => {
                if b.header.txn_id.is_empty() {
                    b.header.txn_id = format!("bill-demo-{}", self.bills.len() + 1);
                }
                let items_map: BTreeMap<String, Item> = self.seed.items.iter().map(|i| (i.list_id.clone(), i.clone())).collect();
                let mut accts_map: BTreeMap<String, Account> = self.seed.accounts.iter().map(|a| (a.list_id.clone(), a.clone())).collect();
                match post_bill(self.seq + 1, &b, &items_map, "acct-utilities", "demo").and_then(|p| {
                    apply_posting_to_accounts(&mut accts_map, &p)?;
                    Ok(p)
                }) {
                    Ok(p) => {
                        self.seq += 1;
                        self.postings.push(p);
                        self.seed.accounts = accts_map.into_values().collect();
                        if let Some(v) = self.seed.vendors.iter_mut().find(|v| v.list_id == b.header.entity_id) {
                            v.balance = v.balance + b.balance_remaining;
                        }
                        self.bills.insert(0, b.clone());
                        RpcResponse::BillPosted(b)
                    }
                    Err(e) => RpcResponse::Error { code: 400, message: e.to_string() },
                }
            }
            RpcRequest::PayBills(mut bp) => {
                if bp.header.txn_id.is_empty() {
                    bp.header.txn_id = format!("bp-demo-{}", self.seq + 1);
                }
                let mut accts_map: BTreeMap<String, Account> = self.seed.accounts.iter().map(|a| (a.list_id.clone(), a.clone())).collect();
                match post_bill_payment(self.seq + 1, &bp, "acct-ap", "demo").and_then(|p| {
                    apply_posting_to_accounts(&mut accts_map, &p)?;
                    Ok(p)
                }) {
                    Ok(p) => {
                        self.seq += 1;
                        self.postings.push(p);
                        self.seed.accounts = accts_map.into_values().collect();
                        for app in &bp.applied {
                            if let Some(b) = self.bills.iter_mut().find(|x| x.header.txn_id == app.bill_txn_id) {
                                b.amount_paid = b.amount_paid + app.amount;
                                b.balance_remaining = Money((b.balance_remaining.cents() - app.amount.cents()).max(0));
                                b.header.is_closed = b.balance_remaining.cents() == 0;
                                if let Some(v) = self.seed.vendors.iter_mut().find(|v| v.list_id == b.header.entity_id) {
                                    v.balance = Money((v.balance.cents() - app.amount.cents()).max(0));
                                }
                            }
                        }
                        RpcResponse::BillPaymentPosted(bp)
                    }
                    Err(e) => RpcResponse::Error { code: 400, message: e.to_string() },
                }
            }
            RpcRequest::PostCheck(mut chk) => {
                if chk.header.txn_id.is_empty() {
                    chk.header.txn_id = format!("chk-demo-{}", self.seq + 1);
                }
                let items_map: BTreeMap<String, Item> = self.seed.items.iter().map(|i| (i.list_id.clone(), i.clone())).collect();
                let mut accts_map: BTreeMap<String, Account> = self.seed.accounts.iter().map(|a| (a.list_id.clone(), a.clone())).collect();
                match post_check(self.seq + 1, &chk, &items_map, "acct-utilities", "demo").and_then(|p| {
                    apply_posting_to_accounts(&mut accts_map, &p)?;
                    Ok(p)
                }) {
                    Ok(p) => {
                        self.seq += 1;
                        self.postings.push(p);
                        self.seed.accounts = accts_map.into_values().collect();
                        RpcResponse::CheckPosted(chk)
                    }
                    Err(e) => RpcResponse::Error { code: 400, message: e.to_string() },
                }
            }
            RpcRequest::PostDeposit(mut dep) => {
                if dep.header.txn_id.is_empty() {
                    dep.header.txn_id = format!("dep-demo-{}", self.seq + 1);
                }
                let mut accts_map: BTreeMap<String, Account> = self.seed.accounts.iter().map(|a| (a.list_id.clone(), a.clone())).collect();
                match post_deposit(self.seq + 1, &dep, "demo").and_then(|p| {
                    apply_posting_to_accounts(&mut accts_map, &p)?;
                    Ok(p)
                }) {
                    Ok(p) => {
                        self.seq += 1;
                        self.postings.push(p);
                        self.seed.accounts = accts_map.into_values().collect();
                        RpcResponse::DepositPosted(dep)
                    }
                    Err(e) => RpcResponse::Error { code: 400, message: e.to_string() },
                }
            }
            RpcRequest::AdjustInventory(adj) => {
                let mut accts_map: BTreeMap<String, Account> = self.seed.accounts.iter().map(|a| (a.list_id.clone(), a.clone())).collect();
                let mut updated = None;
                if let Some(it) = self.seed.items.iter_mut().find(|i| i.list_id == adj.item_id) {
                    it.qty_on_hand_millis += adj.qty_diff_millis;
                    updated = Some(it.clone());
                }
                if let Some(item) = updated {
                    let inv_acct = if item.asset_account_id.is_empty() { "acct-inventory" } else { &item.asset_account_id };
                    if let Ok(p) = post_inventory_adjustment(self.seq + 1, &adj, inv_acct, "demo") {
                        let _ = apply_posting_to_accounts(&mut accts_map, &p);
                        self.seq += 1;
                        self.postings.push(p);
                        self.seed.accounts = accts_map.into_values().collect();
                    }
                    RpcResponse::InventoryAdjusted { item, adj }
                } else {
                    RpcResponse::Error { code: 404, message: "Item not found".into() }
                }
            }
            RpcRequest::BuildAssembly(b) => {
                let bom_clone = self.seed.items.iter().find(|i| i.list_id == b.assembly_item_id).map(|i| i.bom.clone()).unwrap_or_default();
                if !b.mark_pending {
                    let mult = b.qty_to_build_millis as f64 / 1000.0;
                    for comp in bom_clone {
                        if let Some(ci) = self.seed.items.iter_mut().find(|i| i.list_id == comp.item_id) {
                            ci.qty_on_hand_millis -= (comp.qty_millis as f64 * mult).round() as i64;
                        }
                    }
                }
                if let Some(asm) = self.seed.items.iter_mut().find(|i| i.list_id == b.assembly_item_id) {
                    if !b.mark_pending {
                        asm.qty_on_hand_millis += b.qty_to_build_millis;
                    }
                    RpcResponse::AssemblyBuilt { assembly: asm.clone(), build: b }
                } else {
                    RpcResponse::Error { code: 404, message: "Assembly item not found".into() }
                }
            }
            RpcRequest::PostJournalEntry(mut je) => {
                if je.header.txn_id.is_empty() {
                    je.header.txn_id = format!("je-demo-{}", self.seq + 1);
                }
                let mut accts_map: BTreeMap<String, Account> = self.seed.accounts.iter().map(|a| (a.list_id.clone(), a.clone())).collect();
                match post_journal_entry(self.seq + 1, &je, "demo").and_then(|p| {
                    apply_posting_to_accounts(&mut accts_map, &p)?;
                    Ok(p)
                }) {
                    Ok(p) => {
                        self.seq += 1;
                        self.postings.push(p);
                        self.seed.accounts = accts_map.into_values().collect();
                        RpcResponse::JournalPosted(je)
                    }
                    Err(e) => RpcResponse::Error { code: 400, message: e.to_string() },
                }
            }
            RpcRequest::FetchInvoiceDetail { ref_number, .. } => {
                if let Some(inv) = self
                    .seed
                    .invoices
                    .iter()
                    .find(|i| i.header.ref_number == ref_number)
                    .cloned()
                {
                    RpcResponse::InvoiceDetail(inv)
                } else {
                    RpcResponse::Error {
                        code: 404,
                        message: format!("Invoice #{ref_number} not found"),
                    }
                }
            }
            RpcRequest::ListChatMessages => RpcResponse::ChatMessages(self.chat.clone()),
            RpcRequest::SendChatMessage {
                channel,
                to_user,
                body,
                attachment,
            } => {
                let id = format!("demo-chat-{}", self.chat.len() + 1);
                self.chat.push(ChatMessage {
                    id,
                    timestamp: Utc::now(),
                    channel,
                    from_user: "demo-operator".into(),
                    to_user,
                    body,
                    attachment,
                });
                RpcResponse::ChatMessages(self.chat.clone())
            }
            RpcRequest::ClaimHandoff { message_id } => {
                if let Some(m) = self.chat.iter_mut().find(|m| m.id == message_id) {
                    if let Some(att) = &mut m.attachment {
                        att.status = HandoffStatus::Claimed;
                        att.claimed_by = Some("demo-operator".into());
                    }
                }
                RpcResponse::ChatMessages(self.chat.clone())
            }
            RpcRequest::CompleteHandoff { message_id } => {
                if let Some(m) = self.chat.iter_mut().find(|m| m.id == message_id) {
                    if let Some(att) = &mut m.attachment {
                        att.status = HandoffStatus::Completed;
                    }
                }
                RpcResponse::ChatMessages(self.chat.clone())
            }
            RpcRequest::ListDirectoryUsers | RpcRequest::SyncDirectory { .. } => {
                let users: Vec<DirectoryUser> = self
                    .seed
                    .employees
                    .iter()
                    .map(|e| DirectoryUser {
                        id: e.list_id.clone(),
                        display_name: e.name.clone(),
                        sam_account: e.initials.to_ascii_lowercase(),
                        upn_email: e.email.clone(),
                        qb_username: e.name.clone(),
                        rep_initials: e.initials.clone(),
                        phone: e.phone.clone(),
                        department: "Wholesale".into(),
                        title: if e.is_sales_rep { "Sales Rep" } else { "Staff" }.into(),
                        workstation: "LOCAL".into(),
                        sources: vec![IdentitySource::QuickBooks],
                        is_active: e.is_active,
                        is_sales_rep: e.is_sales_rep,
                        can_email_invoices: true,
                    })
                    .collect();
                let count = users.len();
                RpcResponse::DirectoryUsers {
                    users,
                    status: DirectorySyncStatus {
                        last_sync_at: Some(Utc::now()),
                        qb_count: count,
                        ad_count: 0,
                        entra_count: 0,
                        merged_count: count,
                        note: "Local Demo Directory".into(),
                    },
                }
            }
            RpcRequest::GetDirectoryConfig => RpcResponse::DirectoryConfigState(self.dir_cfg.clone()),
            RpcRequest::SaveDirectoryConfig(cfg) => {
                self.dir_cfg = cfg.clone();
                RpcResponse::DirectoryConfigState(cfg)
            }
            RpcRequest::EmailInvoice {
                invoice_ref,
                to_email,
                ..
            } => RpcResponse::EmailResult {
                ok: true,
                mode: "Demo Draft".into(),
                message: format!("Demo prepared email for Invoice #{invoice_ref} -> {to_email}"),
            },
            RpcRequest::SetWriteGuard { read_only } => {
                self.write_mode = if read_only {
                    WriteMode::ReadOnlyVetting
                } else {
                    WriteMode::UrdExclusive
                };
                RpcResponse::WriteGuardState {
                    read_only,
                    note: self.write_mode.description().to_string(),
                }
            }
            RpcRequest::SetWriteMode(mode) => {
                self.write_mode = mode;
                RpcResponse::WriteModeState {
                    mode,
                    note: mode.description().to_string(),
                }
            }
            RpcRequest::ListWritebackOutbox => RpcResponse::WritebackOutbox(self.outbox.clone()),
            RpcRequest::SkipWritebackItem { item_id } => {
                if let Some(it) = self.outbox.iter_mut().find(|x| x.id == item_id) {
                    it.status = QbWritebackStatus::Skipped;
                }
                RpcResponse::WritebackOutbox(self.outbox.clone())
            }
            RpcRequest::PushWritebackItem { item_id } => {
                if let Some(it) = self.outbox.iter_mut().find(|x| x.id == item_id) {
                    it.status = QbWritebackStatus::Synced;
                    it.synced_at = Some(Utc::now());
                }
                RpcResponse::WritebackOutbox(self.outbox.clone())
            }
            RpcRequest::PushAllWritebackPending => {
                for it in &mut self.outbox {
                    if it.status == QbWritebackStatus::Pending {
                        it.status = QbWritebackStatus::Synced;
                        it.synced_at = Some(Utc::now());
                    }
                }
                RpcResponse::WritebackOutbox(self.outbox.clone())
            }
            RpcRequest::VerifyData => RpcResponse::VerifyDataReport(VerifyDataReport {
                ok: true,
                store_kind: "Standalone Demo".into(),
                entities_checked: (self.seed.accounts.len()
                    + self.seed.customers.len()
                    + self.seed.vendors.len()
                    + self.seed.items.len()
                    + self.seed.invoices.len()) as u64,
                journals_checked: self.seq,
                pages_or_entries_checked: self.audits.len() as u64,
                issues: Vec::new(),
                summary: "Demo Verify Data OK (in-process ledger balanced)".into(),
            }),
            RpcRequest::RebuildData => RpcResponse::RebuildDataReport(RebuildDataReport {
                ok: true,
                backup_path: "demo://in-memory".into(),
                projections_rebuilt: self.seed.accounts.len() as u64,
                bytes_before: 0,
                bytes_after: 0,
                summary: "Demo Rebuild Data completed (projections refreshed)".into(),
            }),
            RpcRequest::ListCompanyUsers => RpcResponse::CompanyUsers(vec![CompanyUserAccount {
                username: "Admin".into(),
                role: "QuickBooks Administrator".into(),
                is_active: true,
                has_password: false,
                auth_origin: "Demo".into(),
                created_at: Utc::now(),
                last_login_at: None,
            }]),
            RpcRequest::AuthenticateUser { username, .. } => {
                RpcResponse::AuthenticatedUser(CompanyUserAccount {
                    username: username.trim().to_string(),
                    role: "Demo User".into(),
                    is_active: true,
                    has_password: false,
                    auth_origin: "Demo".into(),
                    created_at: Utc::now(),
                    last_login_at: Some(Utc::now()),
                })
            }
            RpcRequest::RunOnboarding { action } => match action {
                OnboardingRequest::ScanLocalQuickBooks => RpcResponse::OnboardingResult {
                    ok: true,
                    db_path: String::new(),
                    summary: "Demo scan complete: connect desktop bridge for local disk .QBW/.IIF scanning".into(),
                },
                OnboardingRequest::CreateFreshCompany {
                    company_name,
                    data_dir,
                    ..
                } => RpcResponse::OnboardingResult {
                    ok: true,
                    db_path: format!("{data_dir}\\company.fbw"),
                    summary: format!("Demo prepared fresh Urðarbrunnr company '{company_name}'"),
                },
                OnboardingRequest::ImportQuickBooksFile {
                    file_path,
                    company_name,
                    data_dir,
                } => RpcResponse::OnboardingResult {
                    ok: true,
                    db_path: format!("{data_dir}\\company.fbw"),
                    summary: format!("Demo prepared migration for '{company_name}' from '{file_path}'"),
                },
            },
            _ => RpcResponse::Ack,
        };
        if is_metrics {
            self.queue.push(RpcResponse::WriteModeState {
                mode: self.write_mode,
                note: self.write_mode.description().to_string(),
            });
            self.queue.push(RpcResponse::DataProvenance {
                summary: "Standalone In-Memory Demo Store (0 external connections)".into(),
                entries: vec![DataSourceEntry {
                    entity: "All Demo Records".into(),
                    endpoint: "in-process://demo".into(),
                    origin: DataSourceOrigin::LocalDb,
                    row_count: self.seed.customers.len() as u64,
                    freshness: "Static Demo".into(),
                    notes: "Run against live VPN or fossbooks-db for production data".into(),
                }],
            });
        }
        self.queue.push(resp);
    }

    fn poll(&mut self) -> Vec<RpcResponse> {
        std::mem::take(&mut self.queue)
    }
}

pub fn refresh_all(bridge: &mut dyn BackendBridge) {
    bridge.send(RpcRequest::Ping);
    bridge.send(RpcRequest::GetMetrics);
    bridge.send(RpcRequest::ListAccounts);
    bridge.send(RpcRequest::ListCustomers(CUSTOMERS_PAGE));
    bridge.send(RpcRequest::ListVendors(VENDORS_PAGE));
    bridge.send(RpcRequest::ListItems(ITEMS_PAGE));
    bridge.send(RpcRequest::ListInvoices(TXNS_PAGE));
    bridge.send(RpcRequest::ListSalesOrders(TXNS_PAGE));
    bridge.send(RpcRequest::ListPurchaseOrders(TXNS_PAGE));
    bridge.send(RpcRequest::ListBills(TXNS_PAGE));
    bridge.send(RpcRequest::ListLookups);
    bridge.send(RpcRequest::ListSessions);
    bridge.send(RpcRequest::ListDirectoryUsers);
    bridge.send(RpcRequest::GetDirectoryConfig);
    bridge.send(RpcRequest::ListChatMessages);
    bridge.send(RpcRequest::ListWritebackOutbox);
    bridge.send(RpcRequest::ListAuditEntries(PageRequest { offset: 0, limit: 100 }));
    bridge.send(RpcRequest::VerifyAuditChain);
    bridge.send(RpcRequest::ListCompanyUsers);
}

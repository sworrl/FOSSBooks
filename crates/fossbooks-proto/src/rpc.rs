use crate::auth::FjolsvidrHeaders;
use chrono::{DateTime, Utc};
use fossbooks_core::{
    Account, Bill, BillPayment, BuildAssembly, ChatMessage, CheckTxn, Class, CompanyUserAccount,
    Customer, DepositTxn, DirectoryConfig, DirectorySyncStatus, DirectoryUser, Employee,
    InventoryAdjustment, InventorySite, Invoice, Item, JournalEntry, OnboardingRequest,
    PageRequest, PageResponse, PriceLevel, PurchaseOrder, QbWritebackItem, RebuildDataReport,
    ReceivePayment, RegisterEntry, RestoreReport, SalesOrder, SalesTaxCode, SharedRecordRef, Terms,
    TxnSummary, Vendor, VerifyDataReport, WriteMode,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SessionRole {
    QbLiveFileUser,
    #[default]
    FossBooksUser,
    FossBooksReadOnlyViewer,
    ExternalConnector,
}

impl SessionRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::QbLiveFileUser => "QB Company File",
            Self::FossBooksUser => "FOSSBooks R/W",
            Self::FossBooksReadOnlyViewer => "Read-Only Vetting",
            Self::ExternalConnector => "Connector",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataSourceOrigin {
    UrdMirror,
    QbLiveFile,
    BothUrdAndQb,
    LocalDb,
    BlockedGuard,
}

impl DataSourceOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::UrdMirror => "Urðarbrunnr Mirror",
            Self::QbLiveFile => "Live QB Company File",
            Self::BothUrdAndQb => "URD + Live QB",
            Self::LocalDb => "Local FOSSBooks DB",
            Self::BlockedGuard => "Blocked (Read-Only Guard)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataSourceEntry {
    pub entity: String,
    pub endpoint: String,
    pub origin: DataSourceOrigin,
    pub row_count: u64,
    pub freshness: String,
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientTransportKind {
    RdsNamedPipe,
    UnixSocket,
    LanTcp,
    WebHttp,
    PiparrLiveVpn,
    LocalDemo,
}

impl ClientTransportKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::RdsNamedPipe => "RDS Named Pipe",
            Self::UnixSocket => "Unix Socket",
            Self::LanTcp => "LAN TCP",
            Self::WebHttp => "Web UI (HTTP)",
            Self::PiparrLiveVpn => "Live QB + URD Mirror",
            Self::LocalDemo => "Standalone Demo",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: String,
    pub username: String,
    pub workstation: String,
    pub transport: ClientTransportKind,
    pub active_view: String,
    pub last_seen: DateTime<Utc>,
    #[serde(default)]
    pub role: SessionRole,
    #[serde(default)]
    pub source_detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordLockInfo {
    pub record_key: String,
    pub holder_session_id: String,
    pub holder_user: String,
    pub acquired_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreMetricsDto {
    pub company_name: String,
    pub edition: String,
    pub account_count: u64,
    pub customer_count: u64,
    pub vendor_count: u64,
    pub item_count: u64,
    pub invoice_count: u64,
    pub sales_order_count: u64,
    pub purchase_order_count: u64,
    pub journal_seq: u64,
    pub audit_seq: u64,
    pub file_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntryDto {
    pub seq: u64,
    pub timestamp: DateTime<Utc>,
    pub actor: String,
    pub action: String,
    pub entity_ref: String,
    pub payload_sha512: String,
    pub prev_hash: String,
    pub entry_hash: String,
    pub hmac_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainReportDto {
    pub ok: bool,
    pub entries_checked: u64,
    pub tail_seq: u64,
    pub tail_hash: String,
    pub broken_at_seq: Option<u64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupReportDto {
    pub path: String,
    pub bytes_written: u64,
    pub entity_count: u64,
    pub audit_seq: u64,
    pub verified_decrypt: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CondenseReportDto {
    pub cutoff_date: String,
    pub invoices_condensed: u64,
    pub bills_condensed: u64,
    pub payments_condensed: u64,
    pub summary_je_ref: String,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub audit_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcEnvelope {
    pub request_id: u64,
    pub actor: String,
    pub session_id: String,
    pub auth: Option<FjolsvidrHeaders>,
    pub payload: RpcRequest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RpcRequest {
    Ping,
    Heartbeat {
        username: String,
        workstation: String,
        transport: ClientTransportKind,
        active_view: String,
    },
    GetMetrics,
    ListSessions,
    ListAccounts,
    ListCustomers(PageRequest),
    ListVendors(PageRequest),
    ListItems(PageRequest),
    ListInvoices(PageRequest),
    ListSalesOrders(PageRequest),
    ListPurchaseOrders(PageRequest),
    ListBills(PageRequest),
    ListLookups,
    GetCustomerTxns { customer_id: String },
    GetAccountRegister { account_id: String },
    SaveCustomer(Customer),
    SaveVendor(Vendor),
    SaveAccount(Account),
    SaveItem(Item),
    PostInvoice(Invoice),
    PostReceivePayment(ReceivePayment),
    SaveSalesOrder(SalesOrder),
    SavePurchaseOrder(PurchaseOrder),
    PostBill(Bill),
    PayBills(BillPayment),
    PostCheck(CheckTxn),
    PostDeposit(DepositTxn),
    AdjustInventory(InventoryAdjustment),
    BuildAssembly(BuildAssembly),
    PostJournalEntry(JournalEntry),
    ListAuditEntries(PageRequest),
    VerifyAuditChain,
    VerifyData,
    RebuildData,
    RestoreBackup {
        backup_path: String,
        target_path: String,
    },
    ListCompanyUsers,
    AuthenticateUser {
        username: String,
        password: String,
    },
    SaveCompanyUser {
        username: String,
        role: String,
        password: Option<String>,
        is_active: bool,
    },
    DeleteCompanyUser {
        username: String,
    },
    TriggerBackup,
    CondenseData { cutoff_date: String },
    AcquireLock { record_key: String },
    ReleaseLock { record_key: String },
    SetWriteGuard { read_only: bool },
    FetchInvoiceDetail {
        ref_number: String,
        #[serde(default)]
        txn_id: Option<String>,
    },
    ListChatMessages,
    SendChatMessage {
        channel: String,
        to_user: Option<String>,
        body: String,
        attachment: Option<SharedRecordRef>,
    },
    ClaimHandoff { message_id: String },
    CompleteHandoff { message_id: String },
    ListDirectoryUsers,
    GetDirectoryConfig,
    SaveDirectoryConfig(DirectoryConfig),
    SyncDirectory { sync_ad: bool, sync_entra: bool },
    EmailInvoice {
        invoice_ref: String,
        to_email: String,
        subject: String,
        body: String,
        use_o365_graph: bool,
    },
    SetWriteMode(WriteMode),
    ListWritebackOutbox,
    PushWritebackItem { item_id: String },
    SkipWritebackItem { item_id: String },
    PushAllWritebackPending,
    StartEntraOAuthLogin,
    SignOutEntra,
    RunOnboarding { action: OnboardingRequest },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookupsBundle {
    pub terms: Vec<Terms>,
    pub price_levels: Vec<PriceLevel>,
    pub tax_codes: Vec<SalesTaxCode>,
    pub classes: Vec<Class>,
    pub sites: Vec<InventorySite>,
    pub employees: Vec<Employee>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RpcResponse {
    Pong { server_version: String },
    Ack,
    Metrics(StoreMetricsDto),
    Sessions(Vec<SessionInfo>),
    Accounts(Vec<Account>),
    Customers(PageResponse<Customer>),
    Vendors(PageResponse<Vendor>),
    Items(PageResponse<Item>),
    Invoices(PageResponse<Invoice>),
    SalesOrders(PageResponse<SalesOrder>),
    PurchaseOrders(PageResponse<PurchaseOrder>),
    Bills(PageResponse<Bill>),
    Lookups(LookupsBundle),
    CustomerTxns(Vec<TxnSummary>),
    AccountRegister { account_id: String, entries: Vec<RegisterEntry> },
    CustomerSaved(Customer),
    VendorSaved(Vendor),
    AccountSaved(Account),
    ItemSaved(Item),
    InvoicePosted(Invoice),
    PaymentPosted(ReceivePayment),
    SalesOrderSaved(SalesOrder),
    PurchaseOrderSaved(PurchaseOrder),
    BillPosted(Bill),
    BillPaymentPosted(BillPayment),
    CheckPosted(CheckTxn),
    DepositPosted(DepositTxn),
    InventoryAdjusted { item: Item, adj: InventoryAdjustment },
    AssemblyBuilt { assembly: Item, build: BuildAssembly },
    JournalPosted(JournalEntry),
    AuditEntries(PageResponse<AuditEntryDto>),
    ChainReport(ChainReportDto),
    VerifyDataReport(VerifyDataReport),
    RebuildDataReport(RebuildDataReport),
    RestoreReport(RestoreReport),
    CompanyUsers(Vec<CompanyUserAccount>),
    AuthenticatedUser(CompanyUserAccount),
    BackupReport(BackupReportDto),
    CondenseReport(CondenseReportDto),
    LockAcquired(RecordLockInfo),
    WriteGuardState { read_only: bool, note: String },
    InvoiceDetail(Invoice),
    LiveUrdStats {
        company_file: String,
        endpoint: String,
        entity_counts: std::collections::BTreeMap<String, u64>,
    },
    ChatMessages(Vec<ChatMessage>),
    DirectoryUsers {
        users: Vec<DirectoryUser>,
        status: DirectorySyncStatus,
    },
    DirectoryConfigState(DirectoryConfig),
    DataProvenance {
        summary: String,
        entries: Vec<DataSourceEntry>,
    },
    EmailResult {
        ok: bool,
        mode: String,
        message: String,
    },
    WriteModeState {
        mode: WriteMode,
        note: String,
    },
    WritebackOutbox(Vec<QbWritebackItem>),
    OnboardingResult {
        ok: bool,
        db_path: String,
        summary: String,
    },
    Error { code: u16, message: String },
}

pub const MAX_RPC_FRAME_BYTES: usize = 16 * 1024 * 1024;

pub fn encode_frame<T: Serialize>(val: &T) -> Result<Vec<u8>, serde_json::Error> {
    let body = serde_json::to_vec(val)?;
    if body.len() > MAX_RPC_FRAME_BYTES {
        return Err(serde::ser::Error::custom(format!(
            "RPC frame size {} exceeds limit {}",
            body.len(),
            MAX_RPC_FRAME_BYTES
        )));
    }
    let len = body.len() as u32;
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

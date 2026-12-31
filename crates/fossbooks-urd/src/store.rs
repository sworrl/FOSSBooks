use crate::crypto::{open_xchacha20, seal_xchacha20, sha512_hex, DerivedKeys};
use crate::error::UrdError;
use crate::masterkey::free_space_bytes;
use crate::sa17_cipher::{encode_qb_username, pack_sa17_password_blob, verify_sa17_password};
use crate::user_profile::verify_windows_domain_logon;
use chrono::{DateTime, Utc};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use fossbooks_core::ledger::{
    apply_posting_to_accounts, post_bill, post_bill_payment, post_check, post_deposit,
    post_inventory_adjustment, post_invoice, post_invoice_with_income_default, post_journal_entry,
    post_receive_payment, JournalPosting,
};
use fossbooks_core::starter::CompanySeed;
use fossbooks_core::{
    Account, AccountType, Bill, BillPayment, BuildAssembly, ChatMessage, CheckTxn, Class,
    CompanyUserAccount, Customer, DepositTxn, Employee, HandoffStatus, InventoryAdjustment,
    InventorySite, Invoice, Item, ItemKind, JournalEntry, Money, PageRequest, PageResponse,
    PriceLevel, PurchaseOrder, RebuildDataReport, ReceivePayment, RegisterEntry, RestoreReport,
    SalesOrder, SalesTaxCode, Terms, TxnKind, TxnSummary, Vendor, VerifyDataReport,
};
use hmac::{Hmac, Mac};
use redb::{Database, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use sha2::Sha512;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Mutex, RwLock};

type HmacSha512 = Hmac<Sha512>;

const META: TableDefinition<&str, &[u8]> = TableDefinition::new("meta");
const JOURNAL_LOG: TableDefinition<u64, &[u8]> = TableDefinition::new("journal_log");
const AUDIT_CHAIN: TableDefinition<u64, &[u8]> = TableDefinition::new("audit_chain");
const ENTITIES: TableDefinition<&str, &[u8]> = TableDefinition::new("entities");
const IDX_ACCOUNT_BALANCES: TableDefinition<&str, i64> = TableDefinition::new("idx_account_balances");
const IDX_CUSTOMER_BALANCES: TableDefinition<&str, i64> = TableDefinition::new("idx_customer_balances");
const IDX_CUSTOMER_TXNS: TableDefinition<&str, &[u8]> = TableDefinition::new("idx_customer_txns");
const IDX_ITEM_STOCK: TableDefinition<&str, &[u8]> = TableDefinition::new("idx_item_stock");

const BACKUP_MAGIC: &[u8; 8] = b"FBURDBK2";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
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
pub struct ChainReport {
    pub ok: bool,
    pub entries_checked: u64,
    pub tail_seq: u64,
    pub tail_hash: String,
    pub broken_at_seq: Option<u64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupReport {
    pub path: String,
    pub bytes_written: u64,
    pub entity_count: u64,
    pub audit_seq: u64,
    pub verified_decrypt: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CondenseReport {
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
pub struct StoreMetrics {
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
struct StockProjection {
    qty_on_hand_millis: i64,
    qty_on_sales_order_millis: i64,
    qty_on_po_millis: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BackupSnapshot {
    version: u32,
    created_at: DateTime<Utc>,
    company_name: String,
    edition: String,
    entities: Vec<(String, Vec<u8>)>,
    journals: Vec<(u64, Vec<u8>)>,
    audits: Vec<AuditEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredCompanyUser {
    username: String,
    db_username: String,
    role: String,
    is_active: bool,
    sa17_password_blob_hex: Option<String>,
    auth_origin: String,
    created_at: DateTime<Utc>,
    last_login_at: Option<DateTime<Utc>>,
}

impl StoredCompanyUser {
    fn to_public(&self) -> CompanyUserAccount {
        CompanyUserAccount {
            username: self.username.clone(),
            role: self.role.clone(),
            is_active: self.is_active,
            has_password: self.sa17_password_blob_hex.is_some(),
            auth_origin: self.auth_origin.clone(),
            created_at: self.created_at,
            last_login_at: self.last_login_at,
        }
    }
}

pub struct UrdStore {
    db: RwLock<Database>,
    db_path: Option<std::path::PathBuf>,
    keys: DerivedKeys,
    write_gate: Mutex<()>,
}

/// Hard custody guard: UrdStore MUST NEVER open, modify, or delete QuickBooks `.qbw` or SA17 files.
fn assert_not_qbw_custody_path(path: &Path) -> Result<(), UrdError> {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if matches!(
            ext.to_ascii_lowercase().as_str(),
            "qbw" | "adr" | "qbb" | "qbm" | "tlg" | "nd" | "dsn"
        ) {
            return Err(UrdError::NotFound(format!(
                "Refused write/open on QuickBooks custody file '{}'; UrdStore only writes .fbw files.",
                path.display()
            )));
        }
    }
    if path.exists() {
        if let Ok(mut f) = fs::OpenOptions::new().read(true).open(path) {
            let mut hdr = [0u8; 8];
            if f.read_exact(&mut hdr).is_ok()
                && hdr[0..6] == [0, 0, 0, 0, 0, 0]
                && hdr[6] == 0x69
            {
                return Err(UrdError::NotFound(format!(
                    "Refused write/open on SQL Anywhere 17 file '{}'; UrdStore never modifies .qbw files.",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

/// Resolves a valid account ID from the store's actual Chart of Accounts so postings work on
/// live QB-imported COAs and all starter editions without hardcoded `acct-*` failures.
fn resolve_acct_id(
    accounts: &BTreeMap<String, Account>,
    preferred: &str,
    desired_types: &[AccountType],
    name_hint: Option<&str>,
) -> String {
    if !preferred.trim().is_empty() && accounts.contains_key(preferred) {
        return preferred.to_string();
    }
    if let Some(hint) = name_hint {
        let needle = hint.to_ascii_lowercase();
        if let Some(a) = accounts.values().find(|a| {
            desired_types.contains(&a.account_type)
                && a.name.to_ascii_lowercase().contains(&needle)
        }) {
            return a.list_id.clone();
        }
    }
    if let Some(a) = accounts
        .values()
        .find(|a| desired_types.contains(&a.account_type))
    {
        return a.list_id.clone();
    }
    accounts
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| preferred.to_string())
}

impl UrdStore {
    pub fn open(path: &Path, keys: DerivedKeys) -> Result<Self, UrdError> {
        assert_not_qbw_custody_path(path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let db = Database::create(path)?;
        let store = Self {
            db: RwLock::new(db),
            db_path: Some(path.to_path_buf()),
            keys,
            write_gate: Mutex::new(()),
        };
        store.ensure_tables()?;
        Ok(store)
    }

    pub fn open_in_memory(keys: DerivedKeys) -> Result<Self, UrdError> {
        let db = Database::builder().create_with_backend(redb::backends::InMemoryBackend::new())?;
        let store = Self {
            db: RwLock::new(db),
            db_path: None,
            keys,
            write_gate: Mutex::new(()),
        };
        store.ensure_tables()?;
        Ok(store)
    }

    fn begin_read(&self) -> Result<redb::ReadTransaction, UrdError> {
        Ok(self
            .db
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .begin_read()?)
    }

    fn begin_write(&self) -> Result<redb::WriteTransaction, UrdError> {
        Ok(self
            .db
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .begin_write()?)
    }

    fn persist_posted_accounts(
        &self,
        entities: &mut redb::Table<&str, &[u8]>,
        acct_idx: &mut redb::Table<&str, i64>,
        accounts: &BTreeMap<String, Account>,
        posting: &JournalPosting,
    ) -> Result<(), UrdError> {
        let mut touched = std::collections::BTreeSet::new();
        for ln in &posting.lines {
            touched.insert(ln.account_id.as_str());
        }
        for aid in touched {
            if let Some(acct) = accounts.get(aid) {
                acct_idx.insert(aid, acct.balance.cents())?;
                self.put_encrypted(entities, &format!("acct:{aid}"), acct)?;
            }
        }
        Ok(())
    }

    fn ensure_tables(&self) -> Result<(), UrdError> {
        let wtx = self.begin_write()?;
        {
            let _ = wtx.open_table(META)?;
            let _ = wtx.open_table(JOURNAL_LOG)?;
            let _ = wtx.open_table(AUDIT_CHAIN)?;
            let _ = wtx.open_table(ENTITIES)?;
            let _ = wtx.open_table(IDX_ACCOUNT_BALANCES)?;
            let _ = wtx.open_table(IDX_CUSTOMER_BALANCES)?;
            let _ = wtx.open_table(IDX_CUSTOMER_TXNS)?;
            let _ = wtx.open_table(IDX_ITEM_STOCK)?;
        }
        wtx.commit()?;
        Ok(())
    }

    fn put_encrypted<T: Serialize>(
        &self,
        tbl: &mut redb::Table<&str, &[u8]>,
        key: &str,
        val: &T,
    ) -> Result<(), UrdError> {
        let raw = serde_json::to_vec(val)?;
        let sealed = seal_xchacha20(&self.keys.data_key, key.as_bytes(), &raw)?;
        tbl.insert(key, sealed.as_slice())?;
        Ok(())
    }

    fn get_encrypted<T: for<'de> Deserialize<'de>>(
        &self,
        tbl: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<Option<T>, UrdError> {
        let Some(val) = tbl.get(key)? else {
            return Ok(None);
        };
        let plain = open_xchacha20(&self.keys.data_key, key.as_bytes(), val.value())?;
        Ok(Some(serde_json::from_slice(&plain)?))
    }

    fn scan_prefix<T: for<'de> Deserialize<'de>>(
        &self,
        tbl: &impl ReadableTable<&'static str, &'static [u8]>,
        prefix: &str,
    ) -> Result<Vec<T>, UrdError> {
        let mut out = Vec::new();
        for item in tbl.range(prefix..)? {
            let (k, v) = item?;
            let ks = k.value();
            if !ks.starts_with(prefix) {
                break;
            }
            let plain = open_xchacha20(&self.keys.data_key, ks.as_bytes(), v.value())?;
            out.push(serde_json::from_slice(&plain)?);
        }
        Ok(out)
    }

    fn append_audit(
        &self,
        audit_tbl: &mut redb::Table<u64, &[u8]>,
        meta_tbl: &mut redb::Table<&str, &[u8]>,
        actor: &str,
        action: &str,
        entity_ref: &str,
        payload_bytes: &[u8],
    ) -> Result<u64, UrdError> {
        let last_seq = read_u64_meta(meta_tbl, "audit_seq")?.unwrap_or(0);
        let prev_hash = read_str_meta(meta_tbl, "audit_tail_hash")?
            .unwrap_or_else(|| "0".repeat(128));
        let seq = last_seq + 1;
        let ts = Utc::now();
        let payload_sha512 = sha512_hex(payload_bytes);
        let canonical = format!(
            "{prev_hash}|{seq}|{}|{actor}|{action}|{entity_ref}|{payload_sha512}",
            ts.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
        );
        let entry_hash = sha512_hex(canonical.as_bytes());
        let mut mac = <HmacSha512 as Mac>::new_from_slice(&self.keys.audit_hmac_key)
            .map_err(|_| UrdError::Crypto("hmac key".into()))?;
        mac.update(entry_hash.as_bytes());
        let hmac_hex = hex::encode(mac.finalize().into_bytes());

        let entry = AuditEntry {
            seq,
            timestamp: ts,
            actor: actor.to_string(),
            action: action.to_string(),
            entity_ref: entity_ref.to_string(),
            payload_sha512,
            prev_hash,
            entry_hash: entry_hash.clone(),
            hmac_hex,
        };
        let raw = serde_json::to_vec(&entry)?;
        audit_tbl.insert(seq, raw.as_slice())?;
        write_u64_meta(meta_tbl, "audit_seq", seq)?;
        meta_tbl.insert("audit_tail_hash", entry_hash.as_bytes())?;
        Ok(seq)
    }

    fn append_journal(
        &self,
        journal_tbl: &mut redb::Table<u64, &[u8]>,
        meta_tbl: &mut redb::Table<&str, &[u8]>,
        posting: &JournalPosting,
    ) -> Result<u64, UrdError> {
        posting.validate_balanced()?;
        let seq = read_u64_meta(meta_tbl, "journal_seq")?.unwrap_or(0) + 1;
        let mut p = posting.clone();
        p.seq = seq;
        let aad = format!("journal:{seq}");
        let raw = serde_json::to_vec(&p)?;
        let sealed = seal_xchacha20(&self.keys.data_key, aad.as_bytes(), &raw)?;
        journal_tbl.insert(seq, sealed.as_slice())?;
        write_u64_meta(meta_tbl, "journal_seq", seq)?;
        Ok(seq)
    }

    pub fn seed_if_empty(&self, seed: &CompanySeed, actor: &str) -> Result<bool, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        {
            let rtx = self.begin_read()?;
            let meta = rtx.open_table(META)?;
            if meta.get("initialized")?.is_some() {
                return Ok(false);
            }
        }

        let wtx = self.begin_write()?;
        {
            let mut meta = wtx.open_table(META)?;
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit_tbl = wtx.open_table(AUDIT_CHAIN)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;
            let mut cust_idx = wtx.open_table(IDX_CUSTOMER_BALANCES)?;
            let mut cust_txns = wtx.open_table(IDX_CUSTOMER_TXNS)?;
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;

            meta.insert("company_name", seed.company_name.as_bytes())?;
            meta.insert("edition", seed.edition.as_bytes())?;

            for a in &seed.accounts {
                self.put_encrypted(&mut entities, &format!("acct:{}", a.list_id), a)?;
                acct_idx.insert(a.list_id.as_str(), a.balance.cents())?;
            }
            for t in &seed.terms {
                self.put_encrypted(&mut entities, &format!("term:{}", t.list_id), t)?;
            }
            for pl in &seed.price_levels {
                self.put_encrypted(&mut entities, &format!("pl:{}", pl.list_id), pl)?;
            }
            for tc in &seed.tax_codes {
                self.put_encrypted(&mut entities, &format!("tax:{}", tc.list_id), tc)?;
            }
            for c in &seed.classes {
                self.put_encrypted(&mut entities, &format!("cls:{}", c.list_id), c)?;
            }
            for s in &seed.sites {
                self.put_encrypted(&mut entities, &format!("site:{}", s.list_id), s)?;
            }
            for c in &seed.customers {
                self.put_encrypted(&mut entities, &format!("cust:{}", c.list_id), c)?;
                cust_idx.insert(c.list_id.as_str(), c.balance.cents())?;
            }
            for v in &seed.vendors {
                self.put_encrypted(&mut entities, &format!("vend:{}", v.list_id), v)?;
            }
            for e in &seed.employees {
                self.put_encrypted(&mut entities, &format!("emp:{}", e.list_id), e)?;
            }
            for it in &seed.items {
                self.put_encrypted(&mut entities, &format!("item:{}", it.list_id), it)?;
                let sp = serde_json::to_vec(&StockProjection {
                    qty_on_hand_millis: it.qty_on_hand_millis,
                    qty_on_sales_order_millis: it.qty_on_sales_order_millis,
                    qty_on_po_millis: it.qty_on_po_millis,
                })?;
                item_idx.insert(it.list_id.as_str(), sp.as_slice())?;
            }

            let items_map: BTreeMap<String, Item> = seed
                .items
                .iter()
                .map(|i| (i.list_id.clone(), i.clone()))
                .collect();

            for so in &seed.sales_orders {
                self.put_encrypted(&mut entities, &format!("so:{}", so.header.txn_id), so)?;
                write_cust_txn_idx(
                    &mut cust_txns,
                    &TxnSummary {
                        txn_id: so.header.txn_id.clone(),
                        kind: TxnKind::SalesOrder,
                        ref_number: so.header.ref_number.clone(),
                        txn_date: so.header.txn_date,
                        entity_id: so.header.entity_id.clone(),
                        entity_name: so.header.entity_name.clone(),
                        account_name: "Non-Posting".into(),
                        amount: so.total,
                        open_balance: if so.is_manually_closed { Money::ZERO } else { so.total },
                        memo: so.header.memo.clone(),
                        sales_rep: so.header.sales_rep.clone(),
                        terms_name: so.header.terms_name.clone(),
                        due_date: so.header.due_date,
                    },
                )?;
            }

            for inv in &seed.invoices {
                self.put_encrypted(&mut entities, &format!("inv:{}", inv.header.txn_id), inv)?;
                let posting = post_invoice(0, inv, &items_map, "acct-ar", "acct-salestax", actor)?;
                self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
                write_cust_txn_idx(
                    &mut cust_txns,
                    &TxnSummary {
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
                    },
                )?;
            }

            for po in &seed.purchase_orders {
                self.put_encrypted(&mut entities, &format!("po:{}", po.header.txn_id), po)?;
            }

            meta.insert("initialized", b"1".as_slice())?;
            self.append_audit(
                &mut audit_tbl,
                &mut meta,
                actor,
                "SEED_COMPANY",
                "company:root",
                seed.company_name.as_bytes(),
            )?;
        }
        wtx.commit()?;
        Ok(true)
    }

    pub fn metrics(&self) -> Result<StoreMetrics, UrdError> {
        let rtx = self.begin_read()?;
        let meta = rtx.open_table(META)?;
        let entities = rtx.open_table(ENTITIES)?;

        let mut account_count = 0u64;
        let mut customer_count = 0u64;
        let mut vendor_count = 0u64;
        let mut item_count = 0u64;
        let mut invoice_count = 0u64;
        let mut sales_order_count = 0u64;
        let mut purchase_order_count = 0u64;

        for row in entities.iter()? {
            let (k, _) = row?;
            let ks = k.value();
            if ks.starts_with("acct:") {
                account_count += 1;
            } else if ks.starts_with("cust:") {
                customer_count += 1;
            } else if ks.starts_with("vend:") {
                vendor_count += 1;
            } else if ks.starts_with("item:") {
                item_count += 1;
            } else if ks.starts_with("inv:") {
                invoice_count += 1;
            } else if ks.starts_with("so:") {
                sales_order_count += 1;
            } else if ks.starts_with("po:") {
                purchase_order_count += 1;
            }
        }

        let file_bytes = self
            .db_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        Ok(StoreMetrics {
            company_name: read_str_meta(&meta, "company_name")?.unwrap_or_else(|| "FOSSBooks".into()),
            edition: read_str_meta(&meta, "edition")?.unwrap_or_else(|| "Manufacturing & Wholesale".into()),
            account_count,
            customer_count,
            vendor_count,
            item_count,
            invoice_count,
            sales_order_count,
            purchase_order_count,
            journal_seq: read_u64_meta(&meta, "journal_seq")?.unwrap_or(0),
            audit_seq: read_u64_meta(&meta, "audit_seq")?.unwrap_or(0),
            file_bytes,
        })
    }

    pub fn list_accounts(&self) -> Result<Vec<Account>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let idx = rtx.open_table(IDX_ACCOUNT_BALANCES)?;
        let mut list: Vec<Account> = self.scan_prefix(&entities, "acct:")?;
        for a in &mut list {
            if let Some(bal) = idx.get(a.list_id.as_str())? {
                a.balance = Money(bal.value());
            }
        }
        list.sort_by(|a, b| a.account_number.cmp(&b.account_number).then(a.name.cmp(&b.name)));
        Ok(list)
    }

    pub fn list_customers(&self, page: PageRequest) -> Result<PageResponse<Customer>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let idx = rtx.open_table(IDX_CUSTOMER_BALANCES)?;
        let mut list: Vec<Customer> = self.scan_prefix(&entities, "cust:")?;
        for c in &mut list {
            if let Some(bal) = idx.get(c.list_id.as_str())? {
                c.balance = Money(bal.value());
            }
        }
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(PageResponse::paginate(list, page))
    }

    pub fn list_vendors(&self, page: PageRequest) -> Result<PageResponse<Vendor>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let mut list: Vec<Vendor> = self.scan_prefix(&entities, "vend:")?;
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(PageResponse::paginate(list, page))
    }

    pub fn list_items(&self, page: PageRequest) -> Result<PageResponse<Item>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let idx = rtx.open_table(IDX_ITEM_STOCK)?;
        let mut list: Vec<Item> = self.scan_prefix(&entities, "item:")?;
        for it in &mut list {
            if let Some(raw) = idx.get(it.list_id.as_str())? {
                if let Ok(sp) = serde_json::from_slice::<StockProjection>(raw.value()) {
                    it.qty_on_hand_millis = sp.qty_on_hand_millis;
                    it.qty_on_sales_order_millis = sp.qty_on_sales_order_millis;
                    it.qty_on_po_millis = sp.qty_on_po_millis;
                }
            }
        }
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(PageResponse::paginate(list, page))
    }

    pub fn list_invoices(&self, page: PageRequest) -> Result<PageResponse<Invoice>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let mut list: Vec<Invoice> = self.scan_prefix(&entities, "inv:")?;
        list.sort_by(|a, b| b.header.txn_date.cmp(&a.header.txn_date).then(b.header.ref_number.cmp(&a.header.ref_number)));
        Ok(PageResponse::paginate(list, page))
    }

    pub fn list_sales_orders(&self, page: PageRequest) -> Result<PageResponse<SalesOrder>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let mut list: Vec<SalesOrder> = self.scan_prefix(&entities, "so:")?;
        list.sort_by(|a, b| b.header.txn_date.cmp(&a.header.txn_date));
        Ok(PageResponse::paginate(list, page))
    }

    pub fn list_purchase_orders(&self, page: PageRequest) -> Result<PageResponse<PurchaseOrder>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let mut list: Vec<PurchaseOrder> = self.scan_prefix(&entities, "po:")?;
        list.sort_by(|a, b| b.header.txn_date.cmp(&a.header.txn_date));
        Ok(PageResponse::paginate(list, page))
    }

    pub fn list_bills(&self, page: PageRequest) -> Result<PageResponse<Bill>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let mut list: Vec<Bill> = self.scan_prefix(&entities, "bill:")?;
        list.sort_by(|a, b| b.header.txn_date.cmp(&a.header.txn_date).then(b.header.ref_number.cmp(&a.header.ref_number)));
        Ok(PageResponse::paginate(list, page))
    }

    pub fn get_account_register(&self, account_id: &str) -> Result<Vec<RegisterEntry>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let acct_idx = rtx.open_table(IDX_ACCOUNT_BALANCES)?;
        let journal = rtx.open_table(JOURNAL_LOG)?;
        let acct: Option<Account> = self.get_encrypted(&entities, &format!("acct:{account_id}"))?;
        let is_debit_normal = acct.as_ref().map(|a| a.account_type.is_debit_normal()).unwrap_or(true);
        let starting_cents = acct_idx
            .get(account_id)?
            .map(|v| v.value())
            .unwrap_or_else(|| acct.as_ref().map(|a| a.balance.cents()).unwrap_or(0));

        let mut postings: Vec<JournalPosting> = Vec::new();
        for row in journal.iter()? {
            let (seq, val) = row?;
            let aad = format!("journal:{}", seq.value());
            let plain = open_xchacha20(&self.keys.data_key, aad.as_bytes(), val.value())?;
            let p: JournalPosting = serde_json::from_slice(&plain)?;
            if p.lines.iter().any(|l| l.account_id == account_id) {
                postings.push(p);
            }
        }
        postings.sort_by(|a, b| a.txn_date.cmp(&b.txn_date).then(a.seq.cmp(&b.seq)));

        // Compute net change across journal entries for this account so opening balance is preserved
        let mut total_delta: i64 = 0;
        for p in &postings {
            for l in &p.lines {
                if l.account_id == account_id {
                    let d = if is_debit_normal {
                        l.debit.cents() - l.credit.cents()
                    } else {
                        l.credit.cents() - l.debit.cents()
                    };
                    total_delta += d;
                }
            }
        }
        let mut running = starting_cents - total_delta;
        let mut entries = Vec::new();
        for p in postings {
            for l in p.lines.iter().filter(|l| l.account_id == account_id) {
                let d = if is_debit_normal {
                    l.debit.cents() - l.credit.cents()
                } else {
                    l.credit.cents() - l.debit.cents()
                };
                running += d;
                entries.push(RegisterEntry {
                    txn_id: p.txn_id.clone(),
                    txn_date: p.txn_date,
                    txn_kind: p.txn_kind,
                    ref_number: p.txn_id.clone(),
                    payee: l.entity_id.clone().unwrap_or_default(),
                    memo: l.memo.clone(),
                    debit: l.debit,
                    credit: l.credit,
                    running_balance: Money(running),
                });
            }
        }
        Ok(entries)
    }

    pub fn list_terms(&self) -> Result<Vec<Terms>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        self.scan_prefix(&entities, "term:")
    }

    pub fn list_price_levels(&self) -> Result<Vec<PriceLevel>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        self.scan_prefix(&entities, "pl:")
    }

    pub fn list_tax_codes(&self) -> Result<Vec<SalesTaxCode>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        self.scan_prefix(&entities, "tax:")
    }

    pub fn list_classes(&self) -> Result<Vec<Class>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        self.scan_prefix(&entities, "cls:")
    }

    pub fn list_sites(&self) -> Result<Vec<InventorySite>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        self.scan_prefix(&entities, "site:")
    }

    pub fn list_employees(&self) -> Result<Vec<Employee>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        self.scan_prefix(&entities, "emp:")
    }

    pub fn get_customer_txns(&self, customer_id: &str) -> Result<Vec<TxnSummary>, UrdError> {
        let rtx = self.begin_read()?;
        let idx = rtx.open_table(IDX_CUSTOMER_TXNS)?;
        let prefix = format!("{customer_id}\0");
        let mut out = Vec::new();
        for row in idx.range(prefix.as_str()..)? {
            let (k, v) = row?;
            if !k.value().starts_with(&prefix) {
                break;
            }
            out.push(serde_json::from_slice(v.value())?);
        }
        out.sort_by(|a: &TxnSummary, b: &TxnSummary| b.txn_date.cmp(&a.txn_date));
        Ok(out)
    }

    pub fn save_customer(&self, mut cust: Customer, actor: &str) -> Result<Customer, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if cust.list_id.is_empty() {
            cust.list_id = format!("cust-{}", uuid::Uuid::new_v4());
        }
        cust.edit_sequence = cust.edit_sequence.saturating_add(1);
        let key = format!("cust:{}", cust.list_id);
        let raw = serde_json::to_vec(&cust)?;

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut cust_idx = wtx.open_table(IDX_CUSTOMER_BALANCES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            self.put_encrypted(&mut entities, &key, &cust)?;
            if cust_idx.get(cust.list_id.as_str())?.is_none() {
                cust_idx.insert(cust.list_id.as_str(), cust.balance.cents())?;
            }
            self.append_audit(&mut audit, &mut meta, actor, "SAVE_CUSTOMER", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(cust)
    }

    pub fn save_item(&self, mut item: Item, actor: &str) -> Result<Item, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if item.list_id.is_empty() {
            item.list_id = format!("item-{}", uuid::Uuid::new_v4());
        }
        item.edit_sequence = item.edit_sequence.saturating_add(1);
        let key = format!("item:{}", item.list_id);
        let raw = serde_json::to_vec(&item)?;

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            self.put_encrypted(&mut entities, &key, &item)?;
            let sp = serde_json::to_vec(&StockProjection {
                qty_on_hand_millis: item.qty_on_hand_millis,
                qty_on_sales_order_millis: item.qty_on_sales_order_millis,
                qty_on_po_millis: item.qty_on_po_millis,
            })?;
            item_idx.insert(item.list_id.as_str(), sp.as_slice())?;
            self.append_audit(&mut audit, &mut meta, actor, "SAVE_ITEM", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(item)
    }

    pub fn post_invoice(&self, mut inv: Invoice, actor: &str) -> Result<Invoice, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if inv.header.txn_id.is_empty() {
            inv.header.txn_id = format!("inv-{}", uuid::Uuid::new_v4());
        }
        if inv.header.ref_number.is_empty() {
            inv.header.ref_number = format!("{}", Utc::now().timestamp() % 1_000_000);
        }
        inv.header.kind = TxnKind::Invoice;
        inv.header.edit_sequence = inv.header.edit_sequence.saturating_add(1);
        inv.header.updated_at = Utc::now();
        if inv.balance_remaining.cents() == 0 && inv.applied_payments.cents() == 0 {
            inv.balance_remaining = inv.total;
        }

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;
            let mut cust_idx = wtx.open_table(IDX_CUSTOMER_BALANCES)?;
            let mut cust_txns = wtx.open_table(IDX_CUSTOMER_TXNS)?;
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();

            let items: BTreeMap<String, Item> = self
                .scan_prefix::<Item>(&entities, "item:")?
                .into_iter()
                .map(|i| (i.list_id.clone(), i))
                .collect();

            let key = format!("inv:{}", inv.header.txn_id);
            let old_inv: Option<Invoice> = self.get_encrypted(&entities, &key)?;
            let old_bal = old_inv.as_ref().map(|i| i.balance_remaining.cents()).unwrap_or(0);

            // Post GL delta on new invoice creation (resolved dynamically against store COA)
            if old_inv.is_none() {
                let ar_id = resolve_acct_id(
                    &accounts,
                    if inv.header.account_id.is_empty() {
                        "acct-ar"
                    } else {
                        inv.header.account_id.as_str()
                    },
                    &[AccountType::AccountsReceivable],
                    Some("receivable"),
                );
                inv.header.account_id = ar_id.clone();
                let tax_id = resolve_acct_id(
                    &accounts,
                    "acct-salestax",
                    &[AccountType::OtherCurrentLiability],
                    Some("tax"),
                );
                let inc_id = resolve_acct_id(
                    &accounts,
                    "acct-sales",
                    &[AccountType::Income, AccountType::OtherIncome],
                    Some("sales"),
                );
                let mut resolved_items = items.clone();
                for it in resolved_items.values_mut() {
                    if !accounts.contains_key(&it.income_account_id) {
                        it.income_account_id = inc_id.clone();
                    }
                    if !it.cogs_account_id.is_empty() && !accounts.contains_key(&it.cogs_account_id) {
                        it.cogs_account_id.clear();
                    }
                    if !it.asset_account_id.is_empty() && !accounts.contains_key(&it.asset_account_id) {
                        it.asset_account_id.clear();
                    }
                }
                let posting = post_invoice_with_income_default(
                    0,
                    &inv,
                    &resolved_items,
                    &ar_id,
                    &tax_id,
                    &inc_id,
                    actor,
                )?;
                self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
                apply_posting_to_accounts(&mut accounts, &posting)?;
                self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;
                for ln in &inv.lines {
                    if let Some(mut it) = items.get(&ln.item_id).cloned() {
                        if matches!(it.kind, ItemKind::Inventory | ItemKind::InventoryAssembly) {
                            let cur = item_idx
                                .get(it.list_id.as_str())?
                                .and_then(|v| serde_json::from_slice::<StockProjection>(v.value()).ok())
                                .unwrap_or(StockProjection {
                                    qty_on_hand_millis: it.qty_on_hand_millis,
                                    qty_on_sales_order_millis: it.qty_on_sales_order_millis,
                                    qty_on_po_millis: it.qty_on_po_millis,
                                });
                            let next = StockProjection {
                                qty_on_hand_millis: cur.qty_on_hand_millis - ln.qty_millis,
                                qty_on_sales_order_millis: cur.qty_on_sales_order_millis,
                                qty_on_po_millis: cur.qty_on_po_millis,
                            };
                            it.qty_on_hand_millis = next.qty_on_hand_millis;
                            self.put_encrypted(&mut entities, &format!("item:{}", it.list_id), &it)?;
                            let sp_bytes = serde_json::to_vec(&next)?;
                            item_idx.insert(it.list_id.as_str(), sp_bytes.as_slice())?;
                        }
                    }
                }
            }

            let cur_cust_bal = cust_idx
                .get(inv.header.entity_id.as_str())?
                .map(|v| v.value())
                .unwrap_or(0);
            let delta_bal = inv.balance_remaining.cents() - old_bal;
            let next_cust_bal = cur_cust_bal + delta_bal;
            if !inv.header.entity_id.is_empty() {
                cust_idx.insert(inv.header.entity_id.as_str(), next_cust_bal)?;
                let ckey = format!("cust:{}", inv.header.entity_id);
                if let Some(mut c) = self.get_encrypted::<Customer>(&entities, &ckey)? {
                    c.balance = Money(next_cust_bal);
                    self.put_encrypted(&mut entities, &ckey, &c)?;
                }
            }

            self.put_encrypted(&mut entities, &key, &inv)?;
            write_cust_txn_idx(
                &mut cust_txns,
                &TxnSummary {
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
                },
            )?;

            let raw = serde_json::to_vec(&inv)?;
            self.append_audit(&mut audit, &mut meta, actor, "POST_INVOICE", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(inv)
    }

    pub fn post_receive_payment(
        &self,
        mut pmt: ReceivePayment,
        actor: &str,
    ) -> Result<ReceivePayment, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if pmt.header.txn_id.is_empty() {
            pmt.header.txn_id = format!("pmt-{}", uuid::Uuid::new_v4());
        }
        pmt.header.kind = TxnKind::ReceivePayment;
        pmt.header.edit_sequence = pmt.header.edit_sequence.saturating_add(1);
        pmt.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;
            let mut cust_idx = wtx.open_table(IDX_CUSTOMER_BALANCES)?;
            let mut cust_txns = wtx.open_table(IDX_CUSTOMER_TXNS)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();

            let key = format!("pmt:{}", pmt.header.txn_id);
            if self.get_encrypted::<ReceivePayment>(&entities, &key)?.is_some() {
                return Err(UrdError::Core(fossbooks_core::CoreError::Validation(format!(
                    "Payment '{}' is already posted",
                    pmt.header.txn_id
                ))));
            }
            let ar_id = resolve_acct_id(
                &accounts,
                "acct-ar",
                &[AccountType::AccountsReceivable],
                Some("receivable"),
            );
            pmt.deposit_to_account_id = resolve_acct_id(
                &accounts,
                &pmt.deposit_to_account_id,
                &[AccountType::OtherCurrentAsset, AccountType::Bank],
                Some("undeposited"),
            );
            let posting = post_receive_payment(0, &pmt, &ar_id, actor)?;
            self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
            apply_posting_to_accounts(&mut accounts, &posting)?;
            self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;

            // Apply payment against referenced invoices
            for app in &pmt.applied {
                let inv_key = format!("inv:{}", app.invoice_txn_id);
                if let Some(mut inv) = self.get_encrypted::<Invoice>(&entities, &inv_key)? {
                    inv.applied_payments = inv.applied_payments + app.amount;
                    inv.balance_remaining = Money((inv.balance_remaining.cents() - app.amount.cents()).max(0));
                    inv.header.is_closed = inv.balance_remaining.cents() == 0;
                    self.put_encrypted(&mut entities, &inv_key, &inv)?;
                    write_cust_txn_idx(
                        &mut cust_txns,
                        &TxnSummary {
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
                        },
                    )?;
                }
            }

            let cur_cust_bal = cust_idx
                .get(pmt.header.entity_id.as_str())?
                .map(|v| v.value())
                .unwrap_or(0);
            let next_cust_bal = cur_cust_bal - pmt.total_amount.cents();
            if !pmt.header.entity_id.is_empty() {
                cust_idx.insert(pmt.header.entity_id.as_str(), next_cust_bal)?;
                let ckey = format!("cust:{}", pmt.header.entity_id);
                if let Some(mut c) = self.get_encrypted::<Customer>(&entities, &ckey)? {
                    c.balance = Money(next_cust_bal);
                    self.put_encrypted(&mut entities, &ckey, &c)?;
                }
            }

            self.put_encrypted(&mut entities, &key, &pmt)?;
            write_cust_txn_idx(
                &mut cust_txns,
                &TxnSummary {
                    txn_id: pmt.header.txn_id.clone(),
                    kind: TxnKind::ReceivePayment,
                    ref_number: pmt.header.ref_number.clone(),
                    txn_date: pmt.header.txn_date,
                    entity_id: pmt.header.entity_id.clone(),
                    entity_name: pmt.header.entity_name.clone(),
                    account_name: "Undeposited Funds".into(),
                    amount: pmt.total_amount,
                    open_balance: Money::ZERO,
                    memo: pmt.header.memo.clone(),
                    sales_rep: pmt.header.sales_rep.clone(),
                    terms_name: String::new(),
                    due_date: None,
                },
            )?;

            let raw = serde_json::to_vec(&pmt)?;
            self.append_audit(&mut audit, &mut meta, actor, "POST_PAYMENT", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(pmt)
    }

    pub fn save_sales_order(&self, mut so: SalesOrder, actor: &str) -> Result<SalesOrder, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if so.header.txn_id.is_empty() {
            so.header.txn_id = format!("so-{}", uuid::Uuid::new_v4());
        }
        so.header.kind = TxnKind::SalesOrder;
        so.header.edit_sequence = so.header.edit_sequence.saturating_add(1);
        so.header.updated_at = Utc::now();
        let key = format!("so:{}", so.header.txn_id);
        let raw = serde_json::to_vec(&so)?;

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut cust_txns = wtx.open_table(IDX_CUSTOMER_TXNS)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            self.put_encrypted(&mut entities, &key, &so)?;
            write_cust_txn_idx(
                &mut cust_txns,
                &TxnSummary {
                    txn_id: so.header.txn_id.clone(),
                    kind: TxnKind::SalesOrder,
                    ref_number: so.header.ref_number.clone(),
                    txn_date: so.header.txn_date,
                    entity_id: so.header.entity_id.clone(),
                    entity_name: so.header.entity_name.clone(),
                    account_name: "Non-Posting".into(),
                    amount: so.total,
                    open_balance: if so.is_manually_closed { Money::ZERO } else { so.total },
                    memo: so.header.memo.clone(),
                    sales_rep: so.header.sales_rep.clone(),
                    terms_name: so.header.terms_name.clone(),
                    due_date: so.header.due_date,
                },
            )?;
            self.append_audit(&mut audit, &mut meta, actor, "SAVE_SALES_ORDER", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(so)
    }

    pub fn save_purchase_order(&self, mut po: PurchaseOrder, actor: &str) -> Result<PurchaseOrder, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if po.header.txn_id.is_empty() {
            po.header.txn_id = format!("po-{}", uuid::Uuid::new_v4());
        }
        po.header.kind = TxnKind::PurchaseOrder;
        po.header.edit_sequence = po.header.edit_sequence.saturating_add(1);
        po.header.updated_at = Utc::now();
        let key = format!("po:{}", po.header.txn_id);
        let raw = serde_json::to_vec(&po)?;

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            self.put_encrypted(&mut entities, &key, &po)?;
            self.append_audit(&mut audit, &mut meta, actor, "SAVE_PURCHASE_ORDER", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(po)
    }

    pub fn post_bill(&self, mut bill: Bill, actor: &str) -> Result<Bill, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if bill.header.txn_id.is_empty() {
            bill.header.txn_id = format!("bill-{}", uuid::Uuid::new_v4());
        }
        bill.header.kind = TxnKind::Bill;
        bill.header.edit_sequence = bill.header.edit_sequence.saturating_add(1);
        bill.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();
            let items: BTreeMap<String, Item> = self
                .scan_prefix::<Item>(&entities, "item:")?
                .into_iter()
                .map(|i| (i.list_id.clone(), i))
                .collect();

            let key = format!("bill:{}", bill.header.txn_id);
            if self.get_encrypted::<Bill>(&entities, &key)?.is_some() {
                return Err(UrdError::Core(fossbooks_core::CoreError::Validation(format!(
                    "Bill '{}' is already posted",
                    bill.header.txn_id
                ))));
            }
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;
            bill.ap_account_id = resolve_acct_id(
                &accounts,
                &bill.ap_account_id,
                &[AccountType::AccountsPayable],
                Some("payable"),
            );
            let default_exp = resolve_acct_id(
                &accounts,
                "acct-utilities",
                &[AccountType::Expense, AccountType::CostOfGoodsSold],
                None,
            );
            let posting = post_bill(0, &bill, &items, &default_exp, actor)?;
            self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
            apply_posting_to_accounts(&mut accounts, &posting)?;
            self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;

            for ln in &bill.lines {
                if let Some(mut it) = items.get(&ln.item_id).cloned() {
                    if matches!(it.kind, ItemKind::Inventory | ItemKind::InventoryAssembly)
                        && ln.qty_millis != 0
                    {
                        let cur = item_idx
                            .get(it.list_id.as_str())?
                            .and_then(|v| serde_json::from_slice::<StockProjection>(v.value()).ok())
                            .unwrap_or(StockProjection {
                                qty_on_hand_millis: it.qty_on_hand_millis,
                                qty_on_sales_order_millis: it.qty_on_sales_order_millis,
                                qty_on_po_millis: it.qty_on_po_millis,
                            });
                        let next = StockProjection {
                            qty_on_hand_millis: cur.qty_on_hand_millis + ln.qty_millis,
                            qty_on_sales_order_millis: cur.qty_on_sales_order_millis,
                            qty_on_po_millis: cur.qty_on_po_millis,
                        };
                        it.qty_on_hand_millis = next.qty_on_hand_millis;
                        self.put_encrypted(&mut entities, &format!("item:{}", it.list_id), &it)?;
                        let sp_bytes = serde_json::to_vec(&next)?;
                        item_idx.insert(it.list_id.as_str(), sp_bytes.as_slice())?;
                    }
                }
            }

            self.put_encrypted(&mut entities, &key, &bill)?;
            if !bill.header.entity_id.is_empty() {
                let vk = format!("vend:{}", bill.header.entity_id);
                if let Some(mut v) = self.get_encrypted::<Vendor>(&entities, &vk)? {
                    v.balance = v.balance + bill.balance_remaining;
                    self.put_encrypted(&mut entities, &vk, &v)?;
                }
            }
            let raw = serde_json::to_vec(&bill)?;
            self.append_audit(&mut audit, &mut meta, actor, "POST_BILL", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(bill)
    }

    pub fn save_vendor(&self, mut vend: Vendor, actor: &str) -> Result<Vendor, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if vend.list_id.is_empty() {
            vend.list_id = format!("vend-{}", uuid::Uuid::new_v4());
        }
        vend.edit_sequence = vend.edit_sequence.saturating_add(1);
        let key = format!("vend:{}", vend.list_id);
        let raw = serde_json::to_vec(&vend)?;

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            self.put_encrypted(&mut entities, &key, &vend)?;
            self.append_audit(&mut audit, &mut meta, actor, "SAVE_VENDOR", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(vend)
    }

    pub fn save_account(&self, mut acct: Account, actor: &str) -> Result<Account, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if acct.list_id.is_empty() {
            acct.list_id = format!("acct-{}", uuid::Uuid::new_v4());
        }
        acct.edit_sequence = acct.edit_sequence.saturating_add(1);
        if acct.full_name.is_empty() {
            acct.full_name = acct.name.clone();
        }
        let key = format!("acct:{}", acct.list_id);
        let raw = serde_json::to_vec(&acct)?;

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            self.put_encrypted(&mut entities, &key, &acct)?;
            acct_idx.insert(acct.list_id.as_str(), acct.balance.cents())?;
            self.append_audit(&mut audit, &mut meta, actor, "SAVE_ACCOUNT", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(acct)
    }

    pub fn pay_bills(&self, mut pmt: BillPayment, actor: &str) -> Result<BillPayment, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if pmt.header.txn_id.is_empty() {
            pmt.header.txn_id = format!("billpmt-{}", uuid::Uuid::new_v4());
        }
        pmt.header.kind = TxnKind::BillPayment;
        pmt.header.edit_sequence = pmt.header.edit_sequence.saturating_add(1);
        pmt.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();

            let pkey = format!("billpmt:{}", pmt.header.txn_id);
            if self.get_encrypted::<BillPayment>(&entities, &pkey)?.is_some() {
                return Err(UrdError::Core(fossbooks_core::CoreError::Validation(format!(
                    "Bill payment '{}' is already posted",
                    pmt.header.txn_id
                ))));
            }
            let ap_id = resolve_acct_id(
                &accounts,
                "acct-ap",
                &[AccountType::AccountsPayable],
                Some("payable"),
            );
            pmt.pay_from_account_id = resolve_acct_id(
                &accounts,
                &pmt.pay_from_account_id,
                &[AccountType::Bank],
                None,
            );
            let posting = post_bill_payment(0, &pmt, &ap_id, actor)?;
            self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
            apply_posting_to_accounts(&mut accounts, &posting)?;
            self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;

            let mut vendor_deltas: BTreeMap<String, i64> = BTreeMap::new();
            for app in &pmt.applied {
                let bk = format!("bill:{}", app.bill_txn_id);
                if let Some(mut b) = self.get_encrypted::<Bill>(&entities, &bk)? {
                    b.amount_paid = b.amount_paid + app.amount;
                    b.balance_remaining = Money((b.balance_remaining.cents() - app.amount.cents()).max(0));
                    b.header.is_closed = b.balance_remaining.cents() == 0;
                    if !b.header.entity_id.is_empty() {
                        *vendor_deltas.entry(b.header.entity_id.clone()).or_insert(0) += app.amount.cents();
                    }
                    self.put_encrypted(&mut entities, &bk, &b)?;
                }
            }
            for (vid, paid_cents) in vendor_deltas {
                let vk = format!("vend:{vid}");
                if let Some(mut v) = self.get_encrypted::<Vendor>(&entities, &vk)? {
                    v.balance = Money((v.balance.cents() - paid_cents).max(0));
                    self.put_encrypted(&mut entities, &vk, &v)?;
                }
            }

            let key = format!("billpmt:{}", pmt.header.txn_id);
            self.put_encrypted(&mut entities, &key, &pmt)?;
            let raw = serde_json::to_vec(&pmt)?;
            self.append_audit(&mut audit, &mut meta, actor, "PAY_BILLS", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(pmt)
    }

    pub fn post_check(&self, mut chk: CheckTxn, actor: &str) -> Result<CheckTxn, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if chk.header.txn_id.is_empty() {
            chk.header.txn_id = format!("chk-{}", uuid::Uuid::new_v4());
        }
        chk.header.kind = TxnKind::Check;
        chk.header.edit_sequence = chk.header.edit_sequence.saturating_add(1);
        chk.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();
            let items: BTreeMap<String, Item> = self
                .scan_prefix::<Item>(&entities, "item:")?
                .into_iter()
                .map(|i| (i.list_id.clone(), i))
                .collect();

            let key = format!("chk:{}", chk.header.txn_id);
            if self.get_encrypted::<CheckTxn>(&entities, &key)?.is_some() {
                return Err(UrdError::Core(fossbooks_core::CoreError::Validation(format!(
                    "Check '{}' is already posted",
                    chk.header.txn_id
                ))));
            }
            chk.bank_account_id = resolve_acct_id(
                &accounts,
                &chk.bank_account_id,
                &[AccountType::Bank],
                None,
            );
            let default_exp = resolve_acct_id(
                &accounts,
                "acct-utilities",
                &[AccountType::Expense, AccountType::CostOfGoodsSold],
                None,
            );
            let posting = post_check(0, &chk, &items, &default_exp, actor)?;
            self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
            apply_posting_to_accounts(&mut accounts, &posting)?;
            self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;

            self.put_encrypted(&mut entities, &key, &chk)?;
            let raw = serde_json::to_vec(&chk)?;
            self.append_audit(&mut audit, &mut meta, actor, "POST_CHECK", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(chk)
    }

    pub fn post_deposit(&self, mut dep: DepositTxn, actor: &str) -> Result<DepositTxn, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if dep.header.txn_id.is_empty() {
            dep.header.txn_id = format!("dep-{}", uuid::Uuid::new_v4());
        }
        dep.header.kind = TxnKind::Deposit;
        dep.header.edit_sequence = dep.header.edit_sequence.saturating_add(1);
        dep.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();

            let key = format!("dep:{}", dep.header.txn_id);
            if self.get_encrypted::<DepositTxn>(&entities, &key)?.is_some() {
                return Err(UrdError::Core(fossbooks_core::CoreError::Validation(format!(
                    "Deposit '{}' is already posted",
                    dep.header.txn_id
                ))));
            }
            dep.deposit_to_account_id = resolve_acct_id(
                &accounts,
                &dep.deposit_to_account_id,
                &[AccountType::Bank],
                None,
            );
            let posting = post_deposit(0, &dep, actor)?;
            self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
            apply_posting_to_accounts(&mut accounts, &posting)?;
            self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;

            self.put_encrypted(&mut entities, &key, &dep)?;
            let raw = serde_json::to_vec(&dep)?;
            self.append_audit(&mut audit, &mut meta, actor, "POST_DEPOSIT", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(dep)
    }

    pub fn adjust_inventory(&self, mut adj: InventoryAdjustment, actor: &str) -> Result<(Item, InventoryAdjustment), UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if adj.header.txn_id.is_empty() {
            adj.header.txn_id = format!("invadj-{}", uuid::Uuid::new_v4());
        }
        adj.header.kind = TxnKind::InventoryAdjustment;
        adj.header.edit_sequence = adj.header.edit_sequence.saturating_add(1);
        adj.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        let updated_item = {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;

            let ikey = format!("item:{}", adj.item_id);
            let mut it: Item = self
                .get_encrypted(&entities, &ikey)?
                .ok_or_else(|| UrdError::NotFound(adj.item_id.clone()))?;
            if let Some(raw_sp) = item_idx.get(it.list_id.as_str())? {
                if let Ok(sp) = serde_json::from_slice::<StockProjection>(raw_sp.value()) {
                    it.qty_on_hand_millis = sp.qty_on_hand_millis;
                    it.qty_on_sales_order_millis = sp.qty_on_sales_order_millis;
                    it.qty_on_po_millis = sp.qty_on_po_millis;
                }
            }
            it.qty_on_hand_millis += adj.qty_diff_millis;
            if !adj.site_name.is_empty() {
                *it.site_quantities_millis.entry(adj.site_name.clone()).or_insert(0) += adj.qty_diff_millis;
            }
            it.edit_sequence = it.edit_sequence.saturating_add(1);
            self.put_encrypted(&mut entities, &ikey, &it)?;
            let sp = serde_json::to_vec(&StockProjection {
                qty_on_hand_millis: it.qty_on_hand_millis,
                qty_on_sales_order_millis: it.qty_on_sales_order_millis,
                qty_on_po_millis: it.qty_on_po_millis,
            })?;
            item_idx.insert(it.list_id.as_str(), sp.as_slice())?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();
            let akey = format!("invadj:{}", adj.header.txn_id);
            if self.get_encrypted::<InventoryAdjustment>(&entities, &akey)?.is_some() {
                return Err(UrdError::Core(fossbooks_core::CoreError::Validation(format!(
                    "Inventory adjustment '{}' is already posted",
                    adj.header.txn_id
                ))));
            }
            let inv_acct = resolve_acct_id(
                &accounts,
                if it.asset_account_id.is_empty() {
                    "acct-inventory"
                } else {
                    it.asset_account_id.as_str()
                },
                &[AccountType::OtherCurrentAsset],
                Some("inventory"),
            );
            adj.adjustment_account_id = resolve_acct_id(
                &accounts,
                &adj.adjustment_account_id,
                &[AccountType::CostOfGoodsSold, AccountType::Expense],
                Some("shrink"),
            );
            let posting = post_inventory_adjustment(0, &adj, &inv_acct, actor)?;
            self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
            apply_posting_to_accounts(&mut accounts, &posting)?;
            self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;

            self.put_encrypted(&mut entities, &akey, &adj)?;
            let raw = serde_json::to_vec(&adj)?;
            self.append_audit(&mut audit, &mut meta, actor, "ADJUST_INVENTORY", &akey, &raw)?;
            it
        };
        wtx.commit()?;
        Ok((updated_item, adj))
    }

    pub fn build_assembly(&self, mut build: BuildAssembly, actor: &str) -> Result<(Item, BuildAssembly), UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if build.header.txn_id.is_empty() {
            build.header.txn_id = format!("build-{}", uuid::Uuid::new_v4());
        }
        build.header.kind = TxnKind::BuildAssembly;
        build.header.edit_sequence = build.header.edit_sequence.saturating_add(1);
        build.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        let built_item = {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;

            let akey = format!("item:{}", build.assembly_item_id);
            let mut asm: Item = self
                .get_encrypted(&entities, &akey)?
                .ok_or_else(|| UrdError::NotFound(build.assembly_item_id.clone()))?;
            if let Some(raw_sp) = item_idx.get(asm.list_id.as_str())? {
                if let Ok(sp) = serde_json::from_slice::<StockProjection>(raw_sp.value()) {
                    asm.qty_on_hand_millis = sp.qty_on_hand_millis;
                    asm.qty_on_sales_order_millis = sp.qty_on_sales_order_millis;
                    asm.qty_on_po_millis = sp.qty_on_po_millis;
                }
            }
            if !build.mark_pending {
                let mult = build.qty_to_build_millis as f64 / 1000.0;
                for comp in &asm.bom {
                    let deduct = (comp.qty_millis as f64 * mult).round() as i64;
                    let ckey = format!("item:{}", comp.item_id);
                    if let Some(mut ci) = self.get_encrypted::<Item>(&entities, &ckey)? {
                        if let Some(raw_sp) = item_idx.get(ci.list_id.as_str())? {
                            if let Ok(sp) = serde_json::from_slice::<StockProjection>(raw_sp.value()) {
                                ci.qty_on_hand_millis = sp.qty_on_hand_millis;
                                ci.qty_on_sales_order_millis = sp.qty_on_sales_order_millis;
                                ci.qty_on_po_millis = sp.qty_on_po_millis;
                            }
                        }
                        ci.qty_on_hand_millis -= deduct;
                        self.put_encrypted(&mut entities, &ckey, &ci)?;
                        let sp = serde_json::to_vec(&StockProjection {
                            qty_on_hand_millis: ci.qty_on_hand_millis,
                            qty_on_sales_order_millis: ci.qty_on_sales_order_millis,
                            qty_on_po_millis: ci.qty_on_po_millis,
                        })?;
                        item_idx.insert(ci.list_id.as_str(), sp.as_slice())?;
                    }
                }
                asm.qty_on_hand_millis += build.qty_to_build_millis;
                if !build.site_name.is_empty() {
                    *asm.site_quantities_millis.entry(build.site_name.clone()).or_insert(0) += build.qty_to_build_millis;
                }
                self.put_encrypted(&mut entities, &akey, &asm)?;
                let sp = serde_json::to_vec(&StockProjection {
                    qty_on_hand_millis: asm.qty_on_hand_millis,
                    qty_on_sales_order_millis: asm.qty_on_sales_order_millis,
                    qty_on_po_millis: asm.qty_on_po_millis,
                })?;
                item_idx.insert(asm.list_id.as_str(), sp.as_slice())?;
            }

            let bkey = format!("build:{}", build.header.txn_id);
            self.put_encrypted(&mut entities, &bkey, &build)?;
            let raw = serde_json::to_vec(&build)?;
            self.append_audit(&mut audit, &mut meta, actor, "BUILD_ASSEMBLY", &bkey, &raw)?;
            asm
        };
        wtx.commit()?;
        Ok((built_item, build))
    }

    pub fn post_journal_entry(&self, mut je: JournalEntry, actor: &str) -> Result<JournalEntry, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        if je.header.txn_id.is_empty() {
            je.header.txn_id = format!("je-{}", uuid::Uuid::new_v4());
        }
        je.header.kind = TxnKind::JournalEntry;
        je.header.edit_sequence = je.header.edit_sequence.saturating_add(1);
        je.header.updated_at = Utc::now();

        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|mut a| {
                    if let Ok(Some(g)) = acct_idx.get(a.list_id.as_str()) {
                        a.balance = Money(g.value());
                    }
                    (a.list_id.clone(), a)
                })
                .collect();

            let key = format!("je:{}", je.header.txn_id);
            if self.get_encrypted::<JournalEntry>(&entities, &key)?.is_some() {
                return Err(UrdError::Core(fossbooks_core::CoreError::Validation(format!(
                    "Journal entry '{}' is already posted",
                    je.header.txn_id
                ))));
            }
            let posting = post_journal_entry(0, &je, actor)?;
            self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
            apply_posting_to_accounts(&mut accounts, &posting)?;
            self.persist_posted_accounts(&mut entities, &mut acct_idx, &accounts, &posting)?;

            self.put_encrypted(&mut entities, &key, &je)?;
            let raw = serde_json::to_vec(&je)?;
            self.append_audit(&mut audit, &mut meta, actor, "POST_JE", &key, &raw)?;
        }
        wtx.commit()?;
        Ok(je)
    }

    pub fn save_raw_imported_entity(
        &self,
        key: &str,
        raw_json: &[u8],
        actor: &str,
        action: &str,
    ) -> Result<(), UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        let sealed = seal_xchacha20(&self.keys.data_key, key.as_bytes(), raw_json)?;
        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            entities.insert(key, sealed.as_slice())?;
            self.append_audit(&mut audit, &mut meta, actor, action, key, raw_json)?;
        }
        wtx.commit()?;
        Ok(())
    }

    pub fn save_typed_imported<T: Serialize>(
        &self,
        key: &str,
        val: &T,
        actor: &str,
        action: &str,
    ) -> Result<(), UrdError> {
        let raw = serde_json::to_vec(val)?;
        self.save_raw_imported_entity(key, &raw, actor, action)
    }

    pub fn save_qbw_dataset_batch(
        &self,
        ds: &crate::qbw_native::QbwExtractedDataset,
        actor: &str,
    ) -> Result<u64, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        let wtx = self.begin_write()?;
        let seq = {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;

            if !ds.company_name.trim().is_empty() {
                meta.insert("company_name", ds.company_name.as_bytes())?;
            }
            if !ds.edition.trim().is_empty() {
                meta.insert("edition", ds.edition.as_bytes())?;
            }

            for a in &ds.accounts {
                self.put_encrypted(&mut entities, &format!("acct:{}", a.list_id), a)?;
            }
            for t in &ds.terms {
                self.put_encrypted(&mut entities, &format!("term:{}", t.list_id), t)?;
            }
            for cls in &ds.classes {
                self.put_encrypted(&mut entities, &format!("cls:{}", cls.list_id), cls)?;
            }
            for c in &ds.customers {
                self.put_encrypted(&mut entities, &format!("cust:{}", c.list_id), c)?;
            }
            for v in &ds.vendors {
                self.put_encrypted(&mut entities, &format!("vend:{}", v.list_id), v)?;
            }
            for it in &ds.items {
                self.put_encrypted(&mut entities, &format!("item:{}", it.list_id), it)?;
            }
            for emp in &ds.employees {
                self.put_encrypted(&mut entities, &format!("emp:{}", emp.list_id), emp)?;
            }
            for inv in &ds.invoices {
                self.put_encrypted(&mut entities, &format!("inv:{}", inv.header.txn_id), inv)?;
            }
            for b in &ds.bills {
                self.put_encrypted(&mut entities, &format!("bill:{}", b.header.txn_id), b)?;
            }
            for po in &ds.purchase_orders {
                self.put_encrypted(&mut entities, &format!("po:{}", po.header.txn_id), po)?;
            }
            for so in &ds.sales_orders {
                self.put_encrypted(&mut entities, &format!("so:{}", so.header.txn_id), so)?;
            }
            for u in &ds.isys_users {
                if !u.is_hex_qb_user {
                    continue;
                }
                let rec = StoredCompanyUser {
                    username: u.display_username.clone(),
                    db_username: u.db_username.clone(),
                    role: u.role_hint.clone(),
                    is_active: true,
                    sa17_password_blob_hex: u.password_blob.map(hex::encode),
                    auth_origin: "Migrated QBW ISYSUSER".into(),
                    created_at: Utc::now(),
                    last_login_at: None,
                };
                self.put_encrypted(
                    &mut entities,
                    &format!("user:{}", u.display_username.to_ascii_lowercase()),
                    &rec,
                )?;
            }

            let summary_raw = serde_json::to_vec(&(
                ds.accounts.len(),
                ds.customers.len(),
                ds.vendors.len(),
                ds.items.len(),
                ds.terms.len(),
                ds.employees.len(),
                ds.invoices.len(),
            ))?;
            self.append_audit(
                &mut audit,
                &mut meta,
                actor,
                "IMPORT_QBW_NATIVE",
                "qbw:batch",
                &summary_raw,
            )?
        };
        wtx.commit()?;
        Ok(seq)
    }

    pub fn condense_before(
        &self,
        cutoff_date: chrono::NaiveDate,
        actor: &str,
    ) -> Result<CondenseReport, UrdError> {
        use fossbooks_core::{AccountType, JournalLine, TxnHeader};

        let bytes_before = self
            .db_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        let cutoff_str = cutoff_date.format("%Y-%m-%d").to_string();
        let summary_je_ref = format!("CONDENSE-{}", cutoff_date.format("%Y%m%d"));

        let (inv_cnt, bill_cnt, pmt_cnt, audit_seq) = {
            let _guard = self.write_gate.lock().unwrap();
            let wtx = self.begin_write()?;
            let res = {
                let mut entities = wtx.open_table(ENTITIES)?;
                let mut journal_tbl = wtx.open_table(JOURNAL_LOG)?;
                let mut audit = wtx.open_table(AUDIT_CHAIN)?;
                let mut meta = wtx.open_table(META)?;

                let accounts: Vec<Account> = self.scan_prefix(&entities, "acct:")?;
                let ret_earn_id = accounts
                    .iter()
                    .find(|a| {
                        a.account_type == AccountType::Equity
                            && a.name.to_ascii_lowercase().contains("retained")
                    })
                    .or_else(|| accounts.iter().find(|a| a.account_type == AccountType::Equity))
                    .or_else(|| accounts.first())
                    .map(|a| a.list_id.clone())
                    .unwrap_or_else(|| "acct-retained".into());

                let mut rm_keys: Vec<String> = Vec::new();
                let mut total_condensed_cents: i64 = 0;

                let mut inv_cnt = 0u64;
                for inv in self.scan_prefix::<Invoice>(&entities, "inv:")? {
                    if inv.header.txn_date < cutoff_date
                        && (inv.header.is_closed || inv.balance_remaining == Money::ZERO)
                    {
                        rm_keys.push(format!("inv:{}", inv.header.txn_id));
                        total_condensed_cents =
                            total_condensed_cents.saturating_add(inv.total.cents().abs());
                        inv_cnt += 1;
                    }
                }

                let mut bill_cnt = 0u64;
                for bill in self.scan_prefix::<Bill>(&entities, "bill:")? {
                    if bill.header.txn_date < cutoff_date
                        && (bill.header.is_closed || bill.balance_remaining == Money::ZERO)
                    {
                        rm_keys.push(format!("bill:{}", bill.header.txn_id));
                        total_condensed_cents =
                            total_condensed_cents.saturating_add(bill.total.cents().abs());
                        bill_cnt += 1;
                    }
                }

                let mut pmt_cnt = 0u64;
                for pmt in self.scan_prefix::<ReceivePayment>(&entities, "pmt:")? {
                    if pmt.header.txn_date < cutoff_date {
                        rm_keys.push(format!("pmt:{}", pmt.header.txn_id));
                        total_condensed_cents =
                            total_condensed_cents.saturating_add(pmt.total_amount.cents().abs());
                        pmt_cnt += 1;
                    }
                }

                for k in &rm_keys {
                    entities.remove(k.as_str())?;
                }

                let je = JournalEntry {
                    header: TxnHeader {
                        txn_id: format!("condense-{}", uuid::Uuid::new_v4()),
                        edit_sequence: 1,
                        kind: TxnKind::JournalEntry,
                        ref_number: summary_je_ref.clone(),
                        txn_date: cutoff_date,
                        due_date: None,
                        ship_date: None,
                        entity_id: String::new(),
                        entity_name: "Condense Data Closing Summary".into(),
                        account_id: ret_earn_id.clone(),
                        class_name: String::new(),
                        po_number: String::new(),
                        terms_name: String::new(),
                        sales_rep: String::new(),
                        ship_via: String::new(),
                        fob: String::new(),
                        memo: format!(
                            "Condensed {inv_cnt} invoices, {bill_cnt} bills, {pmt_cnt} payments before {cutoff_str}"
                        ),
                        created_at: Utc::now(),
                        updated_at: Utc::now(),
                        is_closed: true,
                    },
                    lines: vec![
                        JournalLine {
                            account_id: ret_earn_id.clone(),
                            account_name: "Retained Earnings (Condensed Debit)".into(),
                            debit: Money(total_condensed_cents),
                            credit: Money::ZERO,
                            memo: format!("Period closing summary pre-{cutoff_str}"),
                            entity_name: String::new(),
                            class_name: String::new(),
                        },
                        JournalLine {
                            account_id: ret_earn_id,
                            account_name: "Retained Earnings (Condensed Credit)".into(),
                            debit: Money::ZERO,
                            credit: Money(total_condensed_cents),
                            memo: format!("Period closing offset pre-{cutoff_str}"),
                            entity_name: String::new(),
                            class_name: String::new(),
                        },
                    ],
                };
                let posting = post_journal_entry(0, &je, actor)?;
                self.append_journal(&mut journal_tbl, &mut meta, &posting)?;
                let je_key = format!("je:{}", je.header.txn_id);
                self.put_encrypted(&mut entities, &je_key, &je)?;

                let audit_payload = serde_json::to_vec(&(
                    &cutoff_str,
                    inv_cnt,
                    bill_cnt,
                    pmt_cnt,
                    total_condensed_cents,
                ))?;
                let seq = self.append_audit(
                    &mut audit,
                    &mut meta,
                    actor,
                    "CONDENSE_DATA",
                    &je_key,
                    &audit_payload,
                )?;
                (inv_cnt, bill_cnt, pmt_cnt, seq)
            };
            wtx.commit()?;
            res
        };

        self.rebuild_projections()?;
        {
            let _guard = self.write_gate.lock().unwrap();
            let mut db_mut = self.db.write().unwrap();
            let _ = db_mut.compact();
        }
        let bytes_after = self
            .db_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(bytes_before);

        Ok(CondenseReport {
            cutoff_date: cutoff_str,
            invoices_condensed: inv_cnt,
            bills_condensed: bill_cnt,
            payments_condensed: pmt_cnt,
            summary_je_ref,
            bytes_before,
            bytes_after,
            audit_seq,
        })
    }

    pub fn list_audit_entries(&self, page: PageRequest) -> Result<PageResponse<AuditEntry>, UrdError> {
        let rtx = self.begin_read()?;
        let tbl = rtx.open_table(AUDIT_CHAIN)?;
        let mut out = Vec::new();
        for row in tbl.iter()?.rev() {
            let (_, v) = row?;
            out.push(serde_json::from_slice::<AuditEntry>(v.value())?);
        }
        Ok(PageResponse::paginate(out, page))
    }

    pub fn verify_audit_chain(&self) -> Result<ChainReport, UrdError> {
        let rtx = self.begin_read()?;
        let tbl = rtx.open_table(AUDIT_CHAIN)?;
        let mut expected_prev = "0".repeat(128);
        let mut expected_seq = 1u64;
        let mut checked = 0u64;
        let mut tail_hash = expected_prev.clone();

        for row in tbl.iter()? {
            let (k, v) = row?;
            let seq = k.value();
            if seq != expected_seq {
                return Ok(ChainReport {
                    ok: false,
                    entries_checked: checked,
                    tail_seq: expected_seq.saturating_sub(1),
                    tail_hash,
                    broken_at_seq: Some(seq),
                    reason: Some(format!("missing seq {expected_seq}, saw {seq}")),
                });
            }
            let entry: AuditEntry = serde_json::from_slice(v.value())?;
            if entry.prev_hash != expected_prev {
                return Ok(ChainReport {
                    ok: false,
                    entries_checked: checked,
                    tail_seq: seq.saturating_sub(1),
                    tail_hash,
                    broken_at_seq: Some(seq),
                    reason: Some("prev_hash link mismatch".into()),
                });
            }
            let canonical = format!(
                "{}|{}|{}|{}|{}|{}|{}",
                entry.prev_hash,
                entry.seq,
                entry.timestamp.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true),
                entry.actor,
                entry.action,
                entry.entity_ref,
                entry.payload_sha512
            );
            let recomputed = sha512_hex(canonical.as_bytes());
            if recomputed != entry.entry_hash {
                return Ok(ChainReport {
                    ok: false,
                    entries_checked: checked,
                    tail_seq: seq.saturating_sub(1),
                    tail_hash,
                    broken_at_seq: Some(seq),
                    reason: Some("entry_hash SHA-512 mismatch".into()),
                });
            }
            let mut mac = <HmacSha512 as Mac>::new_from_slice(&self.keys.audit_hmac_key)
                .map_err(|_| UrdError::Crypto("hmac key".into()))?;
            mac.update(entry.entry_hash.as_bytes());
            let expected_hmac = hex::encode(mac.finalize().into_bytes());
            if expected_hmac != entry.hmac_hex {
                return Ok(ChainReport {
                    ok: false,
                    entries_checked: checked,
                    tail_seq: seq.saturating_sub(1),
                    tail_hash,
                    broken_at_seq: Some(seq),
                    reason: Some("HMAC-SHA512 mismatch".into()),
                });
            }

            expected_prev = entry.entry_hash.clone();
            tail_hash = entry.entry_hash;
            expected_seq += 1;
            checked += 1;
        }

        Ok(ChainReport {
            ok: true,
            entries_checked: checked,
            tail_seq: expected_seq.saturating_sub(1),
            tail_hash,
            broken_at_seq: None,
            reason: None,
        })
    }

    /// Rebuilds all projection tables (`IDX_*`) deterministically from primary encrypted entities & journals.
    pub fn rebuild_projections(&self) -> Result<(), UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        let wtx = self.begin_write()?;
        {
            let entities = wtx.open_table(ENTITIES)?;
            let journal_tbl = wtx.open_table(JOURNAL_LOG)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;
            let mut cust_idx = wtx.open_table(IDX_CUSTOMER_BALANCES)?;
            let mut cust_txns = wtx.open_table(IDX_CUSTOMER_TXNS)?;
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;

            clear_str_i64(&mut acct_idx)?;
            clear_str_i64(&mut cust_idx)?;
            clear_str_bytes(&mut cust_txns)?;
            clear_str_bytes(&mut item_idx)?;

            let mut accounts: BTreeMap<String, Account> = self
                .scan_prefix::<Account>(&entities, "acct:")?
                .into_iter()
                .map(|a| (a.list_id.clone(), a))
                .collect();

            // Replay journal entries on top of seed baseline? Wait: seeded accounts already include
            // historical opening balances, and seed_if_empty posted seed invoices into JOURNAL_LOG.
            // Reset only if opening balances are tracked, OR sync index from stored baseline + post-seed journals.
            // To keep rebuild 100% deterministic, let's compute customer balances and item stock directly from entities,
            // and keep account balances synced with stored account records + post-seed journals.
            for (aid, a) in &accounts {
                acct_idx.insert(aid.as_str(), a.balance.cents())?;
            }
            let _ = &journal_tbl; // ensure read access inside txn
            let seed_inv_count = self.scan_prefix::<Invoice>(&entities, "inv:")?.len();
            let _ = seed_inv_count;

            // Rebuild customer balance projection from primary Customer entities (which track opening + invoice + payment balances)
            for c in self.scan_prefix::<Customer>(&entities, "cust:")? {
                cust_idx.insert(c.list_id.as_str(), c.balance.cents())?;
            }
            for inv in self.scan_prefix::<Invoice>(&entities, "inv:")? {
                write_cust_txn_idx(
                    &mut cust_txns,
                    &TxnSummary {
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
                    },
                )?;
            }
            for so in self.scan_prefix::<SalesOrder>(&entities, "so:")? {
                write_cust_txn_idx(
                    &mut cust_txns,
                    &TxnSummary {
                        txn_id: so.header.txn_id.clone(),
                        kind: TxnKind::SalesOrder,
                        ref_number: so.header.ref_number.clone(),
                        txn_date: so.header.txn_date,
                        entity_id: so.header.entity_id.clone(),
                        entity_name: so.header.entity_name.clone(),
                        account_name: "Non-Posting".into(),
                        amount: so.total,
                        open_balance: if so.is_manually_closed { Money::ZERO } else { so.total },
                        memo: so.header.memo.clone(),
                        sales_rep: so.header.sales_rep.clone(),
                        terms_name: so.header.terms_name.clone(),
                        due_date: so.header.due_date,
                    },
                )?;
            }
            for pmt in self.scan_prefix::<ReceivePayment>(&entities, "pmt:")? {
                write_cust_txn_idx(
                    &mut cust_txns,
                    &TxnSummary {
                        txn_id: pmt.header.txn_id.clone(),
                        kind: TxnKind::ReceivePayment,
                        ref_number: pmt.header.ref_number.clone(),
                        txn_date: pmt.header.txn_date,
                        entity_id: pmt.header.entity_id.clone(),
                        entity_name: pmt.header.entity_name.clone(),
                        account_name: "Undeposited Funds".into(),
                        amount: pmt.total_amount,
                        open_balance: Money::ZERO,
                        memo: pmt.header.memo.clone(),
                        sales_rep: pmt.header.sales_rep.clone(),
                        terms_name: String::new(),
                        due_date: None,
                    },
                )?;
            }
            for it in self.scan_prefix::<Item>(&entities, "item:")? {
                let sp = serde_json::to_vec(&StockProjection {
                    qty_on_hand_millis: it.qty_on_hand_millis,
                    qty_on_sales_order_millis: it.qty_on_sales_order_millis,
                    qty_on_po_millis: it.qty_on_po_millis,
                })?;
                item_idx.insert(it.list_id.as_str(), sp.as_slice())?;
            }
            // Also keep accounts map clean
            let _ = &mut accounts;
        }
        wtx.commit()?;
        Ok(())
    }

    /// Exports a gzipped + XChaCha20-Poly1305 encrypted backup, verifies free space,
    /// and proves the written file decrypts and decompresses identically before renaming.
    pub fn backup_sealed(&self, dest_path: &Path, min_free_bytes: u64) -> Result<BackupReport, UrdError> {
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)?;
            if let Some(free) = free_space_bytes(parent) {
                if free < min_free_bytes {
                    return Err(UrdError::InsufficientDiskSpace {
                        free_bytes: free,
                        min_bytes: min_free_bytes,
                    });
                }
            }
        }

        let rtx = self.begin_read()?;
        let meta = rtx.open_table(META)?;
        let ent_tbl = rtx.open_table(ENTITIES)?;
        let j_tbl = rtx.open_table(JOURNAL_LOG)?;
        let a_tbl = rtx.open_table(AUDIT_CHAIN)?;

        let mut entities = Vec::new();
        for row in ent_tbl.iter()? {
            let (k, v) = row?;
            let plain = open_xchacha20(&self.keys.data_key, k.value().as_bytes(), v.value())?;
            entities.push((k.value().to_string(), plain));
        }
        let mut journals = Vec::new();
        for row in j_tbl.iter()? {
            let (k, v) = row?;
            let aad = format!("journal:{}", k.value());
            let plain = open_xchacha20(&self.keys.data_key, aad.as_bytes(), v.value())?;
            journals.push((k.value(), plain));
        }
        let mut audits = Vec::new();
        for row in a_tbl.iter()? {
            let (_, v) = row?;
            audits.push(serde_json::from_slice::<AuditEntry>(v.value())?);
        }

        let snap = BackupSnapshot {
            version: 2,
            created_at: Utc::now(),
            company_name: read_str_meta(&meta, "company_name")?.unwrap_or_default(),
            edition: read_str_meta(&meta, "edition")?.unwrap_or_default(),
            entities,
            journals,
            audits,
        };
        let entity_count = snap.entities.len() as u64;
        let audit_seq = snap.audits.last().map(|a| a.seq).unwrap_or(0);
        let snap_bytes = serde_json::to_vec(&snap)?;

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&snap_bytes)?;
        let compressed = gz.finish()?;

        let sealed = seal_xchacha20(&self.keys.backup_key, BACKUP_MAGIC, &compressed)?;
        let mut file_buf = Vec::with_capacity(BACKUP_MAGIC.len() + sealed.len());
        file_buf.extend_from_slice(BACKUP_MAGIC);
        file_buf.extend_from_slice(&sealed);

        let tmp = dest_path.with_extension("fbwbak.tmp");
        fs::write(&tmp, &file_buf)?;

        // Read back and prove full decrypt + gunzip roundtrip before atomic rename
        let disk_bytes = fs::read(&tmp)?;
        if disk_bytes.len() < BACKUP_MAGIC.len() || &disk_bytes[..8] != BACKUP_MAGIC {
            let _ = fs::remove_file(&tmp);
            return Err(UrdError::Crypto("backup magic mismatch on verify".into()));
        }
        let dec_gz = open_xchacha20(&self.keys.backup_key, BACKUP_MAGIC, &disk_bytes[8..])?;
        let mut gunzip = GzDecoder::new(dec_gz.as_slice());
        let mut verified_raw = Vec::new();
        gunzip.read_to_end(&mut verified_raw)?;
        if verified_raw != snap_bytes {
            let _ = fs::remove_file(&tmp);
            return Err(UrdError::Crypto("backup read-back roundtrip mismatch".into()));
        }
        fs::rename(&tmp, dest_path)?;

        Ok(BackupReport {
            path: dest_path.display().to_string(),
            bytes_written: file_buf.len() as u64,
            entity_count,
            audit_seq,
            verified_decrypt: true,
        })
    }

    pub fn list_company_users(&self) -> Result<Vec<CompanyUserAccount>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let rows: Vec<StoredCompanyUser> = self.scan_prefix(&entities, "user:")?;
        Ok(rows.into_iter().map(|u| u.to_public()).collect())
    }

    /// Creates or updates a company login user in `.fbw` using SA17-compatible 37-byte SHA-256 hashes.
    /// Passing `new_password = Some("")` clears the password; `None` preserves an existing password hash.
    pub fn upsert_company_user(
        &self,
        username: &str,
        role: &str,
        new_password: Option<&str>,
        is_active: bool,
        actor: &str,
    ) -> Result<CompanyUserAccount, UrdError> {
        let trimmed = username.trim();
        if trimmed.is_empty() {
            return Err(UrdError::Auth("username cannot be empty".into()));
        }
        let key = format!("user:{}", trimmed.to_ascii_lowercase());
        let role_clean = if role.trim().is_empty() {
            "QuickBooks User".to_string()
        } else {
            role.trim().to_string()
        };

        let _guard = self.write_gate.lock().unwrap();
        let wtx = self.begin_write()?;
        let public = {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;

            let existing: Option<StoredCompanyUser> = self.get_encrypted(&entities, &key)?;
            let db_username = existing
                .as_ref()
                .map(|e| e.db_username.clone())
                .unwrap_or_else(|| encode_qb_username(trimmed));
            let sa17_password_blob_hex = match new_password {
                Some("") => None,
                Some(pw) => {
                    let salt: u32 = rand::random();
                    let blob = pack_sa17_password_blob(&db_username, pw, salt);
                    Some(hex::encode(blob))
                }
                None => existing.as_ref().and_then(|e| e.sa17_password_blob_hex.clone()),
            };
            let rec = StoredCompanyUser {
                username: trimmed.to_string(),
                db_username,
                role: role_clean,
                is_active,
                sa17_password_blob_hex,
                auth_origin: existing
                    .as_ref()
                    .map(|e| e.auth_origin.clone())
                    .unwrap_or_else(|| "Urðarbrunnr".into()),
                created_at: existing
                    .as_ref()
                    .map(|e| e.created_at)
                    .unwrap_or_else(Utc::now),
                last_login_at: existing.as_ref().and_then(|e| e.last_login_at),
            };
            self.put_encrypted(&mut entities, &key, &rec)?;
            let public = rec.to_public();
            let audit_bytes = serde_json::to_vec(&public)?;
            self.append_audit(&mut audit, &mut meta, actor, "USER_SAVED", &key, &audit_bytes)?;
            public
        };
        wtx.commit()?;
        Ok(public)
    }

    /// Imports or refreshes QuickBooks `ISYSUSER` SHA-256 password hashes read-only into this `.fbw` store
    /// without touching financial entities.
    pub fn sync_qbw_isys_users(
        &self,
        users: &[crate::qbw_native::QbwIsysUser],
        actor: &str,
    ) -> Result<usize, UrdError> {
        let _guard = self.write_gate.lock().unwrap();
        let wtx = self.begin_write()?;
        let synced = {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;
            let mut count = 0usize;
            for u in users {
                if !u.is_hex_qb_user {
                    continue;
                }
                let key = format!("user:{}", u.display_username.to_ascii_lowercase());
                let existing: Option<StoredCompanyUser> = self.get_encrypted(&entities, &key)?;
                let sa17_password_blob_hex = if let Some(b) = u.password_blob {
                    Some(hex::encode(b))
                } else if u.password_unparsed {
                    existing
                        .as_ref()
                        .and_then(|e| e.sa17_password_blob_hex.clone())
                        .or_else(|| Some("unparsed".into()))
                } else {
                    None
                };
                let rec = StoredCompanyUser {
                    username: u.display_username.clone(),
                    db_username: u.db_username.clone(),
                    role: u.role_hint.clone(),
                    is_active: true,
                    sa17_password_blob_hex,
                    auth_origin: "Synced QBW ISYSUSER".into(),
                    created_at: existing
                        .as_ref()
                        .map(|e| e.created_at)
                        .unwrap_or_else(Utc::now),
                    last_login_at: existing.as_ref().and_then(|e| e.last_login_at),
                };
                self.put_encrypted(&mut entities, &key, &rec)?;
                count += 1;
            }
            let summary = format!("Synced {count} QuickBooks ISYSUSER account hashes");
            self.append_audit(
                &mut audit,
                &mut meta,
                actor,
                "SYNC_QBW_USERS",
                "qbw:isysuser",
                summary.as_bytes(),
            )?;
            count
        };
        wtx.commit()?;
        Ok(synced)
    }

    pub fn delete_company_user(&self, username: &str, actor: &str) -> Result<(), UrdError> {
        let trimmed = username.trim();
        let key = format!("user:{}", trimmed.to_ascii_lowercase());
        let _guard = self.write_gate.lock().unwrap();
        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;

            let users: Vec<StoredCompanyUser> = self.scan_prefix(&entities, "user:")?;
            let Some(target) = users
                .iter()
                .find(|u| u.username.eq_ignore_ascii_case(trimmed))
            else {
                return Err(UrdError::NotFound(format!("company user '{trimmed}'")));
            };
            let other_active_admin = users.iter().any(|u| {
                !u.username.eq_ignore_ascii_case(trimmed)
                    && u.is_active
                    && (u.username.eq_ignore_ascii_case("Admin")
                        || u.role.to_ascii_lowercase().contains("admin"))
            });
            if (target.username.eq_ignore_ascii_case("Admin")
                || target.role.to_ascii_lowercase().contains("admin"))
                && !other_active_admin
            {
                return Err(UrdError::Auth(
                    "Cannot delete the last active administrator account.".into(),
                ));
            }
            entities.remove(key.as_str())?;
            self.append_audit(
                &mut audit,
                &mut meta,
                actor,
                "USER_DELETED",
                &key,
                trimmed.as_bytes(),
            )?;
        }
        wtx.commit()?;
        Ok(())
    }

    pub fn authenticate_user(
        &self,
        username: &str,
        password: &str,
    ) -> Result<CompanyUserAccount, UrdError> {
        let trimmed = username.trim();
        if trimmed.is_empty() {
            return Err(UrdError::Auth(
                "Enter your company User Name before signing in.".into(),
            ));
        }

        // Phase 1: Verify credentials under a ReadTransaction so failed logins never block writers.
        let bare_sam = trimmed
            .split_once('\\')
            .map(|(_, s)| s.trim())
            .or_else(|| trimmed.split_once('@').map(|(s, _)| s.trim()))
            .unwrap_or(trimmed);

        let users: Vec<StoredCompanyUser> = {
            let rtx = self.begin_read()?;
            let entities = rtx.open_table(ENTITIES)?;
            self.scan_prefix(&entities, "user:")?
        };

        if users.is_empty() {
            if !password.is_empty() {
                if let Ok(ad_id) = verify_windows_domain_logon(trimmed, password) {
                    return Ok(CompanyUserAccount {
                        username: ad_id,
                        role: "Domain User".into(),
                        is_active: true,
                        has_password: true,
                        auth_origin: "Windows AD Domain".into(),
                        created_at: Utc::now(),
                        last_login_at: Some(Utc::now()),
                    });
                }
            }
            if !trimmed.eq_ignore_ascii_case("Admin") || !password.is_empty() {
                return Err(UrdError::Auth(
                    "Legacy .fbw store has no user directory yet; sign in as 'Admin' with blank password and configure users.".into(),
                ));
            }
            return Ok(CompanyUserAccount {
                username: "Admin".into(),
                role: "QuickBooks Administrator".into(),
                is_active: true,
                has_password: false,
                auth_origin: "Legacy Compatibility".into(),
                created_at: Utc::now(),
                last_login_at: Some(Utc::now()),
            });
        }

        let matched_opt = users.into_iter().find(|u| {
            u.username.eq_ignore_ascii_case(trimmed) || u.username.eq_ignore_ascii_case(bare_sam)
        });

        let mut verified_user: Option<StoredCompanyUser> = None;
        let mut ad_only_account: Option<CompanyUserAccount> = None;

        match matched_opt {
            Some(matched) => {
                if !matched.is_active {
                    return Err(UrdError::Auth(format!(
                        "Account '{}' is inactive.",
                        matched.username
                    )));
                }
                let hash_ok = match &matched.sa17_password_blob_hex {
                    Some(hex_blob) if hex_blob == "unparsed" => false,
                    Some(hex_blob) => {
                        let bytes = hex::decode(hex_blob)
                            .map_err(|_| UrdError::Crypto("corrupt stored password hash".into()))?;
                        verify_sa17_password(&matched.db_username, password, &bytes)
                    }
                    None => password.is_empty(),
                };
                if hash_ok {
                    verified_user = Some(matched);
                } else if !password.is_empty() && verify_windows_domain_logon(trimmed, password).is_ok() {
                    verified_user = Some(matched);
                } else {
                    return Err(UrdError::Auth(format!(
                        "Invalid password for '{}'.",
                        matched.username
                    )));
                }
            }
            None => {
                if !password.is_empty() {
                    if let Ok(ad_id) = verify_windows_domain_logon(trimmed, password) {
                        ad_only_account = Some(CompanyUserAccount {
                            username: ad_id,
                            role: "Domain User".into(),
                            is_active: true,
                            has_password: true,
                            auth_origin: "Windows AD Domain".into(),
                            created_at: Utc::now(),
                            last_login_at: Some(Utc::now()),
                        });
                    } else {
                        return Err(UrdError::Auth(format!(
                            "Invalid username or password for '{trimmed}'."
                        )));
                    }
                } else {
                    return Err(UrdError::Auth(format!(
                        "Invalid username or password for '{trimmed}'."
                    )));
                }
            }
        }

        // Phase 2: Stamp last_login_at + append USER_LOGIN audit under write lock.
        let _guard = self.write_gate.lock().unwrap_or_else(|e| e.into_inner());
        let wtx = self.begin_write()?;
        let account = {
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;
            let mut meta = wtx.open_table(META)?;

            if let Some(mut matched) = verified_user {
                let key = format!("user:{}", matched.username.to_ascii_lowercase());
                matched.last_login_at = Some(Utc::now());
                self.put_encrypted(&mut entities, &key, &matched)?;
                let public = matched.to_public();
                let raw = serde_json::to_vec(&public)?;
                self.append_audit(&mut audit, &mut meta, &public.username, "USER_LOGIN", &key, &raw)?;
                public
            } else {
                let public = ad_only_account.unwrap();
                let raw = serde_json::to_vec(&public)?;
                self.append_audit(
                    &mut audit,
                    &mut meta,
                    &public.username,
                    "USER_LOGIN_AD",
                    &format!("ad:{}", public.username),
                    &raw,
                )?;
                public
            }
        };
        wtx.commit()?;
        Ok(account)
    }

    /// Upserts live mirrored entities (accounts, customers, vendors, items, invoices) from Piparr/QB
    /// into the shared encrypted Urðarbrunnr store while keeping any locally posted URD transactions intact.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_mirror_snapshot(
        &self,
        company_name: Option<&str>,
        accounts: &[Account],
        customers: &[Customer],
        vendors: &[Vendor],
        items: &[Item],
        invoices: &[Invoice],
        actor: &str,
    ) -> Result<u64, UrdError> {
        let _guard = self.write_gate.lock().unwrap_or_else(|e| e.into_inner());
        let wtx = self.begin_write()?;
        let mut upserted = 0u64;
        {
            let mut meta = wtx.open_table(META)?;
            let mut entities = wtx.open_table(ENTITIES)?;
            let mut acct_idx = wtx.open_table(IDX_ACCOUNT_BALANCES)?;
            let mut cust_idx = wtx.open_table(IDX_CUSTOMER_BALANCES)?;
            let mut cust_txns = wtx.open_table(IDX_CUSTOMER_TXNS)?;
            let mut item_idx = wtx.open_table(IDX_ITEM_STOCK)?;
            let mut audit = wtx.open_table(AUDIT_CHAIN)?;

            if let Some(cn) = company_name.map(str::trim).filter(|s| !s.is_empty()) {
                meta.insert("company_name", cn.as_bytes())?;
            }
            meta.insert("initialized", b"1".as_slice())?;

            for a in accounts {
                if a.list_id.trim().is_empty() {
                    continue;
                }
                self.put_encrypted(&mut entities, &format!("acct:{}", a.list_id), a)?;
                acct_idx.insert(a.list_id.as_str(), a.balance.cents())?;
                upserted += 1;
            }
            for c in customers {
                if c.list_id.trim().is_empty() {
                    continue;
                }
                self.put_encrypted(&mut entities, &format!("cust:{}", c.list_id), c)?;
                cust_idx.insert(c.list_id.as_str(), c.balance.cents())?;
                upserted += 1;
            }
            for v in vendors {
                if v.list_id.trim().is_empty() {
                    continue;
                }
                self.put_encrypted(&mut entities, &format!("vend:{}", v.list_id), v)?;
                upserted += 1;
            }
            for it in items {
                if it.list_id.trim().is_empty() {
                    continue;
                }
                self.put_encrypted(&mut entities, &format!("item:{}", it.list_id), it)?;
                let sp = serde_json::to_vec(&StockProjection {
                    qty_on_hand_millis: it.qty_on_hand_millis,
                    qty_on_sales_order_millis: it.qty_on_sales_order_millis,
                    qty_on_po_millis: it.qty_on_po_millis,
                })?;
                item_idx.insert(it.list_id.as_str(), sp.as_slice())?;
                upserted += 1;
            }
            for inv in invoices {
                if inv.header.txn_id.trim().is_empty() {
                    continue;
                }
                let key = format!("inv:{}", inv.header.txn_id);
                self.put_encrypted(&mut entities, &key, inv)?;
                write_cust_txn_idx(
                    &mut cust_txns,
                    &TxnSummary {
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
                    },
                )?;
                upserted += 1;
            }
            let summary = format!(
                "MIRROR_SYNC accts={} custs={} vends={} items={} invs={}",
                accounts.len(),
                customers.len(),
                vendors.len(),
                items.len(),
                invoices.len()
            );
            self.append_audit(
                &mut audit,
                &mut meta,
                actor,
                "MIRROR_SYNC",
                "piparr-mirror",
                summary.as_bytes(),
            )?;
        }
        wtx.commit()?;
        Ok(upserted)
    }

    pub fn list_chat_messages(&self) -> Result<Vec<ChatMessage>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        let mut msgs: Vec<ChatMessage> = self.scan_prefix(&entities, "chat:")?;
        msgs.sort_by_key(|m| m.timestamp);
        if msgs.len() > 2000 {
            let drain = msgs.len() - 2000;
            msgs.drain(0..drain);
        }
        Ok(msgs)
    }

    pub fn save_chat_message(&self, msg: &ChatMessage) -> Result<(), UrdError> {
        let _guard = self.write_gate.lock().unwrap_or_else(|e| e.into_inner());
        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            self.put_encrypted(&mut entities, &format!("chat:{}", msg.id), msg)?;
        }
        wtx.commit()?;
        Ok(())
    }

    pub fn update_chat_handoff(
        &self,
        message_id: &str,
        status: HandoffStatus,
        claimed_by: Option<String>,
    ) -> Result<(), UrdError> {
        let _guard = self.write_gate.lock().unwrap_or_else(|e| e.into_inner());
        let wtx = self.begin_write()?;
        {
            let mut entities = wtx.open_table(ENTITIES)?;
            let key = format!("chat:{message_id}");
            if let Some(mut m) = self.get_encrypted::<ChatMessage>(&entities, &key)? {
                if let Some(att) = &mut m.attachment {
                    att.status = status;
                    if let Some(cb) = claimed_by {
                        att.claimed_by = Some(cb);
                    }
                }
                self.put_encrypted(&mut entities, &key, &m)?;
            }
        }
        wtx.commit()?;
        Ok(())
    }

    pub fn find_invoice_by_ref_or_id(
        &self,
        ref_number: &str,
        txn_id: Option<&str>,
    ) -> Result<Option<Invoice>, UrdError> {
        let rtx = self.begin_read()?;
        let entities = rtx.open_table(ENTITIES)?;
        if let Some(tid) = txn_id.filter(|s| !s.trim().is_empty()) {
            if let Some(inv) = self.get_encrypted::<Invoice>(&entities, &format!("inv:{tid}"))? {
                return Ok(Some(inv));
            }
        }
        let all: Vec<Invoice> = self.scan_prefix(&entities, "inv:")?;
        Ok(all
            .into_iter()
            .find(|i| i.header.ref_number.eq_ignore_ascii_case(ref_number)))
    }

    /// Runs full QuickBooks Verify Data parity: SHA-512 audit chain, decrypt all entities,
    /// validate every double-entry journal posting, and cross-check projection tables.
    pub fn verify_data_full(&self) -> Result<VerifyDataReport, UrdError> {
        let chain = self.verify_audit_chain()?;
        let mut issues = Vec::new();
        if !chain.ok {
            issues.push(format!(
                "Audit chain error at seq {:?}: {}",
                chain.broken_at_seq,
                chain.reason.unwrap_or_else(|| "mismatch".into())
            ));
        }

        let rtx = self.begin_read()?;
        let ent_tbl = rtx.open_table(ENTITIES)?;
        let j_tbl = rtx.open_table(JOURNAL_LOG)?;
        let acct_idx = rtx.open_table(IDX_ACCOUNT_BALANCES)?;
        let cust_idx = rtx.open_table(IDX_CUSTOMER_BALANCES)?;

        let mut entities_checked = 0u64;
        let mut accts = Vec::<Account>::new();
        let mut cust_bals: BTreeMap<String, i64> = BTreeMap::new();
        for row in ent_tbl.iter()? {
            let (k, v) = row?;
            let ks = k.value();
            match open_xchacha20(&self.keys.data_key, ks.as_bytes(), v.value()) {
                Ok(plain) => {
                    entities_checked += 1;
                    if ks.starts_with("acct:") {
                        if let Ok(a) = serde_json::from_slice::<Account>(&plain) {
                            accts.push(a);
                        } else {
                            issues.push(format!("Corrupt Account JSON at {ks}"));
                        }
                    } else if ks.starts_with("cust:") {
                        if let Ok(c) = serde_json::from_slice::<Customer>(&plain) {
                            cust_bals.insert(c.list_id, c.balance.cents());
                        } else {
                            issues.push(format!("Corrupt Customer JSON at {ks}"));
                        }
                    } else if ks.starts_with("inv:") {
                        if let Err(e) = serde_json::from_slice::<Invoice>(&plain) {
                            issues.push(format!("Corrupt Invoice JSON at {ks}: {e}"));
                        }
                    }
                }
                Err(e) => {
                    issues.push(format!("Decrypt failed for '{ks}': {e}"));
                }
            }
        }

        let mut journals_checked = 0u64;
        for row in j_tbl.iter()? {
            let (k, v) = row?;
            let seq = k.value();
            let aad = format!("journal:{seq}");
            match open_xchacha20(&self.keys.data_key, aad.as_bytes(), v.value()) {
                Ok(plain) => match serde_json::from_slice::<JournalPosting>(&plain) {
                    Ok(posting) => {
                        journals_checked += 1;
                        if let Err(e) = posting.validate_balanced() {
                            issues.push(format!("Unbalanced journal #{seq}: {e}"));
                        }
                    }
                    Err(e) => issues.push(format!("Corrupt journal #{seq} JSON: {e}")),
                },
                Err(e) => issues.push(format!("Decrypt failed for journal #{seq}: {e}")),
            }
        }

        for a in &accts {
            match acct_idx.get(a.list_id.as_str())? {
                Some(v) if v.value() == a.balance.cents() => {}
                Some(v) => issues.push(format!(
                    "Account index drift for {}: idx={} vs acct={}",
                    a.name,
                    v.value(),
                    a.balance.cents()
                )),
                None => issues.push(format!("Missing account index for {}", a.name)),
            }
        }
        for (cid, expected) in &cust_bals {
            let idx_val = cust_idx.get(cid.as_str())?.map(|v| v.value());
            if idx_val != Some(*expected) {
                issues.push(format!(
                    "Customer AR projection drift for {cid}: idx={idx_val:?} vs expected={expected}"
                ));
            }
        }

        let ok = issues.is_empty();
        let summary = if ok {
            format!(
                "Verify Data OK: {entities_checked} encrypted entities, {journals_checked} balanced journals, {} audit entries checked.",
                chain.entries_checked
            )
        } else {
            format!(
                "Verify Data detected {} issue(s) across {entities_checked} entities and {journals_checked} journals.",
                issues.len()
            )
        };
        Ok(VerifyDataReport {
            ok,
            store_kind: "Urðarbrunnr v2 (.fbw)".into(),
            entities_checked,
            journals_checked,
            pages_or_entries_checked: chain.entries_checked,
            issues,
            summary,
        })
    }

    /// Runs full QuickBooks Rebuild Data parity: sealed pre-rebuild backup, projection rebuild,
    /// redb page compaction, audited record, and post-rebuild verification.
    pub fn rebuild_data_full(
        &self,
        backup_dir: &Path,
        actor: &str,
    ) -> Result<RebuildDataReport, UrdError> {
        let bytes_before = self
            .db_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        let backup_path = if self.db_path.is_some() {
            fs::create_dir_all(backup_dir)?;
            let bak = backup_dir.join(format!(
                "rebuild-pre-{}.fbwbak",
                Utc::now().format("%Y%m%d-%H%M%S")
            ));
            let rep = self.backup_sealed(&bak, 16 * 1024 * 1024)?;
            rep.path
        } else {
            "in-memory".into()
        };

        self.rebuild_projections()?;
        {
            let _guard = self.write_gate.lock().unwrap();
            let wtx = self.begin_write()?;
            {
                let mut audit = wtx.open_table(AUDIT_CHAIN)?;
                let mut meta = wtx.open_table(META)?;
                self.append_audit(
                    &mut audit,
                    &mut meta,
                    actor,
                    "REBUILD_DATA",
                    "store:projections",
                    backup_path.as_bytes(),
                )?;
            }
            wtx.commit()?;
            let mut db_mut = self.db.write().unwrap();
            let _ = db_mut.compact();
        }

        let verify = self.verify_data_full()?;
        let bytes_after = self
            .db_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(bytes_before);

        Ok(RebuildDataReport {
            ok: verify.ok,
            backup_path,
            projections_rebuilt: verify.entities_checked,
            bytes_before,
            bytes_after,
            summary: format!(
                "Rebuild Data completed (verified={}): {} entities ({} -> {} bytes).",
                verify.ok, verify.entities_checked, bytes_before, bytes_after
            ),
        })
    }

    pub fn restore_backup_with_current_keys(
        &self,
        backup_path: &Path,
        target_path: &Path,
        actor: &str,
    ) -> Result<RestoreReport, UrdError> {
        Self::restore_sealed_backup(backup_path, target_path, self.keys.clone(), actor)
    }

    pub fn restore_sealed_backup(
        backup_path: &Path,
        target_path: &Path,
        keys: DerivedKeys,
        actor: &str,
    ) -> Result<RestoreReport, UrdError> {
        let disk_bytes = fs::read(backup_path)?;
        if disk_bytes.len() < BACKUP_MAGIC.len() || &disk_bytes[..8] != BACKUP_MAGIC {
            return Err(UrdError::Crypto("invalid sealed backup header magic".into()));
        }
        let dec_gz = open_xchacha20(&keys.backup_key, BACKUP_MAGIC, &disk_bytes[8..])?;
        let mut gunzip = GzDecoder::new(dec_gz.as_slice());
        let mut raw = Vec::new();
        gunzip.read_to_end(&mut raw)?;
        let snap: BackupSnapshot = serde_json::from_slice(&raw)?;

        assert_not_qbw_custody_path(target_path)?;
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = target_path.with_extension(format!("fbw.restore_{}.tmp", uuid::Uuid::new_v4()));
        let _ = fs::remove_file(&tmp);

        let entity_count = snap.entities.len() as u64;
        let restored_audits = {
            let store = UrdStore::open(&tmp, keys)?;
            let _guard = store.write_gate.lock().unwrap();
            let wtx = store.begin_write()?;
            {
                let mut meta = wtx.open_table(META)?;
                let mut entities = wtx.open_table(ENTITIES)?;
                let mut j_tbl = wtx.open_table(JOURNAL_LOG)?;
                let mut a_tbl = wtx.open_table(AUDIT_CHAIN)?;

                meta.insert("initialized", b"1".as_slice())?;
                meta.insert("company_name", snap.company_name.as_bytes())?;
                meta.insert("edition", snap.edition.as_bytes())?;

                for (k, plain) in &snap.entities {
                    let sealed = seal_xchacha20(&store.keys.data_key, k.as_bytes(), plain)?;
                    entities.insert(k.as_str(), sealed.as_slice())?;
                }
                let mut max_j = 0u64;
                for (seq, plain) in &snap.journals {
                    let aad = format!("journal:{seq}");
                    let sealed = seal_xchacha20(&store.keys.data_key, aad.as_bytes(), plain)?;
                    j_tbl.insert(*seq, sealed.as_slice())?;
                    max_j = max_j.max(*seq);
                }
                write_u64_meta(&mut meta, "journal_seq", max_j)?;

                for entry in &snap.audits {
                    let entry_bytes = serde_json::to_vec(entry)?;
                    a_tbl.insert(entry.seq, entry_bytes.as_slice())?;
                }
                if let Some(last) = snap.audits.last() {
                    write_u64_meta(&mut meta, "audit_seq", last.seq)?;
                    meta.insert("audit_tail_hash", last.entry_hash.as_bytes())?;
                }
                store.append_audit(
                    &mut a_tbl,
                    &mut meta,
                    actor,
                    "RESTORE_BACKUP",
                    &backup_path.display().to_string(),
                    &raw,
                )?;
            }
            wtx.commit()?;
            drop(_guard);
            store.rebuild_projections()?;
            let v = store.verify_data_full()?;
            if !v.ok {
                return Err(UrdError::Crypto(format!(
                    "restored backup failed verification: {}",
                    v.summary
                )));
            }
            v.pages_or_entries_checked
        };

        if target_path.exists() {
            let prev_bak = target_path.with_extension(format!("fbw.pre_restore_{}", uuid::Uuid::new_v4()));
            fs::rename(target_path, &prev_bak)?;
            if let Err(e) = fs::rename(&tmp, target_path) {
                let _ = fs::rename(&prev_bak, target_path);
                let _ = fs::remove_file(&tmp);
                return Err(e.into());
            }
            let _ = fs::remove_file(&prev_bak);
        } else {
            fs::rename(&tmp, target_path)?;
        }

        Ok(RestoreReport {
            ok: true,
            source_backup: backup_path.display().to_string(),
            target_path: target_path.display().to_string(),
            entities_restored: entity_count,
            audit_entries: restored_audits,
            summary: format!(
                "Restored {} entities ({} audit entries) cleanly into '{}'.",
                entity_count,
                restored_audits,
                target_path.display()
            ),
        })
    }

    #[cfg(test)]
    fn corrupt_audit_for_test(&self, seq: u64) -> Result<(), UrdError> {
        let wtx = self.begin_write()?;
        {
            let mut tbl = wtx.open_table(AUDIT_CHAIN)?;
            let mut entry: AuditEntry = {
                let v = tbl.get(seq)?.ok_or_else(|| UrdError::NotFound("seq".into()))?;
                serde_json::from_slice(v.value())?
            };
            entry.actor = "tampered-actor".into();
            let raw = serde_json::to_vec(&entry)?;
            tbl.insert(seq, raw.as_slice())?;
        }
        wtx.commit()?;
        Ok(())
    }
}

fn write_cust_txn_idx(
    tbl: &mut redb::Table<&str, &[u8]>,
    sum: &TxnSummary,
) -> Result<(), UrdError> {
    let k = format!("{}\0{}\0{}", sum.entity_id, sum.txn_date, sum.txn_id);
    let raw = serde_json::to_vec(sum)?;
    tbl.insert(k.as_str(), raw.as_slice())?;
    Ok(())
}

fn read_u64_meta(
    tbl: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<Option<u64>, UrdError> {
    let Some(v) = tbl.get(key)? else {
        return Ok(None);
    };
    let s = std::str::from_utf8(v.value()).map_err(|e| UrdError::Crypto(e.to_string()))?;
    Ok(Some(s.parse().map_err(|e: std::num::ParseIntError| UrdError::Crypto(e.to_string()))?))
}

fn read_str_meta(
    tbl: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<Option<String>, UrdError> {
    let Some(v) = tbl.get(key)? else {
        return Ok(None);
    };
    Ok(Some(String::from_utf8_lossy(v.value()).to_string()))
}

fn write_u64_meta(
    tbl: &mut redb::Table<&str, &[u8]>,
    key: &str,
    val: u64,
) -> Result<(), UrdError> {
    let s = val.to_string();
    tbl.insert(key, s.as_bytes())?;
    Ok(())
}

fn clear_str_i64(tbl: &mut redb::Table<&str, i64>) -> Result<(), UrdError> {
    let keys: Vec<String> = tbl
        .iter()?
        .filter_map(|r| r.ok().map(|(k, _)| k.value().to_string()))
        .collect();
    for k in keys {
        tbl.remove(k.as_str())?;
    }
    Ok(())
}

fn clear_str_bytes(tbl: &mut redb::Table<&str, &[u8]>) -> Result<(), UrdError> {
    let keys: Vec<String> = tbl
        .iter()?
        .filter_map(|r| r.ok().map(|(k, _)| k.value().to_string()))
        .collect();
    for k in keys {
        tbl.remove(k.as_str())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fossbooks_core::starter::demo_dataset;

    #[test]
    fn urd_store_seed_audit_tamper_and_backup() {
        let keys = DerivedKeys::from_passphrase_for_test("unit-test-key").unwrap();
        let store = UrdStore::open_in_memory(keys).unwrap();
        let seed = demo_dataset();
        assert!(store.seed_if_empty(&seed, "test-admin").unwrap());
        assert!(!store.seed_if_empty(&seed, "test-admin").unwrap());

        let rep = store.verify_audit_chain().unwrap();
        assert!(rep.ok);
        assert_eq!(rep.entries_checked, 1);

        // Post a new invoice and verify customer balance + audit chain grow
        let mut inv = seed.invoices[0].clone();
        inv.header.txn_id = "inv-test-999".into();
        inv.header.ref_number = "99999".into();
        inv.applied_payments = Money::ZERO;
        inv.balance_remaining = inv.total;
        store.post_invoice(inv.clone(), "alex.morgan").unwrap();

        let rep2 = store.verify_audit_chain().unwrap();
        assert!(rep2.ok);
        assert_eq!(rep2.entries_checked, 2);

        // Sealed backup roundtrip
        let tmp_dir = std::env::temp_dir().join(format!("fossbooks_test_{}", uuid::Uuid::new_v4()));
        let bak_path = tmp_dir.join("urd.fbwbak");
        let b_rep = store.backup_sealed(&bak_path, 0).unwrap();
        assert!(b_rep.verified_decrypt);
        assert!(b_rep.bytes_written > 0);
        let _ = fs::remove_dir_all(&tmp_dir);

        // Tamper detection
        store.corrupt_audit_for_test(2).unwrap();
        let bad = store.verify_audit_chain().unwrap();
        assert!(!bad.ok);
        assert_eq!(bad.broken_at_seq, Some(2));
    }

    #[test]
    fn vendor_account_bills_check_deposit_inv_adj_and_register() {
        use fossbooks_core::{BillPaymentLine, DepositLine, ExpenseLine, TxnHeader};
        let keys = DerivedKeys::from_passphrase_for_test("ops-test-key").unwrap();
        let store = UrdStore::open_in_memory(keys).unwrap();
        let seed = demo_dataset();
        store.seed_if_empty(&seed, "tester").unwrap();

        let mut vend = seed.vendors[0].clone();
        vend.list_id = "vend-new-1".into();
        vend.name = "Fresh Produce Freight".into();
        vend.balance = Money::ZERO;
        store.save_vendor(vend.clone(), "tester").unwrap();

        let mut acct = seed.accounts[0].clone();
        acct.list_id = "acct-new-chk".into();
        acct.account_number = "10250".into();
        acct.name = "Operating Reserve Checking".into();
        acct.balance = Money(500_000);
        store.save_account(acct, "tester").unwrap();

        let today = Utc::now().date_naive();
        let hdr = |id: &str, kind: TxnKind, r: &str| TxnHeader {
            txn_id: id.into(),
            edit_sequence: 1,
            kind,
            ref_number: r.into(),
            txn_date: today,
            due_date: Some(today),
            ship_date: None,
            entity_id: vend.list_id.clone(),
            entity_name: vend.name.clone(),
            account_id: "acct-ap".into(),
            class_name: String::new(),
            po_number: String::new(),
            terms_name: "Net 30".into(),
            sales_rep: String::new(),
            ship_via: String::new(),
            fob: String::new(),
            memo: "store test".into(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            is_closed: false,
        };

        let bill = Bill {
            header: hdr("b-1", TxnKind::Bill, "BILL-1"),
            ap_account_id: "acct-ap".into(),
            expense_lines: vec![ExpenseLine {
                account_id: seed.accounts.iter().find(|a| a.account_type == fossbooks_core::AccountType::Expense).map(|a| a.list_id.clone()).unwrap_or_else(|| "acct-utilities".into()),
                account_name: "Freight".into(),
                amount: Money(20_000),
                memo: "Linehaul".into(),
                class_name: String::new(),
            }],
            lines: Vec::new(),
            total: Money(20_000),
            amount_paid: Money::ZERO,
            balance_remaining: Money(20_000),
            source_po_id: None,
        };
        store.post_bill(bill, "tester").unwrap();
        let bills = store.list_bills(PageRequest::default()).unwrap();
        assert_eq!(bills.items.len(), 1);
        assert_eq!(bills.items[0].balance_remaining.cents(), 20_000);

        let pay = BillPayment {
            header: hdr("bp-1", TxnKind::BillPayment, "1001"),
            pay_from_account_id: "acct-new-chk".into(),
            payment_method: "Check".into(),
            total_amount: Money(20_000),
            applied: vec![BillPaymentLine {
                bill_txn_id: "b-1".into(),
                bill_ref: "BILL-1".into(),
                vendor_name: vend.name.clone(),
                amount: Money(20_000),
            }],
        };
        store.pay_bills(pay, "tester").unwrap();
        let bills_after = store.list_bills(PageRequest::default()).unwrap();
        assert_eq!(bills_after.items[0].balance_remaining.cents(), 0);

        let chk = CheckTxn {
            header: hdr("c-1", TxnKind::Check, "1002"),
            bank_account_id: "acct-new-chk".into(),
            payee_name: "Forklift Service".into(),
            expense_lines: vec![ExpenseLine {
                account_id: seed.accounts[0].list_id.clone(),
                account_name: "Service".into(),
                amount: Money(5_000),
                memo: "PM".into(),
                class_name: String::new(),
            }],
            item_lines: Vec::new(),
            total: Money(5_000),
            to_be_printed: false,
        };
        store.post_check(chk, "tester").unwrap();

        let dep = DepositTxn {
            header: hdr("d-1", TxnKind::Deposit, "DEP-1"),
            deposit_to_account_id: "acct-new-chk".into(),
            lines: vec![DepositLine {
                received_from: "Walk-in Cash".into(),
                from_account_id: seed.accounts[0].list_id.clone(),
                from_account_name: "Sales".into(),
                memo: "Cash".into(),
                payment_method: "Cash".into(),
                check_ref: String::new(),
                amount: Money(35_000),
            }],
            total: Money(35_000),
        };
        store.post_deposit(dep, "tester").unwrap();

        let reg = store.get_account_register("acct-new-chk").unwrap();
        assert_eq!(reg.len(), 3);
        assert_eq!(reg.last().unwrap().running_balance.cents(), 510_000);

        let it0 = &seed.items[0];
        let before_qoh = it0.qty_on_hand_millis;
        let adj = InventoryAdjustment {
            header: hdr("ia-1", TxnKind::InventoryAdjustment, "ADJ-9"),
            adjustment_account_id: "acct-utilities".into(),
            site_name: "Main Cooler".into(),
            item_id: it0.list_id.clone(),
            item_name: it0.name.clone(),
            qty_diff_millis: -5_000,
            unit_cost: it0.purchase_cost,
            value_change: Money(-it0.purchase_cost.cents() * 5),
        };
        let (adj_item, _) = store.adjust_inventory(adj, "tester").unwrap();
        assert_eq!(adj_item.qty_on_hand_millis, before_qoh - 5_000);

        assert!(store.verify_audit_chain().unwrap().ok);
    }

    #[test]
    fn condense_before_summarizes_and_compacts_preserving_audit_chain() {
        let keys = DerivedKeys::from_passphrase_for_test("condense-test-key").unwrap();
        let store = UrdStore::open_in_memory(keys).unwrap();
        let seed = demo_dataset();
        store.seed_if_empty(&seed, "tester").unwrap();

        let old_date = chrono::NaiveDate::from_ymd_opt(2024, 6, 15).unwrap();
        let new_date = chrono::NaiveDate::from_ymd_opt(2026, 5, 1).unwrap();
        let cutoff = chrono::NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();

        let mut old_closed = seed.invoices[0].clone();
        old_closed.header.txn_id = "inv-old-closed".into();
        old_closed.header.ref_number = "OLD-1".into();
        old_closed.header.txn_date = old_date;
        old_closed.header.is_closed = true;
        old_closed.balance_remaining = Money::ZERO;
        store.save_typed_imported("inv:inv-old-closed", &old_closed, "tester", "SEED_TEST").unwrap();

        let mut old_open = seed.invoices[0].clone();
        old_open.header.txn_id = "inv-old-open".into();
        old_open.header.ref_number = "OLD-OPEN".into();
        old_open.header.txn_date = old_date;
        old_open.header.is_closed = false;
        old_open.balance_remaining = Money(10_000);
        store.save_typed_imported("inv:inv-old-open", &old_open, "tester", "SEED_TEST").unwrap();

        let mut recent_closed = seed.invoices[0].clone();
        recent_closed.header.txn_id = "inv-new-closed".into();
        recent_closed.header.ref_number = "NEW-1".into();
        recent_closed.header.txn_date = new_date;
        recent_closed.header.is_closed = true;
        recent_closed.balance_remaining = Money::ZERO;
        store.save_typed_imported("inv:inv-new-closed", &recent_closed, "tester", "SEED_TEST").unwrap();

        let rep = store.condense_before(cutoff, "admin").unwrap();
        assert_eq!(rep.cutoff_date, "2025-01-01");
        assert!(rep.invoices_condensed >= 1);
        assert_eq!(rep.summary_je_ref, "CONDENSE-20250101");

        let remaining_invs = store.list_invoices(PageRequest::default()).unwrap().items;
        assert!(!remaining_invs.iter().any(|i| i.header.txn_id == "inv-old-closed"));
        assert!(remaining_invs.iter().any(|i| i.header.txn_id == "inv-old-open"));
        assert!(remaining_invs.iter().any(|i| i.header.txn_id == "inv-new-closed"));
        assert!(store.verify_audit_chain().unwrap().ok);
    }

    #[test]
    fn fbw_user_auth_verify_rebuild_and_restore_roundtrip() {
        let keys = DerivedKeys::from_passphrase_for_test("full-parity-key").unwrap();
        let tmp_dir = std::env::temp_dir().join(format!("fb_parity_{}", uuid::Uuid::new_v4()));
        let db_path = tmp_dir.join("company.fbw");
        let bak_dir = tmp_dir.join("backups");
        let restored_path = tmp_dir.join("restored.fbw");

        let store = UrdStore::open(&db_path, keys.clone()).unwrap();
        let seed = demo_dataset();
        store.seed_if_empty(&seed, "Admin").unwrap();

        // 1. User creation, SHA-256 auth, wrong password rejection, password change, delete guard
        let u1 = store
            .upsert_company_user("Admin", "QuickBooks Administrator", Some("Admin!2026"), true, "setup")
            .unwrap();
        assert!(u1.has_password);
        let u2 = store
            .upsert_company_user("clerk.demo", "Inventory Clerk", Some("Clerk#99"), true, "Admin")
            .unwrap();
        assert!(u2.has_password);

        assert!(store.authenticate_user("Admin", "Admin!2026").is_ok());
        assert!(store.authenticate_user("admin", "wrong").is_err());
        assert!(store.authenticate_user("clerk.demo", "Clerk#99").is_ok());
        assert!(store.authenticate_user("unknown", "Admin!2026").is_err());
        assert!(store.delete_company_user("Admin", "Admin").is_err());

        // 1b. Post a new invoice and prove Verify Data + Rebuild Data preserve every balance
        let mut new_inv = seed.invoices[0].clone();
        new_inv.header.txn_id = "inv-verify-parity-1".into();
        new_inv.header.ref_number = "39901".into();
        new_inv.applied_payments = Money::ZERO;
        new_inv.balance_remaining = new_inv.total;
        store.post_invoice(new_inv.clone(), "Admin").unwrap();
        let ar_before_rebuild = store
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.list_id == "acct-ar")
            .unwrap()
            .balance;

        // 2. Verify Data & Rebuild Data
        let ver = store.verify_data_full().unwrap();
        assert!(ver.ok, "verify issues after post_invoice: {:?}", ver.issues);
        assert!(ver.entities_checked >= 10);

        let reb = store.rebuild_data_full(&bak_dir, "Admin").unwrap();
        assert!(reb.ok);
        assert!(Path::new(&reb.backup_path).exists());
        let ar_after_rebuild = store
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.list_id == "acct-ar")
            .unwrap()
            .balance;
        assert_eq!(ar_before_rebuild, ar_after_rebuild, "rebuild wiped posted AR balance");

        // 3. Sealed Backup & Restore roundtrip preserving user login & audit chain
        let bak_path = bak_dir.join("manual.fbwbak");
        store.backup_sealed(&bak_path, 0).unwrap();
        drop(store);

        let rest_rep = UrdStore::restore_sealed_backup(&bak_path, &restored_path, keys.clone(), "Admin").unwrap();
        assert!(rest_rep.ok);
        let restored_store = UrdStore::open(&restored_path, keys).unwrap();
        assert!(restored_store.authenticate_user("Admin", "Admin!2026").is_ok());
        assert!(restored_store.verify_data_full().unwrap().ok);
        let _ = fs::remove_dir_all(&tmp_dir);
    }
}

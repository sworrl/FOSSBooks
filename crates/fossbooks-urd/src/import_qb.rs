use crate::error::UrdError;
use crate::masterkey::load_or_create_master_key;
use crate::store::UrdStore;
use crate::DerivedKeys;
use chrono::{NaiveDate, Utc};
use fossbooks_core::starter::{
    classes_for_edition, coa_for_edition, sites_for_edition, starter_items_for_edition, CompanySeed,
};
use fossbooks_core::{
    Account, AccountType, Address, CompanyEdition, Customer, Employee, Invoice, Item, ItemKind,
    LineItem, Money, SalesTaxCode, Terms, TxnHeader, TxnKind, Vendor,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QbImportReport {
    pub accounts: usize,
    pub customers: usize,
    pub vendors: usize,
    pub items: usize,
    pub employees: usize,
    pub invoices: usize,
    pub source_format: String,
    pub notes: Vec<String>,
}

impl QbImportReport {
    pub fn total(&self) -> usize {
        self.accounts + self.customers + self.vendors + self.items + self.employees + self.invoices
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnboardingSummary {
    pub db_path: String,
    pub company_name: String,
    pub audit_ok: bool,
    pub audit_entries: u64,
    pub report: QbImportReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbScanReport {
    pub qb_installed: bool,
    pub qb_exe_paths: Vec<String>,
    pub qbw_files: Vec<String>,
    pub iif_or_xml_files: Vec<String>,
}

fn default_terms() -> Vec<Terms> {
    vec![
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
    ]
}

pub fn create_fresh_urd_company(
    data_dir: &Path,
    company_name: &str,
    edition: &str,
    actor: &str,
) -> Result<OnboardingSummary, UrdError> {
    fs::create_dir_all(data_dir)?;
    let key_dir = data_dir.join("keys");
    let db_path = data_dir.join("company.fbw");
    let master = load_or_create_master_key(&key_dir)?;
    let keys = DerivedKeys::from_master(&master)?;
    let store = UrdStore::open(&db_path, keys)?;

    let ed = CompanyEdition::from_str_loose(edition);
    let accounts = coa_for_edition(ed);
    let classes = classes_for_edition(ed);
    let sites = sites_for_edition(ed);
    let items = starter_items_for_edition(ed);

    let company_label = if company_name.trim().is_empty() {
        "My Company LLC".to_string()
    } else {
        company_name.trim().to_string()
    };

    let seed = CompanySeed {
        company_name: company_label,
        edition: format!("FOSSBooks 27 ({})", ed.label()),
        accounts: accounts.clone(),
        terms: default_terms(),
        price_levels: Vec::new(),
        tax_codes: vec![
            SalesTaxCode {
                list_id: "tax-non".into(),
                name: "Non".into(),
                description: "Non-taxable / Exempt".into(),
                is_taxable: false,
                rate_bps: 0,
            },
            SalesTaxCode {
                list_id: "tax-std".into(),
                name: "Tax".into(),
                description: "Standard Sales Tax (7.00% default, editable)".into(),
                is_taxable: true,
                rate_bps: 700,
            },
        ],
        classes: classes.clone(),
        sites: sites.clone(),
        customers: Vec::new(),
        vendors: Vec::new(),
        employees: Vec::new(),
        items: items.clone(),
        sales_orders: Vec::new(),
        invoices: Vec::new(),
        payments: Vec::new(),
        purchase_orders: Vec::new(),
        bills: Vec::new(),
    };
    store.seed_if_empty(&seed, actor)?;
    let _ = store.upsert_company_user("Admin", "QuickBooks Administrator", Some(""), true, actor);
    let chain = store.verify_audit_chain()?;

    Ok(OnboardingSummary {
        db_path: db_path.to_string_lossy().into_owned(),
        company_name: seed.company_name,
        audit_ok: chain.ok,
        audit_entries: chain.entries_checked,
        report: QbImportReport {
            accounts: accounts.len(),
            items: items.len(),
            source_format: format!("Fresh Urðarbrunnr v2 ({})", ed.label()),
            notes: vec![
                format!(
                    "Seeded {} GL accounts, {} classes, {} sites, {} starter items",
                    accounts.len(),
                    classes.len(),
                    sites.len(),
                    items.len()
                ),
                format!(
                    "Created encrypted redb store with DPAPI-sealed master key in {}",
                    key_dir.display()
                ),
            ],
            ..Default::default()
        },
    })
}

pub fn scan_quickbooks_environment() -> QbScanReport {
    let mut qb_exe_paths = Vec::new();
    let mut qbw_files = Vec::new();
    let mut iif_or_xml_files = Vec::new();

    let exe_candidates = [
        r"C:\Program Files\Intuit\QuickBooks Enterprise Solutions 24.0\QBW32.exe",
        r"C:\Program Files (x86)\Intuit\QuickBooks Enterprise Solutions 24.0\QBW32.exe",
        r"C:\Program Files (x86)\Intuit\QuickBooks 2024\QBW32.exe",
        r"C:\Program Files (x86)\Intuit\QuickBooks 2023\QBW32.exe",
        r"C:\Program Files (x86)\Intuit\QuickBooks 2022\QBW32.exe",
    ];
    for p in exe_candidates {
        if Path::new(p).exists() {
            qb_exe_paths.push(p.to_string());
        }
    }

    let mut search_dirs: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Users\Public\Documents\Intuit\QuickBooks\Company Files"),
        PathBuf::from(r"C:\QB_DATA"),
    ];
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile);
        search_dirs.push(p.join("Documents"));
        search_dirs.push(p.join("Desktop"));
        search_dirs.push(p.join("Downloads"));
    }

    for dir in search_dirs {
        scan_dir_shallow(&dir, 2, &mut qbw_files, &mut iif_or_xml_files);
    }

    qbw_files.sort();
    qbw_files.dedup();
    iif_or_xml_files.sort();
    iif_or_xml_files.dedup();

    QbScanReport {
        qb_installed: !qb_exe_paths.is_empty(),
        qb_exe_paths,
        qbw_files,
        iif_or_xml_files,
    }
}

fn scan_dir_shallow(
    dir: &Path,
    depth: u8,
    qbw: &mut Vec<String>,
    exports: &mut Vec<String>,
) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten().take(200) {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                scan_dir_shallow(&path, depth - 1, qbw, exports);
            }
            continue;
        }
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if ext.eq_ignore_ascii_case("qbw") {
            qbw.push(path.to_string_lossy().into_owned());
        } else if ext.eq_ignore_ascii_case("iif") || ext.eq_ignore_ascii_case("xml") {
            exports.push(path.to_string_lossy().into_owned());
        }
    }
}

pub fn import_auto_file(
    data_dir: &Path,
    company_name: &str,
    source_path: &Path,
    actor: &str,
) -> Result<OnboardingSummary, UrdError> {
    let summary = create_fresh_urd_company(data_dir, company_name, "FOSSBooks 27 Migrated", actor)?;
    let key_dir = data_dir.join("keys");
    let master = load_or_create_master_key(&key_dir)?;
    let keys = DerivedKeys::from_master(&master)?;
    let store = UrdStore::open(Path::new(&summary.db_path), keys)?;

    let ext = source_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut report = match ext.as_str() {
        "iif" => import_iif_file(&store, source_path, actor)?,
        "xml" | "qbxml" => import_qbxml_file(&store, source_path, actor)?,
        "qbw" | "adr" => {
            let mut r = QbImportReport {
                source_format: "QuickBooks Native SA17 (.qbw)".into(),
                ..Default::default()
            };
            match crate::qbw_native::extract_qbw_dataset(source_path) {
                Ok(ds)
                    if !ds.accounts.is_empty()
                        || !ds.customers.is_empty()
                        || !ds.vendors.is_empty()
                        || !ds.items.is_empty() =>
                {
                    r.accounts = ds.accounts.len();
                    r.customers = ds.customers.len();
                    r.vendors = ds.vendors.len();
                    r.items = ds.items.len();
                    r.employees = ds.employees.len();
                    r.invoices = ds.invoices.len();
                    r.notes = ds.notes.clone();
                    store.save_qbw_dataset_batch(&ds, actor)?;
                    store.rebuild_projections()?;
                }
                Ok(_) | Err(_) => {
                    r.source_format = "QBW Companion Scan".into();
                    if let Some(parent) = source_path.parent() {
                        if let Ok(entries) = fs::read_dir(parent) {
                            for e in entries.flatten() {
                                let p = e.path();
                                let eext = p
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("")
                                    .to_ascii_lowercase();
                                if eext == "iif" {
                                    let sub = import_iif_file(&store, &p, actor)?;
                                    r.accounts += sub.accounts;
                                    r.customers += sub.customers;
                                    r.vendors += sub.vendors;
                                    r.items += sub.items;
                                    r.employees += sub.employees;
                                } else if eext == "xml" {
                                    let sub = import_qbxml_file(&store, &p, actor)?;
                                    r.accounts += sub.accounts;
                                    r.customers += sub.customers;
                                    r.vendors += sub.vendors;
                                    r.items += sub.items;
                                    r.invoices += sub.invoices;
                                }
                            }
                        }
                    }
                    if r.total() == 0 {
                        r.notes.push(
                            "Could not decode .QBW records natively; export Lists to .IIF/.QBXML into the same folder and re-run Migrate."
                                .into(),
                        );
                    }
                }
            }
            r
        }
        _ => {
            return Err(UrdError::NotFound(format!(
                "Unsupported QuickBooks import file extension '.{ext}' (expected .iif, .xml, or .qbw)"
            )));
        }
    };

    if report.accounts == 0 {
        report.accounts = summary.report.accounts;
    }
    let chain = store.verify_audit_chain()?;
    Ok(OnboardingSummary {
        db_path: summary.db_path,
        company_name: summary.company_name,
        audit_ok: chain.ok,
        audit_entries: chain.entries_checked,
        report,
    })
}

fn parse_money_str(s: &str) -> Money {
    Money::from_str_dollars(s.trim()).unwrap_or(Money::ZERO)
}

fn parse_iif_account_type(raw: &str) -> AccountType {
    match raw.trim().to_ascii_uppercase().as_str() {
        "BANK" => AccountType::Bank,
        "AR" | "ACCOUNTSRECEIVABLE" => AccountType::AccountsReceivable,
        "OCASSET" | "OTHERCURRENTASSET" => AccountType::OtherCurrentAsset,
        "FIXASSET" | "FIXEDASSET" => AccountType::FixedAsset,
        "OASSET" => AccountType::OtherAsset,
        "AP" | "ACCOUNTSPAYABLE" => AccountType::AccountsPayable,
        "CCARD" | "CREDITCARD" => AccountType::CreditCard,
        "OCLIAB" | "OTHERCURRENTLIABILITY" => AccountType::OtherCurrentLiability,
        "LTLIAB" | "LONGTERMLIABILITY" => AccountType::LongTermLiability,
        "EQUITY" => AccountType::Equity,
        "INC" | "INCOME" => AccountType::Income,
        "COGS" | "COSTOFGOODSSOLD" => AccountType::CostOfGoodsSold,
        "EXP" | "EXPENSE" => AccountType::Expense,
        "EXINC" => AccountType::OtherIncome,
        "EXEXP" => AccountType::OtherExpense,
        _ => AccountType::OtherCurrentAsset,
    }
}

fn iif_col(cols: &[&str], headers: &BTreeMap<String, usize>, name: &str) -> String {
    headers
        .get(name)
        .and_then(|&idx| cols.get(idx))
        .map(|s| s.trim().trim_matches('"').to_string())
        .unwrap_or_default()
}

pub fn import_iif_file(
    store: &UrdStore,
    path: &Path,
    actor: &str,
) -> Result<QbImportReport, UrdError> {
    let raw = read_text_utf8_or_cp1252(path)?;
    let mut headers: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut rep = QbImportReport {
        source_format: format!("QuickBooks IIF ({})", path.file_name().and_then(|s| s.to_str()).unwrap_or("file.iif")),
        ..Default::default()
    };

    for (row_idx, line) in raw.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let tag = cols[0].trim();
        if let Some(hdr_name) = tag.strip_prefix('!') {
            let mut map = BTreeMap::new();
            for (idx, col) in cols.iter().enumerate().skip(1) {
                map.insert(col.trim().to_ascii_uppercase(), idx);
            }
            headers.insert(hdr_name.to_ascii_uppercase(), map);
            continue;
        }
        let kind = tag.to_ascii_uppercase();
        let Some(hmap) = headers.get(&kind) else {
            continue;
        };

        match kind.as_str() {
            "ACCNT" => {
                let name = iif_col(&cols, hmap, "NAME");
                if name.is_empty() {
                    continue;
                }
                let list_id = {
                    let s = iif_col(&cols, hmap, "REFNUM");
                    if s.is_empty() { format!("acct-iif-{row_idx}") } else { format!("acct-iif-{s}") }
                };
                let acct = Account {
                    list_id: list_id.clone(),
                    edit_sequence: 1,
                    account_number: iif_col(&cols, hmap, "ACCNUM"),
                    name: name.clone(),
                    full_name: name,
                    account_type: parse_iif_account_type(&iif_col(&cols, hmap, "ACCNTTYPE")),
                    description: iif_col(&cols, hmap, "DESC"),
                    balance: Money::ZERO,
                    is_active: iif_col(&cols, hmap, "HIDDEN") != "Y",
                };
                store.save_typed_imported(&format!("acct:{list_id}"), &acct, actor, "IMPORT_IIF")?;
                rep.accounts += 1;
            }
            "CUST" => {
                let name = iif_col(&cols, hmap, "NAME");
                if name.is_empty() {
                    continue;
                }
                let addr = Address {
                    addr1: iif_col(&cols, hmap, "BADDR1"),
                    addr2: iif_col(&cols, hmap, "BADDR2"),
                    city: iif_col(&cols, hmap, "BADDR3"),
                    ..Default::default()
                };
                let ship = Address {
                    addr1: iif_col(&cols, hmap, "SADDR1"),
                    addr2: iif_col(&cols, hmap, "SADDR2"),
                    city: iif_col(&cols, hmap, "SADDR3"),
                    ..Default::default()
                };
                let cust = Customer {
                    list_id: format!("cust-iif-{row_idx}"),
                    edit_sequence: 1,
                    name: name.clone(),
                    full_name: name.clone(),
                    company_name: {
                        let c = iif_col(&cols, hmap, "COMPANYNAME");
                        if c.is_empty() { name } else { c }
                    },
                    phone: iif_col(&cols, hmap, "PHONE1"),
                    alt_phone: iif_col(&cols, hmap, "PHONE2"),
                    email: iif_col(&cols, hmap, "EMAIL"),
                    contact: iif_col(&cols, hmap, "CONT1"),
                    bill_address: addr,
                    ship_address: ship,
                    terms_id: None,
                    terms_name: iif_col(&cols, hmap, "TERMS"),
                    price_level_id: None,
                    price_level_name: iif_col(&cols, hmap, "PRICELEVEL"),
                    sales_rep: iif_col(&cols, hmap, "REP"),
                    resale_number: iif_col(&cols, hmap, "RESALENUM"),
                    credit_limit: parse_money_str(&iif_col(&cols, hmap, "LIMIT")),
                    balance: Money::ZERO,
                    customer_type: "Wholesale".into(),
                    is_active: iif_col(&cols, hmap, "HIDDEN") != "Y",
                    notes: String::new(),
                };
                store.save_customer(cust, actor)?;
                rep.customers += 1;
            }
            "VEND" => {
                let name = iif_col(&cols, hmap, "NAME");
                if name.is_empty() {
                    continue;
                }
                let vend_id = format!("vend-iif-{row_idx}");
                let vend = Vendor {
                    list_id: vend_id.clone(),
                    edit_sequence: 1,
                    name: name.clone(),
                    company_name: {
                        let c = iif_col(&cols, hmap, "COMPANYNAME");
                        if c.is_empty() { name } else { c }
                    },
                    phone: iif_col(&cols, hmap, "PHONE1"),
                    email: iif_col(&cols, hmap, "EMAIL"),
                    contact: iif_col(&cols, hmap, "CONT1"),
                    address: Address {
                        addr1: iif_col(&cols, hmap, "ADDR1"),
                        addr2: iif_col(&cols, hmap, "ADDR2"),
                        city: iif_col(&cols, hmap, "ADDR3"),
                        ..Default::default()
                    },
                    terms_name: iif_col(&cols, hmap, "TERMS"),
                    account_number: String::new(),
                    balance: Money::ZERO,
                    is_1099: iif_col(&cols, hmap, "1099") == "Y",
                    is_active: iif_col(&cols, hmap, "HIDDEN") != "Y",
                };
                store.save_typed_imported(&format!("vend:{vend_id}"), &vend, actor, "IMPORT_IIF")?;
                rep.vendors += 1;
            }
            "INVITEM" => {
                let name = iif_col(&cols, hmap, "NAME");
                if name.is_empty() {
                    continue;
                }
                let kind = match iif_col(&cols, hmap, "INVITEMTYPE").to_ascii_uppercase().as_str() {
                    "INVENTORY" => ItemKind::Inventory,
                    "ASSEMBLY" => ItemKind::InventoryAssembly,
                    "SERV" => ItemKind::Service,
                    "OTHC" => ItemKind::OtherCharge,
                    "DISC" => ItemKind::Discount,
                    _ => ItemKind::NonInventory,
                };
                let qoh: f64 = iif_col(&cols, hmap, "QNTY").parse().unwrap_or(0.0);
                let it = Item {
                    list_id: format!("item-iif-{row_idx}"),
                    edit_sequence: 1,
                    name: name.clone(),
                    full_name: name.clone(),
                    sku: name,
                    kind,
                    sales_desc: iif_col(&cols, hmap, "DESC"),
                    purchase_desc: iif_col(&cols, hmap, "PURCHASEDESC"),
                    sales_price: parse_money_str(&iif_col(&cols, hmap, "PRICE")),
                    purchase_cost: parse_money_str(&iif_col(&cols, hmap, "COST")),
                    uom: "each".into(),
                    income_account_id: "acct-sales".into(),
                    cogs_account_id: "acct-cogs".into(),
                    asset_account_id: "acct-inventory".into(),
                    preferred_vendor_id: None,
                    qty_on_hand_millis: (qoh * 1000.0).round() as i64,
                    qty_on_sales_order_millis: 0,
                    qty_on_po_millis: 0,
                    reorder_point_millis: 0,
                    site_quantities_millis: BTreeMap::new(),
                    bom: Vec::new(),
                    lot_tracking: false,
                    is_taxable: iif_col(&cols, hmap, "TAXABLE") == "Y",
                    is_active: iif_col(&cols, hmap, "HIDDEN") != "Y",
                };
                store.save_item(it, actor)?;
                rep.items += 1;
            }
            "EMP" => {
                let name = iif_col(&cols, hmap, "NAME");
                if name.is_empty() {
                    continue;
                }
                let eid = format!("emp-iif-{row_idx}");
                let emp = Employee {
                    list_id: eid.clone(),
                    edit_sequence: 1,
                    name: name.clone(),
                    initials: iif_col(&cols, hmap, "INIT"),
                    phone: iif_col(&cols, hmap, "PHONE1"),
                    email: iif_col(&cols, hmap, "EMAIL"),
                    is_sales_rep: false,
                    is_active: iif_col(&cols, hmap, "HIDDEN") != "Y",
                };
                store.save_typed_imported(&format!("emp:{eid}"), &emp, actor, "IMPORT_IIF")?;
                rep.employees += 1;
            }
            _ => {}
        }
    }

    store.rebuild_projections()?;
    Ok(rep)
}

fn xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel_start) = xml[pos..].find(&open) {
        let start = pos + rel_start + open.len();
        let Some(rel_end) = xml[start..].find(&close) else {
            break;
        };
        let end = start + rel_end;
        out.push(&xml[start..end]);
        pos = end + close.len();
    }
    out
}

fn read_text_utf8_or_cp1252(path: &Path) -> Result<String, UrdError> {
    let bytes = fs::read(path)?;
    match String::from_utf8(bytes) {
        Ok(s) => Ok(s),
        Err(e) => {
            let raw = e.into_bytes();
            let mut out = String::with_capacity(raw.len());
            for b in raw {
                out.push(b as char);
            }
            Ok(out)
        }
    }
}

fn xml_tag(block: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let Some(s) = block.find(&open) else {
        return String::new();
    };
    let rest = &block[s + open.len()..];
    let Some(e) = rest.find(&close) else {
        return String::new();
    };
    rest[..e]
        .trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub fn import_qbxml_file(
    store: &UrdStore,
    path: &Path,
    actor: &str,
) -> Result<QbImportReport, UrdError> {
    let xml = read_text_utf8_or_cp1252(path)?;
    let mut rep = QbImportReport {
        source_format: format!("QBXML ({})", path.file_name().and_then(|s| s.to_str()).unwrap_or("export.xml")),
        ..Default::default()
    };

    for (i, b) in xml_blocks(&xml, "AccountRet").into_iter().enumerate() {
        let name = xml_tag(b, "Name");
        if name.is_empty() {
            continue;
        }
        let id = {
            let s = xml_tag(b, "ListID");
            if s.is_empty() { format!("acct-xml-{i}") } else { s }
        };
        let acct = Account {
            list_id: id.clone(),
            edit_sequence: 1,
            account_number: xml_tag(b, "AccountNumber"),
            name: name.clone(),
            full_name: {
                let fnm = xml_tag(b, "FullName");
                if fnm.is_empty() { name } else { fnm }
            },
            account_type: parse_iif_account_type(&xml_tag(b, "AccountType")),
            description: xml_tag(b, "Desc"),
            balance: parse_money_str(&xml_tag(b, "Balance")),
            is_active: xml_tag(b, "IsActive") != "false",
        };
        store.save_typed_imported(&format!("acct:{id}"), &acct, actor, "IMPORT_QBXML")?;
        rep.accounts += 1;
    }

    for (i, b) in xml_blocks(&xml, "CustomerRet").into_iter().enumerate() {
        let name = xml_tag(b, "Name");
        if name.is_empty() {
            continue;
        }
        let id = {
            let s = xml_tag(b, "ListID");
            if s.is_empty() { format!("cust-xml-{i}") } else { s }
        };
        let bill_blk = xml_blocks(b, "BillAddress").into_iter().next().unwrap_or("");
        let cust = Customer {
            list_id: id,
            edit_sequence: 1,
            name: name.clone(),
            full_name: {
                let f = xml_tag(b, "FullName");
                if f.is_empty() { name.clone() } else { f }
            },
            company_name: {
                let c = xml_tag(b, "CompanyName");
                if c.is_empty() { name } else { c }
            },
            phone: xml_tag(b, "Phone"),
            alt_phone: xml_tag(b, "AltPhone"),
            email: xml_tag(b, "Email"),
            contact: xml_tag(b, "Contact"),
            bill_address: Address {
                addr1: xml_tag(bill_blk, "Addr1"),
                addr2: xml_tag(bill_blk, "Addr2"),
                city: xml_tag(bill_blk, "City"),
                state: xml_tag(bill_blk, "State"),
                postal_code: xml_tag(bill_blk, "PostalCode"),
                country: "USA".into(),
            },
            ship_address: Address::default(),
            terms_id: None,
            terms_name: xml_tag(xml_blocks(b, "TermsRef").into_iter().next().unwrap_or(""), "FullName"),
            price_level_id: None,
            price_level_name: String::new(),
            sales_rep: xml_tag(xml_blocks(b, "SalesRepRef").into_iter().next().unwrap_or(""), "FullName"),
            resale_number: xml_tag(b, "ResaleNumber"),
            credit_limit: Money::ZERO,
            balance: parse_money_str(&xml_tag(b, "Balance")),
            customer_type: "Wholesale".into(),
            is_active: xml_tag(b, "IsActive") != "false",
            notes: String::new(),
        };
        store.save_customer(cust, actor)?;
        rep.customers += 1;
    }

    for (i, b) in xml_blocks(&xml, "VendorRet").into_iter().enumerate() {
        let name = xml_tag(b, "Name");
        if name.is_empty() {
            continue;
        }
        let id = {
            let s = xml_tag(b, "ListID");
            if s.is_empty() { format!("vend-xml-{i}") } else { s }
        };
        let vend = Vendor {
            list_id: id.clone(),
            edit_sequence: 1,
            name: name.clone(),
            company_name: name,
            phone: xml_tag(b, "Phone"),
            email: xml_tag(b, "Email"),
            contact: xml_tag(b, "Contact"),
            address: Address::default(),
            terms_name: String::new(),
            account_number: xml_tag(b, "AccountNumber"),
            balance: parse_money_str(&xml_tag(b, "Balance")),
            is_1099: false,
            is_active: xml_tag(b, "IsActive") != "false",
        };
        store.save_typed_imported(&format!("vend:{id}"), &vend, actor, "IMPORT_QBXML")?;
        rep.vendors += 1;
    }

    for (tag, kind) in [
        ("ItemInventoryRet", ItemKind::Inventory),
        ("ItemNonInventoryRet", ItemKind::NonInventory),
        ("ItemServiceRet", ItemKind::Service),
    ] {
        for (i, b) in xml_blocks(&xml, tag).into_iter().enumerate() {
            let name = xml_tag(b, "Name");
            if name.is_empty() {
                continue;
            }
            let id = {
                let s = xml_tag(b, "ListID");
                if s.is_empty() { format!("item-{tag}-{i}") } else { s }
            };
            let qoh: f64 = xml_tag(b, "QuantityOnHand").parse().unwrap_or(0.0);
            let it = Item {
                list_id: id,
                edit_sequence: 1,
                name: name.clone(),
                full_name: name.clone(),
                sku: name,
                kind,
                sales_desc: xml_tag(b, "SalesDesc"),
                purchase_desc: xml_tag(b, "PurchaseDesc"),
                sales_price: parse_money_str(&xml_tag(b, "SalesPrice")),
                purchase_cost: parse_money_str(&xml_tag(b, "PurchaseCost")),
                uom: "each".into(),
                income_account_id: "acct-sales".into(),
                cogs_account_id: "acct-cogs".into(),
                asset_account_id: "acct-inventory".into(),
                preferred_vendor_id: None,
                qty_on_hand_millis: (qoh * 1000.0).round() as i64,
                qty_on_sales_order_millis: 0,
                qty_on_po_millis: 0,
                reorder_point_millis: 0,
                site_quantities_millis: BTreeMap::new(),
                bom: Vec::new(),
                lot_tracking: false,
                is_taxable: false,
                is_active: xml_tag(b, "IsActive") != "false",
            };
            store.save_item(it, actor)?;
            rep.items += 1;
        }
    }

    for (i, b) in xml_blocks(&xml, "InvoiceRet").into_iter().enumerate() {
        let ref_num = xml_tag(b, "RefNumber");
        let cust_blk = xml_blocks(b, "CustomerRef").into_iter().next().unwrap_or("");
        let cust_name = xml_tag(cust_blk, "FullName");
        if ref_num.is_empty() && cust_name.is_empty() {
            continue;
        }
        let txn_date = NaiveDate::parse_from_str(&xml_tag(b, "TxnDate"), "%Y-%m-%d")
            .unwrap_or_else(|_| Utc::now().date_naive());
        let mut lines = Vec::new();
        for (li, lb) in xml_blocks(b, "InvoiceLineRet").into_iter().enumerate() {
            let item_blk = xml_blocks(lb, "ItemRef").into_iter().next().unwrap_or("");
            let qty: f64 = xml_tag(lb, "Quantity").parse().unwrap_or(1.0);
            let amt = parse_money_str(&xml_tag(lb, "Amount"));
            let rate = parse_money_str(&xml_tag(lb, "Rate"));
            lines.push(LineItem {
                line_id: format!("xml-l-{li}"),
                item_id: xml_tag(item_blk, "ListID"),
                item_name: xml_tag(item_blk, "FullName"),
                description: xml_tag(lb, "Desc"),
                qty_millis: (qty * 1000.0).round() as i64,
                uom: xml_tag(lb, "UnitOfMeasure"),
                rate,
                amount: amt,
                taxable: false,
                lot_number: String::new(),
                site_name: "Main Warehouse".into(),
                invoiced_qty_millis: (qty * 1000.0).round() as i64,
                class_name: "Wholesale".into(),
            });
        }
        let subtotal = parse_money_str(&xml_tag(b, "Subtotal"));
        let inv = Invoice {
            header: TxnHeader {
                txn_id: {
                    let s = xml_tag(b, "TxnID");
                    if s.is_empty() { format!("inv-xml-{i}") } else { s }
                },
                edit_sequence: 1,
                kind: TxnKind::Invoice,
                ref_number: if ref_num.is_empty() { format!("XML-{i}") } else { ref_num },
                txn_date,
                due_date: None,
                ship_date: None,
                entity_id: xml_tag(cust_blk, "ListID"),
                entity_name: cust_name,
                account_id: "acct-ar".into(),
                class_name: "Wholesale".into(),
                po_number: xml_tag(b, "PONumber"),
                terms_name: String::new(),
                sales_rep: String::new(),
                ship_via: "Truck".into(),
                fob: String::new(),
                memo: xml_tag(b, "Memo"),
                created_at: Utc::now(),
                updated_at: Utc::now(),
                is_closed: false,
            },
            bill_address: Address::default(),
            ship_address: Address::default(),
            template_name: "Wholesale Invoice".into(),
            lines,
            subtotal,
            tax_rate_bps: 0,
            tax_amount: Money::ZERO,
            total: subtotal,
            applied_payments: Money::ZERO,
            balance_remaining: parse_money_str(&xml_tag(b, "BalanceRemaining")),
            customer_message: String::new(),
            source_sales_order_id: None,
        };
        store.save_typed_imported(&format!("inv:{}", inv.header.txn_id), &inv, actor, "IMPORT_QBXML")?;
        rep.invoices += 1;
    }

    store.rebuild_projections()?;
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_fresh_urd_and_imports_iif_and_qbxml() {
        let root = std::env::temp_dir().join(format!("fb_onboard_{}", Utc::now().timestamp_nanos_opt().unwrap_or(1)));
        let summary = create_fresh_urd_company(&root, "Test Wholesale Inc", "Enterprise", "tester").unwrap();
        assert!(summary.audit_ok);
        assert!(Path::new(&summary.db_path).exists());

        let iif = root.join("sample.iif");
        fs::write(
            &iif,
            "!CUST\tNAME\tCOMPANYNAME\tPHONE1\tEMAIL\tTERMS\n\
             CUST\tOakridge Technical\tOakridge Technical Institute\t555-0148\tbilling@oakridge.example\tNet 30\n\
             !VEND\tNAME\tPHONE1\n\
             VEND\tSuncrest Growers\t800-555-0100\n\
             !INVITEM\tNAME\tINVITEMTYPE\tDESC\tPRICE\tCOST\tQNTY\n\
             INVITEM\tBananas 40lb\tINVENTORY\tCase Cavendish\t22.50\t16.00\t12\n",
        )
        .unwrap();

        let keys = DerivedKeys::from_master(&load_or_create_master_key(&root.join("keys")).unwrap()).unwrap();
        let store = UrdStore::open(Path::new(&summary.db_path), keys).unwrap();
        let rep = import_iif_file(&store, &iif, "tester").unwrap();
        assert_eq!(rep.customers, 1);
        assert_eq!(rep.vendors, 1);
        assert_eq!(rep.items, 1);

        let xml = root.join("sample.xml");
        fs::write(
            &xml,
            "<QBXML><QBXMLMsgsRs><InvoiceQueryRs><InvoiceRet>\
             <TxnID>TX-9</TxnID><RefNumber>INV-900</RefNumber><TxnDate>2026-12-01</TxnDate>\
             <CustomerRef><ListID>c1</ListID><FullName>Oakridge Technical</FullName></CustomerRef>\
             <Subtotal>45.00</Subtotal><BalanceRemaining>45.00</BalanceRemaining>\
             <InvoiceLineRet><ItemRef><ListID>i1</ListID><FullName>Bananas 40lb</FullName></ItemRef><Quantity>2</Quantity><Rate>22.50</Rate><Amount>45.00</Amount></InvoiceLineRet>\
             </InvoiceRet></InvoiceQueryRs></QBXMLMsgsRs></QBXML>",
        )
        .unwrap();
        let xrep = import_qbxml_file(&store, &xml, "tester").unwrap();
        assert_eq!(xrep.invoices, 1);
        assert!(store.verify_audit_chain().unwrap().ok);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn creates_fresh_urd_for_all_seven_editions() {
        let base = std::env::temp_dir().join(format!(
            "fb_editions_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(2)
        ));
        for (idx, ed) in CompanyEdition::all().iter().enumerate() {
            let dir = base.join(format!("ed_{}", idx));
            let company = format!("Demo {} Co", ed.label());
            let summary = create_fresh_urd_company(&dir, &company, ed.label(), "tester").unwrap();
            assert!(summary.audit_ok, "audit chain failed for {}", ed.label());
            assert!(summary.report.accounts >= 15);
            assert!(summary.report.items >= 3);
            let keys = DerivedKeys::from_master(&load_or_create_master_key(&dir.join("keys")).unwrap()).unwrap();
            let store = UrdStore::open(Path::new(&summary.db_path), keys).unwrap();
            let accounts = store.list_accounts().unwrap();
            let items = store.list_items(fossbooks_core::PageRequest::default()).unwrap().items;
            let classes = store.list_classes().unwrap();
            let sites = store.list_sites().unwrap();
            let tax_codes = store.list_tax_codes().unwrap();
            assert_eq!(accounts.len(), summary.report.accounts);
            assert_eq!(items.len(), summary.report.items);
            assert!(!classes.is_empty());
            assert!(!sites.is_empty());
            assert_eq!(tax_codes.len(), 2);
        }
        let _ = fs::remove_dir_all(&base);
    }
}

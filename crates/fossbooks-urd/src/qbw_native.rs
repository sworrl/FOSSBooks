use crate::sa17_cipher::{
    decode_qb_username, encode_qb_username, parse_sa17_slotted_rows, verify_raw_page_crc,
    verify_sa17_password, Sa17HeaderInfo,
};
use crate::user_profile::verify_windows_domain_logon;
use chrono::{NaiveDate, Utc};
use fossbooks_core::{
    Account, AccountType, Address, Bill, Class, Customer, DirectoryUser, Employee, IdentitySource,
    Invoice, Item, ItemKind, Money, PurchaseOrder, SalesOrder, Terms, TxnHeader, TxnKind, Vendor,
};
use opensqlany::{Page, PageType, ReadOptions as SaReadOptions, SlottedPage};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::path::Path;

const PAGE_DATA_END: usize = 0xFF0;
const SYSTABLE_PREFIX: [u8; 4] = [0x05, 0x00, 0x00, 0x00];
const SYSCOLUMN_TAG: [u8; 8] = [0x01, 0x52, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00];
const ISYSUSER_TABLE_ID: u32 = 9;
pub const DEFAULT_CATALOG_SCAN_PAGES: u64 = 6_144;

/// Zero-copy, strictly read-only random-access SA17 `.qbw` page reader (never loads multi-GB files into RAM).
pub struct PagedQbwFile {
    file: File,
    page_size: usize,
    file_size_bytes: u64,
    page_count: u64,
}

impl PagedQbwFile {
    pub fn open_read_only(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .open(path)
            .map_err(|e| format!("open read-only '{}': {e}", path.display()))?;
        let file_size_bytes = file
            .metadata()
            .map_err(|e| format!("metadata '{}': {e}", path.display()))?
            .len();
        if file_size_bytes < 512 {
            return Err(format!(
                "file '{}' too small ({file_size_bytes} bytes)",
                path.display()
            ));
        }
        let mut pg0 = [0u8; 512];
        read_exact_at(&file, 0, &mut pg0)?;
        let page_size = Sa17HeaderInfo::parse(&pg0)
            .map(|h| h.page_size)
            .unwrap_or(4096);
        let page_count = file_size_bytes / page_size as u64;
        Ok(Self {
            file,
            page_size,
            file_size_bytes,
            page_count,
        })
    }

    pub fn page_count(&self) -> u64 {
        self.page_count
    }

    pub fn size_bytes(&self) -> u64 {
        self.file_size_bytes
    }

    pub fn page_size(&self) -> usize {
        self.page_size
    }

    pub fn read_page_raw(&self, page_no: u64) -> Result<Vec<u8>, String> {
        if page_no >= self.page_count {
            return Err(format!(
                "page {page_no} out of range (page_count={})",
                self.page_count
            ));
        }
        let mut buf = vec![0u8; self.page_size];
        let off = page_no
            .checked_mul(self.page_size as u64)
            .ok_or_else(|| "page offset overflow".to_string())?;
        read_exact_at(&self.file, off, &mut buf)?;
        Ok(buf)
    }

    pub fn read_pages_batch(&self, start_page: u64, count: u64) -> Result<Vec<u8>, String> {
        if start_page >= self.page_count || count == 0 {
            return Ok(Vec::new());
        }
        let actual = count.min(self.page_count - start_page);
        let byte_len = (actual as usize)
            .checked_mul(self.page_size)
            .ok_or_else(|| "batch size overflow".to_string())?;
        let mut buf = vec![0u8; byte_len];
        let off = start_page
            .checked_mul(self.page_size as u64)
            .ok_or_else(|| "batch offset overflow".to_string())?;
        read_exact_at(&self.file, off, &mut buf)?;
        Ok(buf)
    }

    pub fn page_type(&self, page_no: u64) -> Result<Option<PageType>, String> {
        let raw = self.read_page_raw(page_no)?;
        if raw.iter().all(|&b| b == 0) {
            return Ok(None);
        }
        let page = Page::from_bytes(page_no, &raw)
            .map_err(|e| format!("parse page {page_no}: {e}"))?;
        if page.is_unallocated() {
            Ok(None)
        } else {
            Ok(Some(page.trailer().page_type()))
        }
    }
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> Result<(), String> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file
            .seek_read(buf, offset)
            .map_err(|e| format!("seek_read at {offset}: {e}"))?;
        if n == 0 {
            return Err(format!("unexpected EOF reading at offset {offset}"));
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(unix)]
fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> Result<(), String> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        let n = file
            .read_at(buf, offset)
            .map_err(|e| format!("read_at {offset}: {e}"))?;
        if n == 0 {
            return Err(format!("unexpected EOF reading at offset {offset}"));
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(not(any(windows, unix)))]
fn read_exact_at(_file: &File, _offset: u64, _buf: &mut [u8]) -> Result<(), String> {
    Err("Random-access file reads unsupported on this platform".into())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbwColumnInfo {
    pub owner_object_id: u32,
    pub column_id: u32,
    pub name: String,
    pub domain_char: char,
    pub width: u8,
    pub nulls_flag: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbwTableInfo {
    pub table_id: u32,
    pub object_id: Option<u32>,
    pub name: String,
    pub col_count: Option<u8>,
    pub data_root_page: Option<u32>,
    pub last_page: Option<u32>,
    pub catalog_page: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbwCatalogSummary {
    pub page_count: u64,
    pub file_size_bytes: u64,
    pub extent_pages_scanned: u64,
    pub tables: Vec<QbwTableInfo>,
    pub columns_by_owner: BTreeMap<u32, Vec<QbwColumnInfo>>,
    /// Map of `table_id` (SA17 `object_id`) -> `(root_page, row_count)` from `ISYSPHYSIDX` (`index_id == 0`).
    pub table_roots: BTreeMap<u32, (u32, u32)>,
    /// Data pages carrying `table_id == 9` (`ISYSUSER`) discovered during the catalog pass.
    pub isysuser_pages: Vec<u64>,
}

impl QbwCatalogSummary {
    pub fn find_table(&self, name: &str) -> Option<&QbwTableInfo> {
        self.tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
    }

    pub fn root_for_table(&self, name: &str) -> Option<(u32, u32)> {
        let t = self.find_table(name)?;
        t.object_id.and_then(|oid| self.table_roots.get(&oid).copied())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbwUserSummary {
    pub username: String,
    pub role_hint: String,
    pub source_table: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbwIsysUser {
    pub user_id: u32,
    pub db_username: String,
    pub display_username: String,
    pub role_hint: String,
    pub is_hex_qb_user: bool,
    pub has_password_hash: bool,
    #[serde(default)]
    pub password_unparsed: bool,
    #[serde(skip)]
    pub password_blob: Option<[u8; 37]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbwAuditRecord {
    pub seq: u64,
    pub timestamp: chrono::DateTime<Utc>,
    pub actor: String,
    pub action: String,
    pub entity_ref: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbwLoginResult {
    pub username: String,
    pub company_name: String,
    pub edition: String,
    pub user_count_in_file: usize,
    pub known_users: Vec<String>,
    pub password_verified: bool,
    pub auth_method: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QbwExtractedDataset {
    pub company_name: String,
    pub edition: String,
    pub file_size_bytes: u64,
    pub page_count: u64,
    pub table_count: usize,
    pub resolved_root_count: usize,
    pub user_count_in_file: usize,
    pub sysinfo: BTreeMap<String, String>,
    pub accounts: Vec<Account>,
    pub customers: Vec<Customer>,
    pub vendors: Vec<Vendor>,
    pub items: Vec<Item>,
    pub terms: Vec<Terms>,
    pub classes: Vec<Class>,
    pub employees: Vec<Employee>,
    pub invoices: Vec<Invoice>,
    pub bills: Vec<Bill>,
    pub purchase_orders: Vec<PurchaseOrder>,
    pub sales_orders: Vec<SalesOrder>,
    pub directory_users: Vec<DirectoryUser>,
    pub isys_users: Vec<QbwIsysUser>,
    pub audit_entries: Vec<QbwAuditRecord>,
    pub notes: Vec<String>,
}

/// Fast, constant-memory de-obfuscated slotted-page reader using exact SA17 cipher rules.
pub struct FastQbwStore {
    pub store: PagedQbwFile,
    pub sa17: Option<Sa17HeaderInfo>,
}

impl FastQbwStore {
    pub fn open_read_only(path: &Path) -> Result<Self, String> {
        let store = PagedQbwFile::open_read_only(path)?;
        let sa17 = store
            .read_page_raw(0)
            .ok()
            .and_then(|p0| Sa17HeaderInfo::parse(&p0).ok());
        Ok(Self { store, sa17 })
    }

    pub fn decode_raw_page_bytes(&self, page_no: u64, raw: &[u8]) -> Result<[u8; 4096], String> {
        let mut out = [0u8; 4096];
        if raw.iter().all(|&b| b == 0) {
            return Ok(out);
        }
        if let Some(hdr) = &self.sa17 {
            if hdr.is_simple_obfuscation() && raw.len() == hdr.page_size {
                let dec = hdr.decode_page(raw, page_no as u32)?;
                let len = dec.len().min(4096);
                out[..len].copy_from_slice(&dec[..len]);
                return Ok(out);
            }
        }
        let len = raw.len().min(4096);
        out[..len].copy_from_slice(&raw[..len]);
        Ok(out)
    }

    pub fn decode_page_bytes(&self, page_no: u64) -> Result<[u8; 4096], String> {
        let raw = self.store.read_page_raw(page_no)?;
        self.decode_raw_page_bytes(page_no, &raw)
    }

    pub fn decode_page_body(&self, page_no: u64) -> Result<Vec<u8>, String> {
        let bytes = self.decode_page_bytes(page_no)?;
        Ok(bytes[..PAGE_DATA_END].to_vec())
    }

    pub fn read_slotted_slots(&self, page_no: u64) -> Result<Vec<Option<Vec<u8>>>, String> {
        let bytes = self.decode_page_bytes(page_no)?;
        if let Some(parsed) = parse_sa17_slotted_rows(&bytes) {
            return Ok(parsed.slots);
        }
        let page = Page::from_bytes(page_no, &bytes)
            .map_err(|e| format!("page wrapper {page_no}: {e}"))?;
        let slotted = SlottedPage::parse(page, &SaReadOptions::lenient())
            .map_err(|e| format!("slotted parse page {page_no}: {e}"))?;
        Ok(slotted
            .rows()
            .into_iter()
            .map(|r| Some(r.bytes().to_vec()))
            .collect())
    }

    pub fn read_slotted_rows(&self, page_no: u64) -> Result<Vec<Vec<u8>>, String> {
        let slots = self.read_slotted_slots(page_no)?;
        Ok(slots.into_iter().flatten().collect())
    }

    /// Reads an out-of-row SA17 long column (`80 00 <len u32 LE> <page u32 LE> <hi u16> <slot u16 LE>`).
    pub fn read_out_of_row_blob(&self, ptr: &[u8]) -> Option<Vec<u8>> {
        if ptr.len() < 14 || ptr[0] != 0x80 || ptr[1] != 0x00 {
            return None;
        }
        let expected_len = u32::from_le_bytes([ptr[2], ptr[3], ptr[4], ptr[5]]) as usize;
        if expected_len == 0 || expected_len > 65_536 {
            return None;
        }
        let blob_page = u32::from_le_bytes([ptr[6], ptr[7], ptr[8], ptr[9]]) as u64;
        let blob_slot = u16::from_le_bytes([ptr[12], ptr[13]]) as usize;
        if blob_page == 0 || blob_page >= self.store.page_count() {
            return None;
        }
        let slots = self.read_slotted_slots(blob_page).ok()?;
        let row = slots.get(blob_slot)?.as_ref()?;
        if row.len() < 3 + expected_len {
            return None;
        }
        Some(row[3..3 + expected_len].to_vec())
    }

    /// Single-pass scan across `PageType::Extent` pages collecting `SYSTABLE`, `SYSCOLUMN`, `ISYSPHYSIDX`, and `ISYSUSER`.
    pub fn scan_catalog_single_pass(&self, max_pages: Option<u64>) -> Result<QbwCatalogSummary, String> {
        let total = self.store.page_count();
        let limit = max_pages.map(|m| m.min(total)).unwrap_or(total);
        let opts = SaReadOptions::lenient();

        let mut extent_pages_scanned = 0u64;
        let mut by_table_name: BTreeMap<String, QbwTableInfo> = BTreeMap::new();
        let mut cols_seen: BTreeSet<(u32, u32)> = BTreeSet::new();
        let mut columns_by_owner: BTreeMap<u32, Vec<QbwColumnInfo>> = BTreeMap::new();
        let mut table_roots: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
        let mut primary_idx_names: BTreeMap<u32, (u32, String, u64)> = BTreeMap::new();
        let mut isysuser_pages = Vec::new();

        let ps = self.store.page_size();
        const BATCH_PAGES: u64 = 256;
        let mut batch_start = 1u64;
        while batch_start < limit {
            let batch_count = BATCH_PAGES.min(limit - batch_start);
            let Ok(chunk) = self.store.read_pages_batch(batch_start, batch_count) else {
                batch_start += batch_count;
                continue;
            };
            for offset_idx in 0..batch_count {
                let pn = batch_start + offset_idx;
                let s = (offset_idx as usize) * ps;
                let raw = &chunk[s..s + ps];
                let Ok(page) = Page::from_bytes(pn, raw) else {
                    continue;
                };
                if page.is_unallocated() || page.trailer().page_type() != PageType::Extent {
                    continue;
                }
                extent_pages_scanned += 1;
                let Ok(bytes) = self.decode_raw_page_bytes(pn, raw) else {
                    continue;
                };
                if bytes[0x10] == 0x04 {
                    let tid = u32::from_le_bytes([bytes[0x18], bytes[0x19], bytes[0x1a], bytes[0x1b]]);
                    if tid == ISYSUSER_TABLE_ID {
                        isysuser_pages.push(pn);
                    }
                }
                let body = &bytes[..PAGE_DATA_END];

                let has_tab_prefix = body.windows(4).any(|w| w == SYSTABLE_PREFIX);
                let has_col_tag = body.windows(8).any(|w| w == SYSCOLUMN_TAG);
                let has_phys_tag = body.windows(3).any(|w| w == [0x00, 0x00, 0xC0] || w == [0x00, 0x00, 0x80]);

                if has_tab_prefix {
                    for entry in scan_systable_rows(body, pn) {
                        by_table_name.entry(entry.name.clone()).or_insert(entry);
                    }
                }
                if has_phys_tag {
                    for (tid, root_pg, row_cnt, is_c0) in scan_sysphysidx_body(body, total as u32) {
                        if is_c0 {
                            table_roots.insert(tid, (root_pg, row_cnt));
                        } else {
                            table_roots.entry(tid).or_insert((root_pg, row_cnt));
                        }
                    }
                    for (oid, tid, tname) in scan_isysidx_primary_names(body) {
                        primary_idx_names.entry(oid).or_insert((tid, tname, pn));
                    }
                }
                if has_col_tag {
                    if let Some(slotted) = parse_sa17_slotted_rows(&bytes) {
                        for row in slotted.slots.into_iter().flatten() {
                            if let Some(col) = parse_syscolumn_row(&row) {
                                if cols_seen.insert((col.owner_object_id, col.column_id)) {
                                    columns_by_owner
                                        .entry(col.owner_object_id)
                                        .or_default()
                                        .push(col);
                                }
                            }
                        }
                    } else if let Ok(p_view) = Page::from_bytes(pn, &bytes) {
                        if let Ok(slotted) = SlottedPage::parse(p_view, &opts) {
                            for row in slotted.rows() {
                                if let Some(col) = parse_syscolumn_row(row.bytes()) {
                                    if cols_seen.insert((col.owner_object_id, col.column_id)) {
                                        columns_by_owner
                                            .entry(col.owner_object_id)
                                            .or_default()
                                            .push(col);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            batch_start += batch_count;
        }

        // Merge any tables discovered via ISYSIDX index_id==0 that SYSTABLE missed
        for (oid, (tid, tname, pn)) in primary_idx_names {
            if let Some(existing) = by_table_name.get_mut(&tname) {
                if existing.object_id.unwrap_or(0) == 0 {
                    existing.object_id = Some(oid);
                }
            } else {
                by_table_name.insert(
                    tname.clone(),
                    QbwTableInfo {
                        table_id: tid,
                        object_id: Some(oid),
                        name: tname,
                        col_count: None,
                        data_root_page: None,
                        last_page: None,
                        catalog_page: pn,
                    },
                );
            }
        }

        for cols in columns_by_owner.values_mut() {
            cols.sort_by_key(|c| c.column_id);
        }

        Ok(QbwCatalogSummary {
            page_count: total,
            file_size_bytes: self.store.size_bytes(),
            extent_pages_scanned,
            tables: by_table_name.into_values().collect(),
            columns_by_owner,
            table_roots,
            isysuser_pages,
        })
    }

    /// Traverses SA17 `PageType::Alloc` B-tree index nodes (internal `u32 LE` pointers and leaf `60 00 <u24 BE>` RIDs)
    /// to return deduplicated `PageType::Extent` data pages belonging to the table rooted at `root_page`.
    pub fn walk_btree_extent_pages(&self, root_page: u32, max_extent_pages: usize) -> Vec<u64> {
        let total_pages = self.store.page_count();
        let mut queue = VecDeque::new();
        let mut visited_nodes = BTreeSet::new();
        let mut seen_extents = BTreeSet::new();
        let mut extent_pages = Vec::new();

        if root_page == 0 || (root_page as u64) >= total_pages || max_extent_pages == 0 {
            return extent_pages;
        }
        queue.push_back(root_page as u64);

        while let Some(pn) = queue.pop_front() {
            if extent_pages.len() >= max_extent_pages || visited_nodes.len() >= 256 {
                break;
            }
            if !visited_nodes.insert(pn) {
                continue;
            }
            let Ok(Some(pt)) = self.store.page_type(pn) else {
                continue;
            };
            if pt == PageType::Extent {
                if seen_extents.insert(pn) {
                    extent_pages.push(pn);
                }
                continue;
            }
            if pt != PageType::Alloc {
                continue;
            }
            let Ok(body) = self.decode_page_body(pn) else {
                continue;
            };

            // 1) Leaf RID scan: look for `[0x60, 0x00, p_hi, p_mid, p_lo]` pointing to Extent pages
            let mut found_leaf_extents = 0usize;
            for dp in extract_leaf_rid_pages(&body, total_pages) {
                if seen_extents.contains(&dp) {
                    found_leaf_extents += 1;
                    continue;
                }
                if let Ok(Some(PageType::Extent)) = self.store.page_type(dp) {
                    seen_extents.insert(dp);
                    extent_pages.push(dp);
                    found_leaf_extents += 1;
                    if extent_pages.len() >= max_extent_pages {
                        break;
                    }
                }
            }

            if extent_pages.len() >= max_extent_pages {
                break;
            }

            // 2) Internal child B-tree node pointers (`PageType::Alloc` u32 LE page numbers)
            let is_internal = found_leaf_extents == 0
                || body.windows(4).any(|w| w == [0x00, 0x00, 0x80, 0x03]);
            if is_internal {
                for cand in extract_internal_child_pages(&body, total_pages, pn) {
                    if !visited_nodes.contains(&cand) {
                        if let Ok(Some(PageType::Alloc)) = self.store.page_type(cand) {
                            queue.push_back(cand);
                        }
                    }
                }
            }
        }

        extent_pages
    }

    pub fn read_cf_sysinfo(&self, cat: &QbwCatalogSummary) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let Some((root_pg, _)) = cat.root_for_table("CF_SYSINFO") else {
            return out;
        };
        for pn in self.walk_btree_extent_pages(root_pg, 6) {
            let Ok(rows) = self.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                let strings = extract_sa17_strings(&row);
                if strings.len() >= 2 {
                    let key = strings[0].trim().to_string();
                    let val = strings[1].trim().to_string();
                    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        out.entry(key).or_insert(val);
                    }
                }
            }
        }
        out
    }

    /// Reads all live `ISYSUSER` user rows and resolves any out-of-row 37-byte SHA-256 password hashes.
    pub fn read_isysuser_accounts(&self, cat: &QbwCatalogSummary) -> Vec<QbwIsysUser> {
        let mut candidate_pages = BTreeSet::new();
        for &pn in &cat.isysuser_pages {
            candidate_pages.insert(pn);
        }
        for tbl in ["ISYSUSER", "SYSUSER"] {
            if let Some((root_pg, _)) = cat.root_for_table(tbl) {
                for pn in self.walk_btree_extent_pages(root_pg, 128) {
                    candidate_pages.insert(pn);
                }
            }
        }

        let mut by_db_user: BTreeMap<String, (u64, QbwIsysUser)> = BTreeMap::new();
        for pn in candidate_pages {
            let Ok(slots) = self.read_slotted_slots(pn) else {
                continue;
            };
            for row in slots.into_iter().flatten() {
                if row.len() < 18 || row[2] == 0x01 {
                    continue;
                }
                let user_id = u32::from_le_bytes([row[4], row[5], row[6], row[7]]);
                let nlen = row[16] as usize;
                if nlen == 0 || 17 + nlen > row.len() {
                    continue;
                }
                let Ok(name_raw) = std::str::from_utf8(&row[17..17 + nlen]) else {
                    continue;
                };
                let db_username = name_raw.trim().to_string();
                if db_username.is_empty() || !db_username.bytes().all(|b| (0x21..=0x7E).contains(&b)) {
                    continue;
                }
                let rest = &row[17 + nlen..];
                let mut password_blob: Option<[u8; 37]> = None;
                let mut password_unparsed = false;
                if rest.len() >= 14 && rest[0] == 0x80 && rest[1] == 0x00 {
                    if let Some(blob) = self.read_out_of_row_blob(rest) {
                        if blob.len() == 37 && blob[0] == 0x01 {
                            let mut arr = [0u8; 37];
                            arr.copy_from_slice(&blob);
                            password_blob = Some(arr);
                        } else {
                            password_unparsed = true;
                        }
                    } else {
                        password_unparsed = true;
                    }
                } else if rest.len() >= 38 && rest[0] == 0x25 && rest[1] == 0x01 {
                    let mut arr = [0u8; 37];
                    arr.copy_from_slice(&rest[1..38]);
                    password_blob = Some(arr);
                } else if !rest.is_empty() && rest[0] != 0x00 {
                    // Any non-zero length/type prefix that did not decode to a 37-byte SHA-256 hash
                    // fails closed so login cannot fall back to an empty password.
                    if rest[0] == 0x25 || rest[0] == 0x80 || (rest[0] >= 16 && rest.len() > rest[0] as usize) {
                        password_unparsed = true;
                    }
                }

                let decoded = decode_qb_username(&db_username);
                let is_hex_qb_user = decoded.is_some();
                let display_username = decoded.unwrap_or_else(|| db_username.clone());
                let role_hint = if display_username.eq_ignore_ascii_case("Admin") {
                    "QuickBooks Administrator".to_string()
                } else if is_hex_qb_user {
                    "QuickBooks User".to_string()
                } else {
                    "SQL Anywhere System/Role".to_string()
                };

                let key = db_username.to_ascii_lowercase();
                let has_password_hash = password_blob.is_some();
                let entry = QbwIsysUser {
                    user_id,
                    db_username,
                    display_username,
                    role_hint,
                    is_hex_qb_user,
                    has_password_hash,
                    password_unparsed,
                    password_blob,
                };
                match by_db_user.get_mut(&key) {
                    Some((prev_pn, prev)) => {
                        let prefer_new = (!prev.has_password_hash && entry.has_password_hash)
                            || (entry.has_password_hash && pn > *prev_pn);
                        if prefer_new {
                            *prev_pn = pn;
                            *prev = entry;
                        }
                    }
                    None => {
                        by_db_user.insert(key, (pn, entry));
                    }
                }
            }
        }
        by_db_user.into_values().map(|(_, u)| u).collect()
    }

    pub fn extract_audit_records(&self, cat: &QbwCatalogSummary) -> Vec<QbwAuditRecord> {
        let mut out = Vec::new();
        let fallback_dt = Utc::now();
        for (tbl, action_label) in [
            ("abmc_audit_event", "QB_AUDIT_EVENT"),
            ("abmc_audit_header", "QB_AUDIT_HEADER"),
        ] {
            let Some((root_pg, _)) = cat.root_for_table(tbl) else {
                continue;
            };
            for pn in self.walk_btree_extent_pages(root_pg, 16) {
                if out.len() >= 500 {
                    break;
                }
                let Ok(rows) = self.read_slotted_rows(pn) else {
                    continue;
                };
                for row in rows {
                    if out.len() >= 500 {
                        break;
                    }
                    let strs = extract_sa17_strings(&row);
                    let dt = extract_sa17_timestamp(&row)
                        .and_then(|d| d.and_hms_opt(0, 0, 0))
                        .map(|ndt| chrono::DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc))
                        .unwrap_or(fallback_dt);
                    let entity_ref = strs
                        .iter()
                        .find(|s| is_qb_list_id(s))
                        .cloned()
                        .unwrap_or_else(|| format!("{tbl}:pg{pn}"));
                    let summary_parts: Vec<String> = strs
                        .into_iter()
                        .filter(|s| !is_qb_list_id(s) && s.len() <= 64)
                        .take(5)
                        .collect();
                    if summary_parts.is_empty() && entity_ref.starts_with(tbl) {
                        continue;
                    }
                    let seq = (out.len() + 1) as u64;
                    out.push(QbwAuditRecord {
                        seq,
                        timestamp: dt,
                        actor: "QuickBooks".into(),
                        action: action_label.into(),
                        entity_ref,
                        summary: summary_parts.join(" | "),
                    });
                }
            }
        }
        out
    }

    pub fn list_qbw_users(
        &self,
        cat: &QbwCatalogSummary,
        sysinfo: &BTreeMap<String, String>,
    ) -> Vec<QbwUserSummary> {
        let mut by_lower: BTreeMap<String, QbwUserSummary> = BTreeMap::new();
        for u in self.read_isysuser_accounts(cat) {
            if u.is_hex_qb_user || u.has_password_hash {
                by_lower.insert(
                    u.display_username.to_ascii_lowercase(),
                    QbwUserSummary {
                        username: u.display_username,
                        role_hint: u.role_hint,
                        source_table: "ISYSUSER".to_string(),
                    },
                );
            }
        }

        // Check abmc_unattended_user: rows encode [u32 user_id][u8 len][username] cleanly
        if let Some((root_pg, _)) = cat.root_for_table("abmc_unattended_user") {
            for pn in self.walk_btree_extent_pages(root_pg, 6) {
                let Ok(rows) = self.read_slotted_rows(pn) else {
                    continue;
                };
                for row in rows {
                    if let Some(uname) = parse_unattended_username(&row) {
                        by_lower.entry(uname.to_ascii_lowercase()).or_insert_with(|| {
                            QbwUserSummary {
                                username: uname,
                                role_hint: "QuickBooks User".to_string(),
                                source_table: "abmc_unattended_user".to_string(),
                            }
                        });
                    }
                }
            }
        }

        let _ = sysinfo;
        by_lower.into_values().collect()
    }
}

/// Inspects a `.qbw` company file read-only without verifying user password credentials.
pub fn inspect_qbw_read_only(path: &Path) -> Result<QbwLoginResult, String> {
    let fast = FastQbwStore::open_read_only(path)?;
    let cat = fast.scan_catalog_single_pass(Some(DEFAULT_CATALOG_SCAN_PAGES))?;
    let sysinfo = fast.read_cf_sysinfo(&cat);
    let isys_users = fast.read_isysuser_accounts(&cat);
    let qb_users: Vec<String> = isys_users
        .iter()
        .filter(|u| u.is_hex_qb_user)
        .map(|u| u.display_username.clone())
        .collect();
    let user_count_in_file = sysinfo
        .get("UserCount")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(qb_users.len())
        .max(qb_users.len());
    let db_ver = sysinfo.get("DBVersion").map(String::as_str).unwrap_or("SA17");
    let schema_ver = sysinfo.get("DBQBSchemaVersion").map(String::as_str).unwrap_or("unknown");
    let edition = format!("QuickBooks Native SA17 (DB {db_ver} / Schema {schema_ver})");
    let company_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("QuickBooks Company")
        .to_string();
    Ok(QbwLoginResult {
        username: "Read-Only Inspector".into(),
        company_name,
        edition,
        user_count_in_file,
        known_users: qb_users,
        password_verified: false,
        auth_method: "Read-Only Custody Inspection (No Login)".into(),
        note: format!(
            "Opened read-only custody inspector (0 bytes written; {} QB accounts indexed in ISYSUSER).",
            user_count_in_file
        ),
    })
}

/// Cryptographically authenticates `(username, password)` against SQL Anywhere 17 `ISYSUSER` SHA-256 hashes,
/// with Windows AD domain credential verification (`LogonUserW`) fallback for domain users.
pub fn verify_qbw_user_login(
    path: &Path,
    username: &str,
    password: &str,
) -> Result<QbwLoginResult, String> {
    let user = username.trim();
    if user.is_empty() {
        return Err("Enter your QuickBooks or Windows domain User Name before signing in.".into());
    }
    let fast = FastQbwStore::open_read_only(path)?;
    let cat = fast.scan_catalog_single_pass(Some(DEFAULT_CATALOG_SCAN_PAGES))?;
    let sysinfo = fast.read_cf_sysinfo(&cat);
    let isys_users = fast.read_isysuser_accounts(&cat);
    let bare_sam = user
        .split_once('\\')
        .map(|(_, s)| s.trim())
        .or_else(|| user.split_once('@').map(|(s, _)| s.trim()))
        .unwrap_or(user);
    let encoded_input = encode_qb_username(bare_sam);

    let known_users: Vec<String> = isys_users
        .iter()
        .filter(|u| u.is_hex_qb_user || u.has_password_hash)
        .map(|u| u.display_username.clone())
        .collect();

    let matched = isys_users.iter().find(|u| {
        u.db_username.eq_ignore_ascii_case(&encoded_input)
            || u.display_username.eq_ignore_ascii_case(user)
            || u.display_username.eq_ignore_ascii_case(bare_sam)
            || u.db_username.eq_ignore_ascii_case(user)
    });

    let (resolved_username, auth_method) = match matched {
        Some(m) => match &m.password_blob {
            Some(blob) if verify_sa17_password(&m.db_username, password, blob) => (
                m.display_username.clone(),
                "SA17 ISYSUSER SHA-256 Verified".to_string(),
            ),
            None if !m.password_unparsed && password.is_empty() => (
                m.display_username.clone(),
                "SA17 ISYSUSER (No Password Set)".to_string(),
            ),
            _ => {
                if !password.is_empty() {
                    if let Ok(ad_id) = verify_windows_domain_logon(user, password) {
                        (
                            m.display_username.clone(),
                            format!("Windows AD Verified ({ad_id} -> QB '{}')", m.display_username),
                        )
                    } else {
                        return Err(format!(
                            "Invalid password for '{}' (both SA17 ISYSUSER SHA-256 and Windows AD verification failed).",
                            m.display_username
                        ));
                    }
                } else if m.password_unparsed {
                    return Err(format!(
                        "Account '{}' has an unsupported SA17 password hash format; sign in with your Windows domain password.",
                        m.display_username
                    ));
                } else {
                    return Err(format!(
                        "Invalid password for QuickBooks user '{}' (SA17 ISYSUSER SHA-256 verification failed).",
                        m.display_username
                    ));
                }
            }
        },
        None => {
            if !password.is_empty() {
                if let Ok(ad_id) = verify_windows_domain_logon(user, password) {
                    (
                        ad_id.clone(),
                        format!("Windows AD Domain Verified ({ad_id})"),
                    )
                } else {
                    return Err(format!(
                        "User '{}' was not found in ISYSUSER ({} accounts indexed) and Windows AD sign-in failed.",
                        user,
                        known_users.len()
                    ));
                }
            } else {
                return Err(format!(
                    "QuickBooks user '{}' was not found in ISYSUSER for '{}' ({} accounts indexed).",
                    user,
                    path.display(),
                    known_users.len()
                ));
            }
        }
    };

    let user_count_in_file = sysinfo
        .get("UserCount")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(known_users.len())
        .max(known_users.len());

    let db_ver = sysinfo.get("DBVersion").map(String::as_str).unwrap_or("SA17");
    let schema_ver = sysinfo
        .get("DBQBSchemaVersion")
        .map(String::as_str)
        .unwrap_or("unknown");
    let edition = format!("QuickBooks Native SA17 (DB {db_ver} / Schema {schema_ver})");
    let company_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("QuickBooks Company")
        .to_string();

    Ok(QbwLoginResult {
        username: resolved_username.clone(),
        company_name,
        edition,
        user_count_in_file,
        known_users,
        password_verified: true,
        auth_method: auth_method.clone(),
        note: format!(
            "Authenticated '{}' via {} ({} total accounts in ISYSUSER; read-only SA17 mode).",
            resolved_username, auth_method, user_count_in_file
        ),
    })
}

pub fn extract_qbw_dataset(path: &Path) -> Result<QbwExtractedDataset, String> {
    let fast = FastQbwStore::open_read_only(path)?;
    let cat = fast.scan_catalog_single_pass(Some(DEFAULT_CATALOG_SCAN_PAGES))?;
    let sysinfo = fast.read_cf_sysinfo(&cat);
    let qbw_users = fast.list_qbw_users(&cat, &sysinfo);

    let db_ver = sysinfo.get("DBVersion").map(String::as_str).unwrap_or("SA17");
    let schema_ver = sysinfo
        .get("DBQBSchemaVersion")
        .map(String::as_str)
        .unwrap_or("unknown");
    let user_count_in_file = sysinfo
        .get("UserCount")
        .and_then(|s| s.parse::<usize>().ok())
        .or_else(|| {
            cat.root_for_table("abmc_key_permissions")
                .map(|(_, rows)| rows as usize)
        })
        .unwrap_or(qbw_users.len());

    let company_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("QuickBooks Company")
        .to_string();
    let edition = format!("QuickBooks Native SA17 (DB {db_ver} / Schema {schema_ver})");

    // 1. Chart of Accounts (`abmc_account_user`)
    let mut accounts = Vec::new();
    let mut seen_acct_names = BTreeSet::new();
    if let Some((root_pg, _)) = cat.root_for_table("abmc_account_user") {
        for pn in fast.walk_btree_extent_pages(root_pg, 32) {
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                let strings = extract_sa17_strings(&row);
                let mut list_id = None;
                let mut acct_num = None;
                let mut texts = Vec::new();
                for s in strings {
                    if is_qb_list_id(&s) {
                        if list_id.is_none() {
                            list_id = Some(s);
                        }
                    } else if is_account_number_token(&s) && acct_num.is_none() {
                        acct_num = Some(s);
                    } else if is_clean_name(&s) {
                        texts.push(s);
                    }
                }
                if let Some(name) = texts.first().cloned() {
                    let key = name.to_ascii_lowercase();
                    if !seen_acct_names.insert(key) {
                        continue;
                    }
                    let num = acct_num.unwrap_or_default();
                    let desc = texts.get(1).cloned().unwrap_or_default();
                    let full_name = if num.is_empty() {
                        name.clone()
                    } else {
                        format!("{num} · {name}")
                    };
                    let acct_type = infer_account_type(&num, &name);
                    accounts.push(Account {
                        list_id: list_id.unwrap_or_else(|| format!("qbw-acct-{}", accounts.len() + 1)),
                        edit_sequence: 1,
                        account_number: num,
                        name,
                        full_name,
                        account_type: acct_type,
                        description: desc,
                        balance: Money::ZERO,
                        is_active: true,
                    });
                }
            }
        }
    }

    // 2. Terms (`abmc_terms`)
    let mut terms = Vec::new();
    let mut seen_terms = BTreeSet::new();
    if let Some((root_pg, _)) = cat.root_for_table("abmc_terms") {
        for pn in fast.walk_btree_extent_pages(root_pg, 8) {
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                let strings = extract_sa17_strings(&row);
                let mut list_id = None;
                let mut name = None;
                for s in strings {
                    if is_qb_list_id(&s) {
                        list_id = list_id.or(Some(s));
                    } else if name.is_none() && is_clean_name(&s) && s.len() <= 48 {
                        name = Some(s);
                    }
                }
                if let Some(tname) = name {
                    if seen_terms.insert(tname.to_ascii_lowercase()) {
                        let net_days = infer_net_days(&tname);
                        terms.push(Terms {
                            list_id: list_id.unwrap_or_else(|| format!("qbw-term-{}", terms.len() + 1)),
                            name: tname,
                            net_days,
                            discount_pct_bps: 0,
                            discount_days: 0,
                            is_active: true,
                        });
                    }
                }
            }
        }
    }

    // 3. Customers (`abmc_customer_user`)
    let mut customers = Vec::new();
    let mut seen_custs = BTreeSet::new();
    if let Some((root_pg, _)) = cat.root_for_table("abmc_customer_user") {
        for pn in fast.walk_btree_extent_pages(root_pg, 80) {
            if customers.len() >= 2_500 {
                break;
            }
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                if customers.len() >= 2_500 {
                    break;
                }
                let parsed = parse_entity_fields(&extract_sa17_strings(&row));
                if let Some(name) = parsed.name {
                    if !seen_custs.insert(name.to_ascii_lowercase()) {
                        continue;
                    }
                    let company = parsed.secondary_name.unwrap_or_else(|| name.clone());
                    customers.push(Customer {
                        list_id: parsed
                            .list_id
                            .unwrap_or_else(|| format!("qbw-cust-{}", customers.len() + 1)),
                        edit_sequence: 1,
                        name: name.clone(),
                        full_name: name,
                        company_name: company,
                        phone: parsed.phone,
                        alt_phone: String::new(),
                        email: parsed.email,
                        contact: String::new(),
                        bill_address: Address::default(),
                        ship_address: Address::default(),
                        terms_id: None,
                        terms_name: String::new(),
                        price_level_id: None,
                        price_level_name: String::new(),
                        sales_rep: String::new(),
                        resale_number: String::new(),
                        credit_limit: Money::ZERO,
                        balance: Money::ZERO,
                        customer_type: String::new(),
                        is_active: true,
                        notes: "Native SA17 .qbw record".into(),
                    });
                }
            }
        }
    }

    // 4. Vendors (`abmc_vendor_user`)
    let mut vendors = Vec::new();
    let mut seen_vends = BTreeSet::new();
    if let Some((root_pg, _)) = cat.root_for_table("abmc_vendor_user") {
        for pn in fast.walk_btree_extent_pages(root_pg, 40) {
            if vendors.len() >= 1_000 {
                break;
            }
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                if vendors.len() >= 1_000 {
                    break;
                }
                let parsed = parse_entity_fields(&extract_sa17_strings(&row));
                if let Some(name) = parsed.name {
                    if !seen_vends.insert(name.to_ascii_lowercase()) {
                        continue;
                    }
                    let company = parsed.secondary_name.unwrap_or_else(|| name.clone());
                    vendors.push(Vendor {
                        list_id: parsed
                            .list_id
                            .unwrap_or_else(|| format!("qbw-vend-{}", vendors.len() + 1)),
                        edit_sequence: 1,
                        name,
                        company_name: company,
                        phone: parsed.phone,
                        email: parsed.email,
                        contact: String::new(),
                        address: Address::default(),
                        terms_name: String::new(),
                        account_number: parsed.acct_or_sku,
                        balance: Money::ZERO,
                        is_1099: false,
                        is_active: true,
                    });
                }
            }
        }
    }

    // 5. Items (`abmc_item_user` preferred, fallback/supplement `abmc_item_internal`)
    let mut items = Vec::new();
    let mut seen_items = BTreeSet::new();
    for item_tbl in ["abmc_item_user", "abmc_item_internal"] {
        if let Some((root_pg, _)) = cat.root_for_table(item_tbl) {
            for pn in fast.walk_btree_extent_pages(root_pg, 96) {
                if items.len() >= 2_500 {
                    break;
                }
                let Ok(rows) = fast.read_slotted_rows(pn) else {
                    continue;
                };
                for row in rows {
                    if items.len() >= 2_500 {
                        break;
                    }
                    let strings = extract_sa17_strings(&row);
                    let mut list_id = None;
                    let mut names = Vec::new();
                    for s in strings {
                        if is_qb_list_id(&s) {
                            list_id = list_id.or(Some(s));
                        } else if is_clean_name(&s) {
                            names.push(s);
                        }
                    }
                    if let Some(name) = names.first().cloned() {
                        if !seen_items.insert(name.to_ascii_lowercase()) {
                            continue;
                        }
                        let desc = names.get(1).cloned().unwrap_or_else(|| name.clone());
                        items.push(Item {
                            list_id: list_id.unwrap_or_else(|| format!("qbw-item-{}", items.len() + 1)),
                            edit_sequence: 1,
                            name: name.clone(),
                            full_name: name.clone(),
                            sku: name,
                            kind: ItemKind::Inventory,
                            sales_desc: desc.clone(),
                            purchase_desc: desc,
                            sales_price: Money::ZERO,
                            purchase_cost: Money::ZERO,
                            uom: "ea".into(),
                            income_account_id: accounts
                                .iter()
                                .find(|a| a.account_type == AccountType::Income)
                                .map(|a| a.list_id.clone())
                                .unwrap_or_default(),
                            cogs_account_id: accounts
                                .iter()
                                .find(|a| a.account_type == AccountType::CostOfGoodsSold)
                                .map(|a| a.list_id.clone())
                                .unwrap_or_default(),
                            asset_account_id: accounts
                                .iter()
                                .find(|a| a.account_type == AccountType::OtherCurrentAsset)
                                .map(|a| a.list_id.clone())
                                .unwrap_or_default(),
                            preferred_vendor_id: None,
                            qty_on_hand_millis: 0,
                            qty_on_sales_order_millis: 0,
                            qty_on_po_millis: 0,
                            reorder_point_millis: 0,
                            site_quantities_millis: BTreeMap::new(),
                            bom: Vec::new(),
                            lot_tracking: false,
                            is_taxable: false,
                            is_active: true,
                        });
                    }
                }
            }
        }
    }

    // 6. Employees (`es_employee` fallback to `abmc_other_user` if unavailable)
    let mut employees = Vec::new();
    let mut seen_emps = BTreeSet::new();
    if let Some((root_pg, _)) = cat.root_for_table("es_employee") {
        for pn in fast.walk_btree_extent_pages(root_pg, 8) {
            if employees.len() >= 250 {
                break;
            }
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                let parsed = parse_entity_fields(&extract_sa17_strings(&row));
                if let Some(name) = parsed.name {
                    if seen_emps.insert(name.to_ascii_lowercase()) {
                        employees.push(Employee {
                            list_id: parsed
                                .list_id
                                .unwrap_or_else(|| format!("qbw-emp-{}", employees.len() + 1)),
                            edit_sequence: 1,
                            name: name.clone(),
                            initials: name
                                .split_whitespace()
                                .filter_map(|w| w.chars().next())
                                .take(3)
                                .collect::<String>()
                                .to_ascii_uppercase(),
                            phone: parsed.phone,
                            email: parsed.email,
                            is_sales_rep: false,
                            is_active: true,
                        });
                    }
                }
            }
        }
    }

    // 7. Invoices (`abmc_invoice_header` sample with real timestamps & ref numbers)
    let mut invoices = Vec::new();
    let mut seen_refs = BTreeSet::new();
    let fallback_date = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap_or_else(|| Utc::now().date_naive());
    let ar_acct_id = accounts
        .iter()
        .find(|a| a.account_type == AccountType::AccountsReceivable)
        .map(|a| a.list_id.clone())
        .unwrap_or_default();
    let ap_acct_id = accounts
        .iter()
        .find(|a| a.account_type == AccountType::AccountsPayable)
        .map(|a| a.list_id.clone())
        .unwrap_or_default();

    if let Some((root_pg, _)) = cat.root_for_table("abmc_invoice_header") {
        for pn in fast.walk_btree_extent_pages(root_pg, 16) {
            if invoices.len() >= 250 {
                break;
            }
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                if invoices.len() >= 250 {
                    break;
                }
                let (txn_id, rnum, memo, ent_hint, txn_date) =
                    parse_txn_header_fields(&row, "qbw-inv", invoices.len() + 1, fallback_date);
                if !seen_refs.insert(rnum.clone()) {
                    continue;
                }
                invoices.push(Invoice {
                    header: TxnHeader {
                        txn_id,
                        edit_sequence: 1,
                        kind: TxnKind::Invoice,
                        ref_number: rnum,
                        txn_date,
                        due_date: None,
                        ship_date: None,
                        entity_id: String::new(),
                        entity_name: ent_hint.unwrap_or_else(|| "QuickBooks Invoice Header".into()),
                        account_id: ar_acct_id.clone(),
                        class_name: String::new(),
                        po_number: String::new(),
                        terms_name: String::new(),
                        sales_rep: String::new(),
                        ship_via: String::new(),
                        fob: String::new(),
                        memo,
                        created_at: Utc::now(),
                        updated_at: Utc::now(),
                        is_closed: false,
                    },
                    bill_address: Address::default(),
                    ship_address: Address::default(),
                    template_name: "QuickBooks .QBW Header".into(),
                    lines: Vec::new(),
                    subtotal: Money::ZERO,
                    tax_rate_bps: 0,
                    tax_amount: Money::ZERO,
                    total: Money::ZERO,
                    applied_payments: Money::ZERO,
                    balance_remaining: Money::ZERO,
                    customer_message: String::new(),
                    source_sales_order_id: None,
                });
            }
        }
    }

    // 8. Purchase Orders (`abmc_purchase_order_header`)
    let mut purchase_orders = Vec::new();
    let mut seen_pos = BTreeSet::new();
    if let Some((root_pg, _)) = cat.root_for_table("abmc_purchase_order_header") {
        for pn in fast.walk_btree_extent_pages(root_pg, 16) {
            if purchase_orders.len() >= 250 {
                break;
            }
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                if purchase_orders.len() >= 250 {
                    break;
                }
                let (txn_id, rnum, memo, ent_hint, txn_date) =
                    parse_txn_header_fields(&row, "qbw-po", purchase_orders.len() + 1, fallback_date);
                if rnum.starts_with("qbw-po") && memo.is_empty() {
                    continue;
                }
                if !seen_pos.insert(rnum.clone()) {
                    continue;
                }
                purchase_orders.push(PurchaseOrder {
                    header: TxnHeader {
                        txn_id,
                        edit_sequence: 1,
                        kind: TxnKind::PurchaseOrder,
                        ref_number: rnum,
                        txn_date,
                        due_date: None,
                        ship_date: None,
                        entity_id: String::new(),
                        entity_name: ent_hint.unwrap_or_else(|| "QuickBooks Purchase Order".into()),
                        account_id: ap_acct_id.clone(),
                        class_name: String::new(),
                        po_number: String::new(),
                        terms_name: String::new(),
                        sales_rep: String::new(),
                        ship_via: String::new(),
                        fob: String::new(),
                        memo,
                        created_at: Utc::now(),
                        updated_at: Utc::now(),
                        is_closed: false,
                    },
                    vendor_address: Address::default(),
                    ship_to_address: Address::default(),
                    lines: Vec::new(),
                    total: Money::ZERO,
                    is_received_full: false,
                });
            }
        }
    }

    // 9. Bills (`abmc_bill_check_header` + `abmc_bill_ccard_header`)
    let mut bills = Vec::new();
    let mut seen_bills = BTreeSet::new();
    for bill_tbl in ["abmc_bill_check_header", "abmc_bill_ccard_header"] {
        if let Some((root_pg, _)) = cat.root_for_table(bill_tbl) {
            for pn in fast.walk_btree_extent_pages(root_pg, 12) {
                if bills.len() >= 250 {
                    break;
                }
                let Ok(rows) = fast.read_slotted_rows(pn) else {
                    continue;
                };
                for row in rows {
                    if bills.len() >= 250 {
                        break;
                    }
                    let (txn_id, rnum, memo, ent_hint, txn_date) =
                        parse_txn_header_fields(&row, "qbw-bill", bills.len() + 1, fallback_date);
                    if rnum.starts_with("qbw-bill") && memo.is_empty() {
                        continue;
                    }
                    if !seen_bills.insert(rnum.clone()) {
                        continue;
                    }
                    bills.push(Bill {
                        header: TxnHeader {
                            txn_id,
                            edit_sequence: 1,
                            kind: TxnKind::Bill,
                            ref_number: rnum,
                            txn_date,
                            due_date: None,
                            ship_date: None,
                            entity_id: String::new(),
                            entity_name: ent_hint.unwrap_or_else(|| "QuickBooks Bill".into()),
                            account_id: ap_acct_id.clone(),
                            class_name: String::new(),
                            po_number: String::new(),
                            terms_name: String::new(),
                            sales_rep: String::new(),
                            ship_via: String::new(),
                            fob: String::new(),
                            memo,
                            created_at: Utc::now(),
                            updated_at: Utc::now(),
                            is_closed: false,
                        },
                        ap_account_id: ap_acct_id.clone(),
                        expense_lines: Vec::new(),
                        lines: Vec::new(),
                        total: Money::ZERO,
                        amount_paid: Money::ZERO,
                        balance_remaining: Money::ZERO,
                        source_po_id: None,
                    });
                }
            }
        }
    }

    // 10. Sales Orders (`abmc_sales_order_lineitem` / `abmc_estimate_header`)
    let mut sales_orders = Vec::new();
    let mut seen_sos = BTreeSet::new();
    for so_tbl in ["abmc_sales_order_lineitem", "abmc_estimate_header"] {
        if let Some((root_pg, _)) = cat.root_for_table(so_tbl) {
            for pn in fast.walk_btree_extent_pages(root_pg, 8) {
                if sales_orders.len() >= 100 {
                    break;
                }
                let Ok(rows) = fast.read_slotted_rows(pn) else {
                    continue;
                };
                for row in rows {
                    if sales_orders.len() >= 100 {
                        break;
                    }
                    let (txn_id, rnum, memo, ent_hint, txn_date) =
                        parse_txn_header_fields(&row, "qbw-so", sales_orders.len() + 1, fallback_date);
                    if !seen_sos.insert(rnum.clone()) {
                        continue;
                    }
                    sales_orders.push(SalesOrder {
                        header: TxnHeader {
                            txn_id,
                            edit_sequence: 1,
                            kind: TxnKind::SalesOrder,
                            ref_number: rnum,
                            txn_date,
                            due_date: None,
                            ship_date: None,
                            entity_id: String::new(),
                            entity_name: ent_hint.unwrap_or_else(|| "QuickBooks Sales Order".into()),
                            account_id: ar_acct_id.clone(),
                            class_name: String::new(),
                            po_number: String::new(),
                            terms_name: String::new(),
                            sales_rep: String::new(),
                            ship_via: String::new(),
                            fob: String::new(),
                            memo,
                            created_at: Utc::now(),
                            updated_at: Utc::now(),
                            is_closed: false,
                        },
                        bill_address: Address::default(),
                        ship_address: Address::default(),
                        lines: Vec::new(),
                        subtotal: Money::ZERO,
                        tax_amount: Money::ZERO,
                        total: Money::ZERO,
                        is_manually_closed: false,
                    });
                }
            }
        }
    }

    // 11. Classes (`abmc_class`)
    let mut classes = Vec::new();
    let mut seen_cls = BTreeSet::new();
    if let Some((root_pg, _)) = cat.root_for_table("abmc_class") {
        for pn in fast.walk_btree_extent_pages(root_pg, 8) {
            let Ok(rows) = fast.read_slotted_rows(pn) else {
                continue;
            };
            for row in rows {
                let parsed = parse_entity_fields(&extract_sa17_strings(&row));
                if let Some(name) = parsed.name {
                    if seen_cls.insert(name.to_ascii_lowercase()) {
                        classes.push(Class {
                            list_id: parsed
                                .list_id
                                .unwrap_or_else(|| format!("qbw-cls-{}", classes.len() + 1)),
                            name: name.clone(),
                            full_name: name,
                            is_active: true,
                        });
                    }
                }
            }
        }
    }

    let isys_users = fast.read_isysuser_accounts(&cat);
    let audit_entries = fast.extract_audit_records(&cat);
    let user_count_in_file = user_count_in_file.max(
        isys_users.iter().filter(|u| u.is_hex_qb_user).count(),
    );

    let directory_users: Vec<DirectoryUser> = qbw_users
        .iter()
        .enumerate()
        .map(|(i, u)| DirectoryUser {
            id: format!("qbw-user-{}", i + 1),
            display_name: u.username.clone(),
            sam_account: u.username.to_ascii_lowercase(),
            upn_email: String::new(),
            qb_username: u.username.clone(),
            rep_initials: u
                .username
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(3)
                .collect::<String>()
                .to_ascii_uppercase(),
            phone: String::new(),
            department: "QuickBooks Native".into(),
            title: u.role_hint.clone(),
            workstation: "LOCAL".into(),
            sources: vec![IdentitySource::QuickBooks],
            is_active: true,
            is_sales_rep: false,
            can_email_invoices: true,
        })
        .collect();

    let notes = vec![
        format!(
            "SA17 Catalog: {} tables, {} resolved B-tree roots ({} pages, {} bytes)",
            cat.tables.len(),
            cat.table_roots.len(),
            cat.page_count,
            cat.file_size_bytes
        ),
        format!(
            "Extracted {} accounts, {} customers, {} vendors, {} items, {} terms, {} classes, {} invoices, {} bills, {} POs, {} ISYSUSER hashes, {} audit rows (read-only)",
            accounts.len(),
            customers.len(),
            vendors.len(),
            items.len(),
            terms.len(),
            classes.len(),
            invoices.len(),
            bills.len(),
            purchase_orders.len(),
            isys_users.iter().filter(|u| u.has_password_hash).count(),
            audit_entries.len(),
        ),
    ];

    Ok(QbwExtractedDataset {
        company_name,
        edition,
        file_size_bytes: cat.file_size_bytes,
        page_count: cat.page_count,
        table_count: cat.tables.len(),
        resolved_root_count: cat.table_roots.len(),
        user_count_in_file,
        sysinfo,
        accounts,
        customers,
        vendors,
        items,
        terms,
        classes,
        employees,
        invoices,
        bills,
        purchase_orders,
        sales_orders,
        directory_users,
        isys_users,
        audit_entries,
        notes,
    })
}

/// Runs IEEE CRC-32 (`verify_raw_page_crc`) across allocated pages up to `max_pages` (for QuickBooks Verify Data parity).
pub fn verify_qbw_crc_integrity(path: &Path, max_pages: Option<u64>) -> Result<(u64, u64), String> {
    let store = PagedQbwFile::open_read_only(path)?;
    let total = store.page_count();
    let limit = max_pages.map(|m| m.min(total)).unwrap_or(total);
    let ps = store.page_size();
    let mut checked = 0u64;
    let mut failures = 0u64;
    const BATCH_PAGES: u64 = 256;
    let mut start = 1u64;
    while start < limit {
        let count = BATCH_PAGES.min(limit - start);
        let Ok(chunk) = store.read_pages_batch(start, count) else {
            failures += count;
            start += count;
            continue;
        };
        for idx in 0..count {
            let pn = start + idx;
            let s = (idx as usize) * ps;
            let raw = &chunk[s..s + ps];
            if raw.iter().all(|&b| b == 0) {
                continue;
            }
            let Ok(page) = Page::from_bytes(pn, raw) else {
                failures += 1;
                continue;
            };
            if page.is_unallocated() {
                continue;
            }
            checked += 1;
            if !verify_raw_page_crc(raw) {
                failures += 1;
            }
        }
        start += count;
    }
    Ok((checked, failures))
}

fn extract_leaf_rid_pages(body: &[u8], total_pages: u64) -> Vec<u64> {
    let mut out = Vec::new();
    if body.len() < 5 {
        return out;
    }
    for i in 0..=body.len() - 5 {
        if body[i] == 0x60 && body[i + 1] == 0x00 {
            let dp = ((body[i + 2] as u64) << 16)
                | ((body[i + 3] as u64) << 8)
                | (body[i + 4] as u64);
            if dp > 0 && dp < total_pages {
                out.push(dp);
            }
        }
    }
    out
}

fn extract_internal_child_pages(body: &[u8], total_pages: u64, self_pn: u64) -> Vec<u64> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    if body.len() < 8 {
        return out;
    }
    // Check aligned header slots and positions following [00 00 80 03]
    for i in (0..=body.len() - 4).step_by(2) {
        let cand = u32::from_le_bytes([body[i], body[i + 1], body[i + 2], body[i + 3]]) as u64;
        if cand > 0 && cand < total_pages && cand != self_pn && seen.insert(cand) {
            out.push(cand);
        }
    }
    out
}

fn extract_sa17_strings(row: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 < row.len() {
        let len = row[i] as usize;
        if (2..=160).contains(&len) && i + 1 + len <= row.len() {
            let slice = &row[i + 1..i + 1 + len];
            if slice.iter().all(|&b| (0x20..=0x7E).contains(&b))
                && slice.iter().any(|b| b.is_ascii_alphanumeric())
            {
                if let Ok(s) = std::str::from_utf8(slice) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        out.push(trimmed.to_string());
                    }
                    i += 1 + len;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn is_qb_list_id(s: &str) -> bool {
    if s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }
    if s.len() == 16 && s.starts_with("000000") && s.chars().all(|c| c.is_ascii_alphanumeric()) {
        return true;
    }
    if s.len() >= 16 && s.starts_with("00000000") && s.chars().all(|c| c.is_ascii_alphanumeric()) {
        return true;
    }
    if s.len() == 19 && s.contains('-') && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return true;
    }
    false
}

/// Extracts `[user_id u32 LE][u8 len][username]` from `abmc_unattended_user` rows where `[00 E0 00 00 00 00]` precedes the user id.
fn parse_unattended_username(row: &[u8]) -> Option<String> {
    if row.len() < 12 {
        return None;
    }
    for i in 0..=row.len() - 10 {
        if row[i..i + 4] == [0x00, 0xE0, 0x00, 0x00] {
            let ulen = row[i + 8] as usize;
            if (3..=32).contains(&ulen) && i + 9 + ulen <= row.len() {
                if let Ok(s) = std::str::from_utf8(&row[i + 9..i + 9 + ulen]) {
                    let t = s.trim();
                    if is_plausible_qb_username(t) {
                        return Some(t.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Decodes paired or single SA17 Unix epoch seconds (`2010..2030`) into `NaiveDate`.
fn extract_sa17_timestamp(row: &[u8]) -> Option<NaiveDate> {
    use chrono::DateTime;
    const MIN_TS: u32 = 1_262_304_000; // 2010-01-01
    const MAX_TS: u32 = 1_893_456_000; // 2030-01-01
    if row.len() < 4 {
        return None;
    }
    let mut single: Option<u32> = None;
    for i in 0..=row.len() - 4 {
        let v1 = u32::from_le_bytes([row[i], row[i + 1], row[i + 2], row[i + 3]]);
        if (MIN_TS..=MAX_TS).contains(&v1) {
            if i + 8 <= row.len() {
                let v2 = u32::from_le_bytes([row[i + 4], row[i + 5], row[i + 6], row[i + 7]]);
                if (MIN_TS..=MAX_TS).contains(&v2) && v2 >= v1 && v2 - v1 < 600_000_000 {
                    return DateTime::from_timestamp(v1 as i64, 0).map(|dt| dt.date_naive());
                }
            }
            if single.is_none() {
                single = Some(v1);
            }
        }
    }
    single.and_then(|ts| DateTime::from_timestamp(ts as i64, 0).map(|dt| dt.date_naive()))
}

fn parse_txn_header_fields(
    row: &[u8],
    prefix: &str,
    seq: usize,
    fallback_date: NaiveDate,
) -> (String, String, String, Option<String>, NaiveDate) {
    let strings = extract_sa17_strings(row);
    let mut txn_id = None;
    let mut ref_num = None;
    let mut text_parts = Vec::new();
    for s in strings {
        if is_qb_list_id(&s) {
            if txn_id.is_none() {
                txn_id = Some(s);
            } else if ref_num.is_none() && s.len() >= 16 && s.starts_with("00000000") {
                let trimmed = s.trim_start_matches('0');
                if !trimmed.is_empty() && trimmed.len() <= 12 && trimmed.chars().all(|c| c.is_ascii_digit()) {
                    ref_num = Some(trimmed.to_string());
                }
            }
            continue;
        }
        if ref_num.is_none()
            && s.len() <= 16
            && s.chars().any(|c| c.is_ascii_digit())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            ref_num = Some(s);
        } else if is_clean_name(&s) {
            text_parts.push(s);
        }
    }
    let tid = txn_id.unwrap_or_else(|| format!("{prefix}-{seq}"));
    let rnum = ref_num.unwrap_or_else(|| format!("{prefix}-{seq}"));
    let ent_hint = text_parts.first().cloned();
    let memo = text_parts.join(" | ");
    let dt = extract_sa17_timestamp(row).unwrap_or(fallback_date);
    (tid, rnum, memo, ent_hint, dt)
}

fn is_account_number_token(s: &str) -> bool {
    (4..=6).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

fn is_clean_name(s: &str) -> bool {
    let t = s.trim();
    if !(2..=96).contains(&t.len()) {
        return false;
    }
    if is_qb_list_id(t) {
        return false;
    }
    let alpha_cnt = t.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let digit_cnt = t.chars().filter(|c| c.is_ascii_digit()).count();
    let weird_cnt = t
        .chars()
        .filter(|c| !c.is_ascii_alphanumeric() && !" .,&'-/():+#".contains(*c))
        .count();
    alpha_cnt >= 2 && weird_cnt == 0 && (alpha_cnt + digit_cnt) * 2 >= t.len()
}

fn is_plausible_qb_username(s: &str) -> bool {
    let t = s.trim();
    if !(3..=32).contains(&t.len()) || is_qb_list_id(t) {
        return false;
    }
    t.chars()
        .all(|c| c.is_ascii_alphanumeric() || "._- ".contains(c))
        && t.chars().any(|c| c.is_ascii_alphabetic())
        && !t.starts_with("abmc_")
        && !t.starts_with("SYS")
        && !t.starts_with("ISYS")
}

struct ParsedEntityFields {
    list_id: Option<String>,
    name: Option<String>,
    secondary_name: Option<String>,
    phone: String,
    email: String,
    acct_or_sku: String,
}

fn parse_entity_fields(strings: &[String]) -> ParsedEntityFields {
    let mut list_id = None;
    let mut name = None;
    let mut secondary_name = None;
    let mut phone = String::new();
    let mut email = String::new();
    let mut acct_or_sku = String::new();

    for s in strings {
        if is_qb_list_id(s) {
            list_id = list_id.or_else(|| Some(s.clone()));
            continue;
        }
        if email.is_empty() && s.contains('@') && s.contains('.') && !s.contains(' ') {
            email = s.clone();
            continue;
        }
        let digits = s.chars().filter(|c| c.is_ascii_digit()).count();
        if phone.is_empty()
            && digits >= 7
            && digits <= 15
            && s.chars()
                .all(|c| c.is_ascii_digit() || "()-+. extEXT".contains(c))
        {
            phone = s.clone();
            continue;
        }
        if acct_or_sku.is_empty() && is_account_number_token(s) {
            acct_or_sku = s.clone();
            continue;
        }
        if is_clean_name(s) {
            if name.is_none() {
                name = Some(s.clone());
            } else if secondary_name.is_none() && s != name.as_deref().unwrap_or("") {
                secondary_name = Some(s.clone());
            }
        }
    }

    ParsedEntityFields {
        list_id,
        name,
        secondary_name,
        phone,
        email,
        acct_or_sku,
    }
}

fn infer_account_type(num: &str, name: &str) -> AccountType {
    let lower = name.to_ascii_lowercase();
    if lower.contains("accounts receivable") || lower == "a/r" {
        return AccountType::AccountsReceivable;
    }
    if lower.contains("accounts payable") || lower == "a/p" {
        return AccountType::AccountsPayable;
    }
    if lower.contains("bank") || lower.contains("checking") || lower.contains("savings") || lower.contains("cash") {
        return AccountType::Bank;
    }
    if lower.contains("credit card") || lower.contains("amex") || lower.contains("visa") {
        return AccountType::CreditCard;
    }
    if lower.contains("cogs") || lower.contains("cost of goods") {
        return AccountType::CostOfGoodsSold;
    }
    if lower.contains("equity") || lower.contains("retained") || lower.contains("capital") {
        return AccountType::Equity;
    }
    if lower.contains("income") || lower.contains("sales") || lower.contains("revenue") {
        return AccountType::Income;
    }
    match num.chars().next() {
        Some('1') => AccountType::OtherCurrentAsset,
        Some('2') => AccountType::OtherCurrentLiability,
        Some('3') => AccountType::Equity,
        Some('4') => AccountType::Income,
        Some('5') => AccountType::CostOfGoodsSold,
        Some('6'..='9') => AccountType::Expense,
        _ => AccountType::Expense,
    }
}

fn infer_net_days(name: &str) -> u16 {
    let lower = name.to_ascii_lowercase();
    if lower.contains("cod") || lower.contains("c.o.d") || lower.contains("receipt") {
        return 0;
    }
    let scan_slice = if let Some(pos) = lower.find("net") {
        &lower[pos + 3..]
    } else {
        lower.as_str()
    };
    let mut cur = String::new();
    for ch in scan_slice.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            if let Ok(v) = cur.parse::<u16>() {
                if v > 0 && v <= 365 {
                    return v;
                }
            }
            cur.clear();
        }
    }
    if let Ok(v) = cur.parse::<u16>() {
        if v <= 365 {
            return v;
        }
    }
    30
}

fn scan_sysphysidx_body(body: &[u8], total_pages: u32) -> Vec<(u32, u32, u32, bool)> {
    let mut out = Vec::new();
    if body.len() < 20 {
        return out;
    }
    let mut i = 0usize;
    let limit = body.len() - 20;
    while i <= limit {
        let flag = body[i + 3];
        if body[i + 1] == 0x00 && body[i + 2] == 0x00 && (flag == 0xC0 || flag == 0x80) {
            let tid = u32::from_le_bytes([body[i + 4], body[i + 5], body[i + 6], body[i + 7]]);
            let idx_id = u32::from_le_bytes([body[i + 8], body[i + 9], body[i + 10], body[i + 11]]);
            let root_pg =
                u32::from_le_bytes([body[i + 12], body[i + 13], body[i + 14], body[i + 15]]);
            let row_cnt =
                u32::from_le_bytes([body[i + 16], body[i + 17], body[i + 18], body[i + 19]]);
            let looks_named_isysidx = flag == 0x80
                && i + 32 <= body.len()
                && (body[i + 28] >= 3
                    && body[i + 29..body.len().min(i + 33)]
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || *b == b'_'));
            if idx_id == 0
                && !looks_named_isysidx
                && tid > 0
                && tid < 100_000
                && root_pg > 0
                && root_pg < total_pages
            {
                out.push((tid, root_pg, row_cnt, flag == 0xC0));
                i += 20;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Parses primary table name entries from `ISYSIDX` tuples (`<len> 00 00 80 <oid u32 LE> 00 00 00 00 <tid u32 LE> ... <name_len> <name>`).
fn scan_isysidx_primary_names(body: &[u8]) -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    if body.len() < 34 {
        return out;
    }
    let mut i = 0usize;
    while i + 34 <= body.len() {
        let rlen = body[i] as usize;
        if (0x22..=0x80).contains(&rlen)
            && body[i + 1] == 0x00
            && body[i + 2] == 0x00
            && (body[i + 3] == 0x80 || body[i + 3] == 0xC0)
            && body[i + 8..i + 12] == [0, 0, 0, 0]
            && body[i + 16..i + 20] == [0, 0, 0, 0]
        {
            let oid = u32::from_le_bytes([body[i + 4], body[i + 5], body[i + 6], body[i + 7]]);
            let tid = u32::from_le_bytes([body[i + 12], body[i + 13], body[i + 14], body[i + 15]]);
            // Name length byte sits at i + 28 (after 8-byte flags/padding) or nearby i + 22..30
            for n_off in [28usize, 26, 27, 29] {
                if i + n_off >= body.len() {
                    continue;
                }
                let nlen = body[i + n_off] as usize;
                let s0 = i + n_off + 1;
                let s1 = s0 + nlen;
                if (3..=64).contains(&nlen) && s1 <= body.len() {
                    let nb = &body[s0..s1];
                    if nb[0].is_ascii_alphabetic()
                        && nb.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
                    {
                        if let Ok(name) = std::str::from_utf8(nb) {
                            if !name.starts_with("idx_") && oid > 0 && oid < 100_000 {
                                out.push((oid, tid, name.to_string()));
                                break;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn scan_systable_rows(body: &[u8], pn: u64) -> Vec<QbwTableInfo> {
    let mut out = Vec::new();
    if body.len() < 24 {
        return out;
    }
    let limit = body.len() - 22;
    let mut pos = 0usize;
    while pos <= limit {
        if body[pos..pos + 4] != SYSTABLE_PREFIX
            || body[pos + 8..pos + 12] != [0, 0, 0, 0]
            || body[pos + 16..pos + 20] != [0, 0, 0, 0]
        {
            pos += 1;
            continue;
        }
        let name_len = body[pos + 20] as usize;
        if !(3..=64).contains(&name_len) {
            pos += 1;
            continue;
        }
        let name_start = pos + 21;
        let name_end = name_start + name_len;
        if name_end > body.len() {
            pos += 1;
            continue;
        }
        let name_bytes = &body[name_start..name_end];
        if !name_bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
        {
            pos += 1;
            continue;
        }
        let tid = u32::from_le_bytes([body[pos + 4], body[pos + 5], body[pos + 6], body[pos + 7]]);
        // Calibrated SA17 SYSTABLE backref sits 30 bytes before the 05 00 00 00 tag.
        let object_id = if pos >= 30 {
            Some(u32::from_le_bytes([
                body[pos - 30],
                body[pos - 29],
                body[pos - 28],
                body[pos - 27],
            ]))
        } else {
            None
        };
        let trailer = &body[name_end..body.len().min(name_end + 64)];
        let col_count = trailer.get(6).copied();
        let data_root_page = trailer
            .get(34..38)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
        let last_page = trailer
            .get(50..54)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
        if let Ok(name) = std::str::from_utf8(name_bytes) {
            out.push(QbwTableInfo {
                table_id: tid,
                object_id,
                name: name.to_string(),
                col_count,
                data_root_page,
                last_page,
                catalog_page: pn,
            });
        }
        pos = name_end;
    }
    out
}

fn parse_syscolumn_row(row: &[u8]) -> Option<QbwColumnInfo> {
    let tag_pos = row.windows(8).position(|w| w == SYSCOLUMN_TAG)?;
    let mut name: Option<String> = None;
    for peel in 0..=33usize {
        if peel > 0 {
            if tag_pos < peel {
                break;
            }
            let def_len_idx = tag_pos - peel;
            if row[def_len_idx] as usize != peel - 1 {
                continue;
            }
        }
        let name_end = tag_pos - peel;
        for nlen in 1..=40usize {
            if name_end < nlen + 1 {
                break;
            }
            let len_idx = name_end - nlen - 1;
            if row[len_idx] as usize != nlen {
                continue;
            }
            let slice = &row[name_end - nlen..name_end];
            if slice
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
                && slice[0].is_ascii_alphabetic()
            {
                name = std::str::from_utf8(slice).ok().map(ToString::to_string);
                break;
            }
        }
        if name.is_some() {
            break;
        }
    }
    let name = name?;
    let after = row.get(tag_pos + 8..)?;
    if after.len() < 17 {
        return None;
    }
    let owner_object_id = u32::from_le_bytes([after[4], after[5], after[6], after[7]]);
    let column_id = u32::from_le_bytes([after[8], after[9], after[10], after[11]]);
    let nulls_flag = after[12];
    let domain_char = after.get(15).copied().unwrap_or(b'?') as char;
    let width = after.get(16).copied().unwrap_or(0);
    Some(QbwColumnInfo {
        owner_object_id,
        column_id,
        name,
        domain_char,
        width,
        nulls_flag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn btree_rid_and_leaf_decoders_work() {
        let mut leaf = vec![0u8; 64];
        // [60 00 00 05 2C] -> page 1324
        leaf[10..15].copy_from_slice(&[0x60, 0x00, 0x00, 0x05, 0x2C]);
        // [60 00 01 76 EA] -> page 95978
        leaf[30..35].copy_from_slice(&[0x60, 0x00, 0x01, 0x76, 0xEA]);
        let rids = extract_leaf_rid_pages(&leaf, 200_000);
        assert_eq!(rids, vec![1324, 95978]);

        let mut row = Vec::new();
        row.push(13);
        row.extend_from_slice(b"Checking Acct");
        row.push(5);
        row.extend_from_slice(b"10100");
        row.push(16);
        row.extend_from_slice(b"80000001ABCDEF12");
        let strs = extract_sa17_strings(&row);
        assert_eq!(strs, vec!["Checking Acct", "10100", "80000001ABCDEF12"]);
        assert_eq!(infer_account_type("10100", "Checking Acct"), AccountType::Bank);
        assert_eq!(infer_net_days("2% 10 Net 30"), 30);
        assert_eq!(infer_net_days("Net 15"), 15);
    }

    #[test]
    fn extracts_env_qbw_dataset_read_only() {
        let Ok(path_str) = std::env::var("FOSSBOOKS_TEST_QBW") else {
            return;
        };
        let p = Path::new(&path_str);
        assert!(verify_qbw_user_login(p, "nonexistent_user_xyz", "").is_err());
        assert!(verify_qbw_user_login(p, "Admin", "wrong-test-pw").is_err());
        let ro = inspect_qbw_read_only(p).expect("read-only custody inspector");
        assert!(!ro.password_verified);
        assert!(ro.user_count_in_file >= 20);

        let ds = extract_qbw_dataset(p).expect("extract dataset");
        assert!(ds.table_count >= 100, "tables={}", ds.table_count);
        assert!(ds.resolved_root_count >= 100, "roots={}", ds.resolved_root_count);
        assert!(!ds.accounts.is_empty(), "expected extracted accounts");
        assert!(!ds.customers.is_empty(), "expected extracted customers");
        assert!(!ds.vendors.is_empty(), "expected extracted vendors");
        assert!(ds.items.len() >= 200, "items={}", ds.items.len());
        assert!(!ds.terms.is_empty(), "expected extracted terms");
        assert!(!ds.purchase_orders.is_empty(), "expected extracted POs");
        assert!(!ds.bills.is_empty(), "expected extracted bills");

        let hex_hashed_users = ds
            .isys_users
            .iter()
            .filter(|u| u.is_hex_qb_user && u.has_password_hash)
            .count();
        assert!(
            hex_hashed_users >= 20,
            "expected >= 20 ISYSUSER QB accounts with 37-byte SHA-256 hashes, got {hex_hashed_users}"
        );
        assert!(
            ds.isys_users
                .iter()
                .any(|u| u.display_username.eq_ignore_ascii_case("Admin") && u.has_password_hash),
            "expected Admin ISYSUSER account with SHA-256 hash"
        );

        let (checked, failures) = verify_qbw_crc_integrity(p, Some(512)).expect("crc check");
        assert!(checked > 0);
        assert_eq!(failures, 0);
        println!(
            "QBW Verified OK: tables={} roots={} accounts={} customers={} vendors={} items={} terms={} classes={} invoices={} bills={} pos={} sos={} hex_hashed_users={} audit_rows={} crc_checked={}",
            ds.table_count,
            ds.resolved_root_count,
            ds.accounts.len(),
            ds.customers.len(),
            ds.vendors.len(),
            ds.items.len(),
            ds.terms.len(),
            ds.classes.len(),
            ds.invoices.len(),
            ds.bills.len(),
            ds.purchase_orders.len(),
            ds.sales_orders.len(),
            hex_hashed_users,
            ds.audit_entries.len(),
            checked
        );
    }
}

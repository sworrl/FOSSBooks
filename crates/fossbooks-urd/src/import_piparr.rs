use crate::error::UrdError;
use crate::store::UrdStore;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// All 20 QuickBooks entity buckets synced by `piparr\scripts\sdk_worker.ps1`.
pub const PIPARR_ENTITIES: &[&str] = &[
    "account",
    "customer",
    "vendor",
    "employee",
    "item",
    "terms",
    "pricelevel",
    "salestaxcode",
    "class",
    "invoice",
    "creditmemo",
    "salesreceipt",
    "payment",
    "bill",
    "billpayment",
    "purchaseorder",
    "journalentry",
    "invadjust",
    "check",
    "deposit",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PiparrImportReport {
    pub files_scanned: usize,
    pub records_imported: usize,
    pub by_entity: std::collections::BTreeMap<String, usize>,
}

/// Imports decrypted JSON/NDJSON dumps exported from `piparr` Urðarbrunnr into `UrdStore`.
/// Expects files named `<entity>.json` (JSON array) or `<entity>.ndjson` (one JSON object per line),
/// storing each raw record under `piparr:<entity>:<id>` inside encrypted `ENTITIES`.
pub fn import_piparr_directory(
    store: &UrdStore,
    dir: &Path,
    actor: &str,
) -> Result<PiparrImportReport, UrdError> {
    let mut files_scanned = 0usize;
    let mut records_imported = 0usize;
    let mut by_entity = std::collections::BTreeMap::new();

    for ent in PIPARR_ENTITIES {
        for ext in ["ndjson", "json"] {
            let p = dir.join(format!("{ent}.{ext}"));
            if !p.exists() {
                continue;
            }
            files_scanned += 1;
            let raw = fs::read_to_string(&p)?;
            let mut count = 0usize;

            if ext == "ndjson" {
                for (idx, line) in raw.lines().enumerate() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let val: serde_json::Value = serde_json::from_str(trimmed)?;
                    let id = extract_qb_id(&val).unwrap_or_else(|| format!("row-{idx}"));
                    let key = format!("piparr:{ent}:{id}");
                    store.save_raw_imported_entity(&key, trimmed.as_bytes(), actor, "IMPORT_PIPARR")?;
                    count += 1;
                }
            } else {
                let val: serde_json::Value = serde_json::from_str(&raw)?;
                if let Some(arr) = val.as_array() {
                    for (idx, item) in arr.iter().enumerate() {
                        let id = extract_qb_id(item).unwrap_or_else(|| format!("row-{idx}"));
                        let key = format!("piparr:{ent}:{id}");
                        let bytes = serde_json::to_vec(item)?;
                        store.save_raw_imported_entity(&key, &bytes, actor, "IMPORT_PIPARR")?;
                        count += 1;
                    }
                }
            }

            records_imported += count;
            *by_entity.entry((*ent).to_string()).or_insert(0) += count;
        }
    }

    Ok(PiparrImportReport {
        files_scanned,
        records_imported,
        by_entity,
    })
}

fn extract_qb_id(v: &serde_json::Value) -> Option<String> {
    for field in ["TxnID", "ListID", "txn_id", "list_id", "id", "RefNumber"] {
        if let Some(s) = v.get(field).and_then(|x| x.as_str()) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::DerivedKeys;

    #[test]
    fn imports_piparr_json_and_ndjson() {
        let keys = DerivedKeys::from_passphrase_for_test("piparr-import-test").unwrap();
        let store = UrdStore::open_in_memory(keys).unwrap();
        let tmp = std::env::temp_dir().join(format!("fossbooks_piparr_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("customer.json"),
            r#"[{"ListID":"800001","Name":"Test Grocer"},{"ListID":"800002","Name":"Test Bistro"}]"#,
        )
        .unwrap();
        fs::write(
            tmp.join("invoice.ndjson"),
            "{\"TxnID\":\"TX100\",\"RefNumber\":\"36001\"}\n{\"TxnID\":\"TX101\",\"RefNumber\":\"36002\"}\n",
        )
        .unwrap();

        let rep = import_piparr_directory(&store, &tmp, "piparr-test").unwrap();
        assert_eq!(rep.files_scanned, 2);
        assert_eq!(rep.records_imported, 4);
        assert_eq!(rep.by_entity.get("customer"), Some(&2));
        assert_eq!(rep.by_entity.get("invoice"), Some(&2));

        let chain = store.verify_audit_chain().unwrap();
        assert!(chain.ok);
        assert_eq!(chain.entries_checked, 4);
        let _ = fs::remove_dir_all(&tmp);
    }
}

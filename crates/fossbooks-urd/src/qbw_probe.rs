use fossbooks_core::QbwHeaderProbe;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

fn shannon_entropy_bits(bytes: &[u8]) -> f64 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let len = bytes.len() as f64;
    let mut ent = 0.0_f64;
    for &c in &counts {
        if c > 0 {
            let p = c as f64 / len;
            ent -= p * p.log2();
        }
    }
    ent
}

fn parse_nd_kv(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('[') || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

/// Strictly read-only inspection of page 0 (4,096 bytes) and `.nd` / `.tlg` / `.dsn` sidecars.
pub fn probe_qbw_file(path: &Path) -> Result<QbwHeaderProbe, String> {
    if !path.exists() {
        return Err(format!("Company file not found: {}", path.display()));
    }
    let meta = fs::metadata(path).map_err(|e| format!("stat '{}': {e}", path.display()))?;
    let mut file = OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|e| format!("open read-only '{}': {e}", path.display()))?;

    let mut page0 = vec![0u8; 4096];
    let n = file
        .read(&mut page0)
        .map_err(|e| format!("read page 0 '{}': {e}", path.display()))?;
    page0.truncate(n);

    let entropy = shannon_entropy_bits(&page0);
    // SQL Anywhere / Adaptive Server Anywhere page 0 typically has known page sizes (4096 at offset 6..8 or 24..26)
    // and recognizable low-to-medium entropy when unencrypted vs ~7.9+ bits/byte when AES page-encrypted.
    let page_size_le16_a = if page0.len() >= 8 {
        u16::from_le_bytes([page0[6], page0[7]]) as u32
    } else {
        0
    };
    let page_size_le16_b = if page0.len() >= 26 {
        u16::from_le_bytes([page0[24], page0[25]]) as u32
    } else {
        0
    };
    let guessed_ps = if [2048, 4096, 8192, 16384].contains(&page_size_le16_a) {
        page_size_le16_a
    } else if [2048, 4096, 8192, 16384].contains(&page_size_le16_b) {
        page_size_le16_b
    } else {
        4096
    };

    let ascii_lossy = String::from_utf8_lossy(&page0);
    let has_sa_marker = ascii_lossy.contains("SQL Anywhere")
        || ascii_lossy.contains("Adaptive Server Anywhere")
        || ascii_lossy.contains("Sybase")
        || ascii_lossy.contains("QuickBooks")
        || (page0.len() >= 4 && (page0[0..2] == [0x01, 0x00] || page0[0..2] == [0x09, 0x00]));
    let page_encryption_likely = entropy > 7.75 && !has_sa_marker;
    let is_sql_anywhere = has_sa_marker || !page_encryption_likely;

    let base = path.to_string_lossy().into_owned();
    let tlg_path = Path::new(&format!("{base}.TLG")).to_path_buf();
    let tlg_path_lower = Path::new(&format!("{base}.tlg")).to_path_buf();
    let active_tlg = if tlg_path.exists() {
        Some(tlg_path)
    } else if tlg_path_lower.exists() {
        Some(tlg_path_lower)
    } else {
        None
    };

    let nd_path = Path::new(&format!("{base}.ND")).to_path_buf();
    let nd_path_lower = Path::new(&format!("{base}.nd")).to_path_buf();
    let active_nd = if nd_path.exists() {
        Some(nd_path)
    } else if nd_path_lower.exists() {
        Some(nd_path_lower)
    } else {
        None
    };

    let dsn_path = Path::new(&format!("{base}.DSN")).to_path_buf();
    let dsn_path_lower = Path::new(&format!("{base}.dsn")).to_path_buf();
    let has_dsn = dsn_path.exists() || dsn_path_lower.exists();

    let mut nd_kv = BTreeMap::new();
    if let Some(np) = &active_nd {
        if let Ok(raw) = fs::read_to_string(np) {
            nd_kv = parse_nd_kv(&raw);
        }
    }

    let server_ip = nd_kv.get("ServerIP").cloned().unwrap_or_default();
    let engine_name = nd_kv.get("EngineName").cloned().unwrap_or_default();
    let db_name = nd_kv.get("DBName").cloned().unwrap_or_default();
    let server_port = nd_kv.get("ServerPort").cloned().unwrap_or_else(|| "55373".into());
    let file_mode = nd_kv.get("FileMode").cloned().unwrap_or_default();

    let ip_disp = if server_ip.is_empty() { "127.0.0.1" } else { &server_ip };
    let eng_disp = if engine_name.is_empty() { "QB_ENGINE" } else { &engine_name };
    let db_disp = if db_name.is_empty() { "company_qbw" } else { &db_name };

    let conn_preview = format!(
        "DBF={};CommLinks=\"ShMem,tcpip(IP={};DOBROADCAST=NONE;port={})\";ServerName={};DBN={};CharSet=none",
        path.display(),
        ip_disp,
        server_port,
        eng_disp,
        db_disp
    );

    let (has_tlg, tlg_size_bytes) = match active_tlg.and_then(|p| fs::metadata(p).ok()) {
        Some(m) => (true, m.len()),
        None => (false, 0),
    };

    let mut notes = vec![
        format!("Read-only page 0 probe ({n} bytes): Shannon entropy {:.2} bits/byte", entropy),
        "Opened strictly with read(true); zero bytes written to .qbw or .tlg".into(),
    ];
    if page_encryption_likely {
        notes.push("High page-0 entropy suggests SQL Anywhere AES page encryption or compressed container".into());
    } else {
        notes.push("Page-0 header readable; cleanroom SQL Anywhere ESQL/ODBC or QBXMLRP2 bridge applies".into());
    }

    Ok(QbwHeaderProbe {
        file_path: base,
        file_size_bytes: meta.len(),
        is_sql_anywhere,
        page_size: guessed_ps,
        format_version: if has_sa_marker {
            "SQL Anywhere 17 (QBDBMgrN Engine)".into()
        } else {
            "QBW Binary Container".into()
        },
        page0_entropy_bits: (entropy * 100.0).round() / 100.0,
        page_encryption_likely,
        has_tlg,
        tlg_size_bytes,
        has_nd: active_nd.is_some(),
        has_dsn,
        nd_server_ip: server_ip,
        nd_engine_name: engine_name,
        nd_db_name: db_name,
        nd_server_port: server_port,
        nd_file_mode: file_mode,
        connection_string_preview: conn_preview,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_synthetic_qbw_and_nd_tlg_sidecars_read_only() {
        let dir = std::env::temp_dir().join(format!("fb_qbw_probe_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let qbw = dir.join("sample_company.qbw");
        let mut page0 = vec![0u8; 4096];
        page0[6..8].copy_from_slice(&4096u16.to_le_bytes());
        let marker = b"SQL Anywhere 17 QuickBooks Enterprise";
        page0[32..32 + marker.len()].copy_from_slice(marker);
        fs::write(&qbw, &page0).unwrap();

        fs::write(
            dir.join("sample_company.qbw.ND"),
            "[NetServerInfo]\nServerIP=127.0.0.1\nEngineName=QB_TEST_ENG\nDBName=abc123\nServerPort=55373\nFileMode=MultiUser\n",
        )
        .unwrap();
        fs::write(dir.join("sample_company.qbw.TLG"), vec![0u8; 1024]).unwrap();

        let rep = probe_qbw_file(&qbw).unwrap();
        assert_eq!(rep.file_size_bytes, 4096);
        assert!(rep.is_sql_anywhere);
        assert_eq!(rep.page_size, 4096);
        assert!(!rep.page_encryption_likely);
        assert!(rep.has_nd);
        assert!(rep.has_tlg);
        assert_eq!(rep.tlg_size_bytes, 1024);
        assert_eq!(rep.nd_engine_name, "QB_TEST_ENG");
        assert_eq!(rep.nd_server_port, "55373");
        assert!(rep.connection_string_preview.contains("QB_TEST_ENG"));

        let _ = fs::remove_dir_all(&dir);
    }
}

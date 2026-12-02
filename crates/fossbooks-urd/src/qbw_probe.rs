use fossbooks_core::QbwHeaderProbe;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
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

fn has_linear_simple_obfuscation(page: &[u8]) -> bool {
    if page.len() < 16 {
        return false;
    }
    for stride in [1usize, 2usize] {
        let mut matches = 0usize;
        let d0 = page[stride].wrapping_sub(page[0]);
        if d0 == 0 {
            continue;
        }
        let mut i = stride * 2;
        while i < 16 {
            if page[i].wrapping_sub(page[i - stride]) == d0 {
                matches += 1;
            }
            i += stride;
        }
        if (stride == 1 && matches >= 8) || (stride == 2 && matches >= 5) {
            return true;
        }
    }
    false
}

fn detect_local_sql_anywhere_odbc() -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        for key in [
            r"HKLM\SOFTWARE\ODBC\ODBCINST.INI\ODBC Drivers",
            r"HKLM\SOFTWARE\WOW6432Node\ODBC\ODBCINST.INI\ODBC Drivers",
        ] {
            let mut cmd = std::process::Command::new("reg.exe");
            cmd.args(["query", key]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            if let Ok(out) = cmd.output() {
                if out.status.success() {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    for line in stdout.lines() {
                        let lower = line.to_ascii_lowercase();
                        if lower.contains("sql anywhere") || lower.contains("qbodbc") {
                            let driver_name = line.split("REG_").next().unwrap_or(line).trim();
                            if !driver_name.is_empty() {
                                return Some(driver_name.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn parse_nd_kv(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('[')
            || trimmed.starts_with('#')
            || trimmed.starts_with("//")
        {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    map
}

fn find_sidecar(base: &str, exts: &[&str]) -> Option<std::path::PathBuf> {
    for ext in exts {
        let p = Path::new(&format!("{base}{ext}")).to_path_buf();
        if p.exists() {
            return Some(p);
        }
    }
    None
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
    // SQL Anywhere 17 page 0 carries `00 00 00 00 00 00 69 00` header bytes, log2(page_size) at offset 0x1A..0x1C,
    // and total page count at offset 0x1C..0x20. Older/synthetic headers may carry direct page size at 0x06 or 0x18.
    let sa17_shift = if page0.len() >= 0x20 && page0[0..6] == [0u8; 6] && page0[6] == 0x69 {
        let shift = u16::from_le_bytes([page0[0x1A], page0[0x1B]]);
        if (10..=15).contains(&shift) {
            Some(shift)
        } else {
            None
        }
    } else {
        None
    };
    let sa17_page_count = sa17_shift
        .map(|_| u32::from_le_bytes([page0[0x1C], page0[0x1D], page0[0x1E], page0[0x1F]]));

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
    let guessed_ps = if let Some(shift) = sa17_shift {
        1u32 << shift
    } else if [2048, 4096, 8192, 16384].contains(&page_size_le16_a) {
        page_size_le16_a
    } else if [2048, 4096, 8192, 16384].contains(&page_size_le16_b) {
        page_size_le16_b
    } else {
        4096
    };

    let ascii_lossy = String::from_utf8_lossy(&page0);
    let has_sa_marker = sa17_shift.is_some()
        || ascii_lossy.contains("SQL Anywhere")
        || ascii_lossy.contains("Adaptive Server Anywhere")
        || ascii_lossy.contains("Sybase")
        || ascii_lossy.contains("QuickBooks")
        || (page0.len() >= 4 && (page0[0..2] == [0x01, 0x00] || page0[0..2] == [0x09, 0x00]));
    let page_encryption_likely = entropy > 7.75 && !has_sa_marker;
    let is_sql_anywhere = has_sa_marker || !page_encryption_likely;

    let base = path.to_string_lossy().into_owned();
    let active_tlg = find_sidecar(&base, &[".TLG", ".tlg"]);
    let active_nd = find_sidecar(&base, &[".ND", ".nd"]);
    let active_dsn = find_sidecar(&base, &[".DSN", ".dsn"]);
    let has_dsn = active_dsn.is_some();

    let mut nd_kv = BTreeMap::new();
    if let Some(np) = &active_nd {
        if let Ok(raw) = fs::read_to_string(np) {
            nd_kv = parse_nd_kv(&raw);
        }
    }
    let mut dsn_kv = BTreeMap::new();
    if let Some(dp) = &active_dsn {
        if let Ok(raw) = fs::read_to_string(dp) {
            dsn_kv = parse_nd_kv(&raw);
        }
    }

    let server_ip = nd_kv.get("serverip").cloned().unwrap_or_default();
    let engine_name = nd_kv
        .get("enginename")
        .or_else(|| dsn_kv.get("servername"))
        .cloned()
        .unwrap_or_default();
    let db_name = nd_kv
        .get("dbname")
        .or_else(|| dsn_kv.get("databasename"))
        .cloned()
        .unwrap_or_default();
    let server_port = nd_kv
        .get("serverport")
        .cloned()
        .unwrap_or_else(|| "55373".into());
    let file_mode = nd_kv
        .get("filemode")
        .cloned()
        .or_else(|| match nd_kv.get("servermode").map(String::as_str) {
            Some("1") => Some("Local / Single-User (ServerMode=1)".into()),
            Some("2") => Some("Multi-User Host (ServerMode=2)".into()),
            Some(other) => Some(format!("ServerMode={other}")),
            None => None,
        })
        .unwrap_or_default();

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
    if let Some(pages) = sa17_page_count {
        let mb = (pages as f64 * guessed_ps as f64) / (1024.0 * 1024.0);
        notes.push(format!(
            "SQL Anywhere 17 header detected: page_size={guessed_ps}, pages={pages} (~{mb:.1} MB)"
        ));
    }
    if meta.len() >= (guessed_ps as u64) * 2 && file.seek(SeekFrom::Start(guessed_ps as u64)).is_ok() {
        let mut page1 = vec![0u8; guessed_ps as usize];
        if let Ok(n1) = file.read(&mut page1) {
            page1.truncate(n1);
            let p1_ent = shannon_entropy_bits(&page1);
            if has_linear_simple_obfuscation(&page1) {
                notes.push(format!(
                    "Page 1 entropy {:.2} bits/byte with linear byte progression: SQL Anywhere Simple Obfuscation (not AES)",
                    p1_ent
                ));
            } else {
                notes.push(format!("Read-only page 1 entropy: {:.2} bits/byte", p1_ent));
            }
        }
    }
    match detect_local_sql_anywhere_odbc() {
        Some(drv) => notes.push(format!("Local ODBC driver available: {drv}")),
        None => notes.push("No local QB SQL Anywhere ODBC driver installed (direct table decryption uses ODBC or QuickBooks RDS host)".into()),
    }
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

    #[test]
    fn probes_sa17_header_and_real_nd_dsn_format() {
        let dir = std::env::temp_dir().join(format!("fb_qbw_sa17_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let qbw = dir.join("enterprise_sample.qbw");
        let mut page0 = vec![0u8; 4096];
        page0[6] = 0x69;
        page0[0x1A..0x1C].copy_from_slice(&12u16.to_le_bytes()); // 1 << 12 = 4096
        page0[0x1C..0x20].copy_from_slice(&626_888u32.to_le_bytes());
        fs::write(&qbw, &page0).unwrap();

        fs::write(
            dir.join("enterprise_sample.qbw.ND"),
            "// QuickBooks config\n[NetConnect]\nServerIp=127.0.0.1\nEngineName=QB_HOST_34\nServerPort=50383\nServerMode=1\n",
        )
        .unwrap();
        fs::write(
            dir.join("enterprise_sample.qbw.DSN"),
            "// QuickBooks ODBC DSN\n[ODBC]\nDRIVER=QB SQL Anywhere\nServerName=QB_HOST_34\nDatabaseName=00001111222233334444555566667777\n",
        )
        .unwrap();

        let rep = probe_qbw_file(&qbw).unwrap();
        assert!(rep.is_sql_anywhere);
        assert_eq!(rep.page_size, 4096);
        assert_eq!(rep.format_version, "SQL Anywhere 17 (QBDBMgrN Engine)");
        assert!(rep.has_nd);
        assert!(rep.has_dsn);
        assert_eq!(rep.nd_server_ip, "127.0.0.1");
        assert_eq!(rep.nd_engine_name, "QB_HOST_34");
        assert_eq!(rep.nd_server_port, "50383");
        assert_eq!(rep.nd_db_name, "00001111222233334444555566667777");
        assert_eq!(rep.nd_file_mode, "Local / Single-User (ServerMode=1)");
        assert!(rep.notes.iter().any(|n| n.contains("pages=626888")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_page1_simple_obfuscation_read_only() {
        let dir = std::env::temp_dir().join(format!("fb_qbw_p1_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let qbw = dir.join("obf_sample.qbw");
        let mut buf = vec![0u8; 8192];
        buf[6] = 0x69;
        buf[0x1A..0x1C].copy_from_slice(&12u16.to_le_bytes());
        buf[0x1C..0x20].copy_from_slice(&2u32.to_le_bytes());
        // Synthetic Page 1 matching SQL Anywhere Simple Obfuscation stride-2 progression
        let mut even = 0xF2u8;
        let mut odd = 0x71u8;
        for pair in 0..2048 {
            buf[4096 + pair * 2] = even;
            buf[4096 + pair * 2 + 1] = odd;
            even = even.wrapping_sub(2);
            odd = odd.wrapping_sub(2);
        }
        fs::write(&qbw, &buf).unwrap();
        let rep = probe_qbw_file(&qbw).unwrap();
        assert!(rep
            .notes
            .iter()
            .any(|n| n.contains("SQL Anywhere Simple Obfuscation")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn probes_optional_env_qbw_read_only() {
        let Ok(path) = std::env::var("FOSSBOOKS_TEST_QBW") else {
            return;
        };
        let rep = probe_qbw_file(Path::new(&path)).expect("probe FOSSBOOKS_TEST_QBW");
        println!("{rep:#?}");
        assert!(rep.is_sql_anywhere);
        assert_eq!(rep.page_size, 4096);
        assert!(rep.has_nd);
        assert!(rep.has_dsn);
        assert!(rep.has_tlg);
    }
}

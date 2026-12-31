#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gui;

use chrono::{NaiveDate, Utc};
use fossbooks_core::starter::demo_dataset;
use fossbooks_core::{
    Account, AccountType, Address, Customer, Invoice, Item, ItemKind, Money, TxnHeader, TxnKind,
    Vendor, WriteMode, FOSSBOOKS_VERSION,
};
use fossbooks_db::{
    build_http_router, spawn_tcp_listener, ServerState, DEFAULT_HTTP_ADDR, DEFAULT_PIPE_NAME,
    DEFAULT_TCP_ADDR,
};
use fossbooks_urd::import_piparr::import_piparr_directory;
use fossbooks_urd::qbw_native::DEFAULT_CATALOG_SCAN_PAGES;
use fossbooks_urd::{
    extract_qbw_dataset, load_or_create_master_key, restrict_dir_to_admins, DerivedKeys, UrdStore,
};
use gui::{run_server_manager_gui, ServerManagerConfig};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tracing::{error, info, warn};

#[cfg(windows)]
fn attach_parent_console_if_cli(args: &[String]) {
    let is_cli = args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--version"
                | "-V"
                | "--headless"
                | "--service"
                | "--verify-chain"
                | "--sync-qbw-users"
                | "--backup"
                | "--import-piparr"
        )
    });
    if !is_cli {
        return;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dwprocessid: u32) -> i32;
    }
    unsafe {
        let _ = AttachConsole(0xFFFF_FFFF);
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_cli(_args: &[String]) {}

fn default_data_dir() -> PathBuf {
    if !cfg!(windows) {
        return PathBuf::from("./fossbooks_data");
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_data = PathBuf::from(local).join("FOSSBooks").join("data");
        if local_data.exists() {
            return local_data;
        }
    }
    PathBuf::from(r"C:\FOSSBooks\data")
}

fn split_port(addr: &str, fallback: &str) -> String {
    addr.rsplit(':')
        .next()
        .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(fallback)
        .to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    attach_parent_console_if_cli(&args);
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fossbooks-db {}", fossbooks_core::FOSSBOOKS_VERSION);
        return;
    }
    let mut data_dir = default_data_dir();
    let mut company_file: Option<PathBuf> = None;
    let mut company_name: Option<String> = None;
    let mut pipe_name = DEFAULT_PIPE_NAME.to_string();
    let mut tcp_addr = DEFAULT_TCP_ADDR.to_string();
    let mut tcp_explicit = false;
    let mut http_addr = DEFAULT_HTTP_ADDR.to_string();
    let mut seed_demo = false;
    let mut import_dir: Option<PathBuf> = None;
    let mut sync_qbw_users: Option<PathBuf> = None;
    let mut bg_qbw_sync_path: Option<PathBuf> = None;
    let mut bg_piparr_sync_url: Option<String> = None;
    let mut require_auth = false;
    let mut read_only_default = false;
    let mut verify_only = false;
    let mut backup_out: Option<PathBuf> = None;
    let mut web_dist: Option<PathBuf> = None;
    let mut headless = false;
    let mut auto_start = false;
    let mut lan_share = false;
    let mut screenshot_out: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" if i + 1 < args.len() => {
                data_dir = PathBuf::from(&args[i + 1]);
                auto_start = true;
                i += 2;
            }
            "--company-file" if i + 1 < args.len() => {
                company_file = Some(PathBuf::from(&args[i + 1]));
                auto_start = true;
                i += 2;
            }
            "--company-name" if i + 1 < args.len() => {
                company_name = Some(args[i + 1].clone());
                i += 2;
            }
            "--pipe-name" if i + 1 < args.len() => {
                pipe_name = args[i + 1].clone();
                i += 2;
            }
            "--tcp-addr" if i + 1 < args.len() => {
                tcp_addr = args[i + 1].clone();
                tcp_explicit = true;
                lan_share = tcp_addr.starts_with("0.0.0.0");
                i += 2;
            }
            "--http-addr" if i + 1 < args.len() => {
                http_addr = args[i + 1].clone();
                i += 2;
            }
            "--web-dist" if i + 1 < args.len() => {
                web_dist = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--import-piparr" if i + 1 < args.len() => {
                import_dir = Some(PathBuf::from(&args[i + 1]));
                headless = true;
                i += 2;
            }
            "--sync-qbw-users" if i + 1 < args.len() => {
                sync_qbw_users = Some(PathBuf::from(&args[i + 1]));
                headless = true;
                i += 2;
            }
            "--qbw-user-sync-path" if i + 1 < args.len() => {
                bg_qbw_sync_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--piparr-sync-url" if i + 1 < args.len() => {
                bg_piparr_sync_url = Some(args[i + 1].clone());
                i += 2;
            }
            "--require-auth" => {
                require_auth = true;
                i += 1;
            }
            "--read-only-default" => {
                read_only_default = true;
                i += 1;
            }
            "--backup" if i + 1 < args.len() => {
                backup_out = Some(PathBuf::from(&args[i + 1]));
                headless = true;
                i += 2;
            }
            "--seed-demo" => {
                seed_demo = true;
                i += 1;
            }
            "--verify-chain" => {
                verify_only = true;
                headless = true;
                i += 1;
            }
            "--headless" | "--service" => {
                headless = true;
                i += 1;
            }
            "--auto-start" => {
                auto_start = true;
                i += 1;
            }
            "--lan" => {
                lan_share = true;
                if !tcp_explicit {
                    tcp_addr = "0.0.0.0:24840".to_string();
                }
                i += 1;
            }
            "--screenshot" if i + 1 < args.len() => {
                screenshot_out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }

    if headless {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(run_headless(
            data_dir,
            company_file,
            company_name,
            pipe_name,
            tcp_addr,
            http_addr,
            seed_demo,
            import_dir,
            sync_qbw_users,
            bg_qbw_sync_path,
            bg_piparr_sync_url,
            require_auth,
            read_only_default,
            verify_only,
            backup_out,
            web_dist,
        ));
        return;
    }

    let cfg = ServerManagerConfig {
        data_dir,
        company_file,
        pipe_name,
        tcp_port: split_port(&tcp_addr, "24840"),
        http_port: split_port(&http_addr, "24841"),
        lan_share,
        seed_demo,
        web_dist,
        auto_start,
        screenshot_out,
    };
    if let Err(e) = run_server_manager_gui(cfg) {
        eprintln!("FOSSBooks Database Server Manager GUI error: {e}");
        std::process::exit(1);
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_headless(
    data_dir: PathBuf,
    company_file: Option<PathBuf>,
    company_name: Option<String>,
    pipe_name: String,
    tcp_addr: String,
    http_addr: String,
    seed_demo: bool,
    import_dir: Option<PathBuf>,
    sync_qbw_users: Option<PathBuf>,
    bg_qbw_sync_path: Option<PathBuf>,
    bg_piparr_sync_url: Option<String>,
    require_auth: bool,
    read_only_default: bool,
    verify_only: bool,
    backup_out: Option<PathBuf>,
    web_dist: Option<PathBuf>,
) {
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "fossbooks_db=info,info".into()),
        )
        .init();

    let db_path = company_file.unwrap_or_else(|| data_dir.join("company.fbw"));
    let key_dir = data_dir.join("keys");
    let backup_dir = data_dir.join("backup");

    let master = match load_or_create_master_key(&key_dir) {
        Ok(k) => k,
        Err(e) => {
            error!("master key load failed: {e}");
            std::process::exit(1);
        }
    };
    let _ = restrict_dir_to_admins(&backup_dir);
    let keys = DerivedKeys::from_master(&master).expect("hkdf derive");
    let store = Arc::new(UrdStore::open(&db_path, keys).expect("open urdarbrunnr store"));

    if seed_demo {
        let seeded = store
            .seed_if_empty(&demo_dataset(), "fossbooks-init")
            .expect("seed demo");
        info!("seed_if_empty: seeded={seeded}");
    }

    if let Some(dir) = import_dir {
        let report = import_piparr_directory(&store, &dir, "piparr-importer")
            .expect("import piparr directory");
        info!(
            "piparr import complete: files={}, records={}",
            report.files_scanned, report.records_imported
        );
    }

    if let Some(qbw_path) = sync_qbw_users {
        let fast = fossbooks_urd::FastQbwStore::open_read_only(&qbw_path)
            .unwrap_or_else(|e| {
                error!("open read-only qbw '{}': {e}", qbw_path.display());
                std::process::exit(1);
            });
        let cat = fast
            .scan_catalog_single_pass(Some(DEFAULT_CATALOG_SCAN_PAGES))
            .unwrap_or_else(|e| {
                error!("scan qbw catalog '{}': {e}", qbw_path.display());
                std::process::exit(1);
            });
        let users = fast.read_isysuser_accounts(&cat);
        let synced = store
            .sync_qbw_isys_users(&users, "qbw-user-sync")
            .unwrap_or_else(|e| {
                error!("sync qbw users into fbw: {e}");
                std::process::exit(1);
            });
        println!("SYNCED_QBW_USERS={synced}");
        info!(
            "synced {synced} ISYSUSER accounts read-only from {}",
            qbw_path.display()
        );
        if !verify_only && backup_out.is_none() {
            return;
        }
    }

    if verify_only {
        let rep = store.verify_audit_chain().expect("verify audit chain");
        println!("{}", serde_json::to_string_pretty(&rep).unwrap());
        if !rep.ok {
            std::process::exit(2);
        }
        return;
    }

    if let Some(out) = backup_out {
        let rep = store
            .backup_sealed(&out, 64 * 1024 * 1024)
            .expect("sealed backup");
        println!("{}", serde_json::to_string_pretty(&rep).unwrap());
        return;
    }

    // Background in-process mirror & ISYSUSER sync (avoids redb exclusive-lock contention)
    if bg_piparr_sync_url.is_some() || bg_qbw_sync_path.is_some() {
        let sync_store = store.clone();
        let piparr_url = bg_piparr_sync_url.clone();
        let qbw_path = bg_qbw_sync_path.clone();
        let cname = company_name.clone();
        let status_file = data_dir.join("mirror_sync_status.json");
        tokio::spawn(async move {
            let mut tick_count: u64 = 0;
            loop {
                let run_qbw_users = tick_count == 0 || tick_count.is_multiple_of(24);
                let res = sync_live_mirror_once(
                    &sync_store,
                    piparr_url.as_deref(),
                    qbw_path.as_deref(),
                    cname.as_deref(),
                    run_qbw_users,
                )
                .await;
                let status_json = match &res {
                    Ok(summary) => {
                        info!("mirror sync pass complete: {summary}");
                        serde_json::json!({
                            "timestamp": Utc::now().to_rfc3339(),
                            "ok": true,
                            "summary": summary,
                        })
                    }
                    Err(e) => {
                        warn!("mirror sync pass failed: {e}");
                        serde_json::json!({
                            "timestamp": Utc::now().to_rfc3339(),
                            "ok": false,
                            "error": e,
                        })
                    }
                };
                if let Ok(bytes) = serde_json::to_vec_pretty(&status_json) {
                    let _ = std::fs::write(&status_file, bytes);
                }
                tick_count = tick_count.wrapping_add(1);
                tokio::time::sleep(Duration::from_secs(600)).await;
            }
        });
    }

    let mut st = ServerState::new(store.clone(), backup_dir, web_dist)
        .with_require_auth(require_auth);
    if read_only_default {
        st = st.with_write_mode(WriteMode::ReadOnlyVetting);
    }
    let state = Arc::new(st);

    #[cfg(windows)]
    {
        if let Err(e) = fossbooks_db::spawn_named_pipe_listener(state.clone(), &pipe_name) {
            error!("named pipe bind failed ({pipe_name}): {e}");
            std::process::exit(1);
        }
        info!("listening on RDS Named Pipe {pipe_name}");
    }
    #[cfg(unix)]
    {
        let sock_path = data_dir.join("fossbooks-db.sock");
        if let Err(e) = fossbooks_db::spawn_unix_socket_listener(
            state.clone(),
            sock_path.to_str().unwrap_or("/tmp/fossbooks-db.sock"),
        ) {
            error!("unix socket bind failed: {e}");
        } else {
            info!("listening on Unix socket {}", sock_path.display());
        }
    }

    let bound_tcp = spawn_tcp_listener(state.clone(), &tcp_addr)
        .await
        .expect("bind tcp");
    info!(
        "listening on LAN TCP {bound_tcp} (require_auth={require_auth}, read_only_default={read_only_default})"
    );

    let http_listener = TcpListener::bind(&http_addr).await.expect("bind http");
    let bound_http = http_listener.local_addr().unwrap();
    info!("listening on Web/HTTP {bound_http}");

    let router = build_http_router(state);
    axum::serve(http_listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
            info!("shutting down fossbooks-db");
        })
        .await
        .expect("http server");
}

async fn sync_live_mirror_once(
    store: &Arc<UrdStore>,
    piparr_url: Option<&str>,
    qbw_path: Option<&Path>,
    company_name: Option<&str>,
    sync_qbw_users: bool,
) -> Result<String, String> {
    let mut accounts: Vec<Account> = Vec::new();
    let mut customers: Vec<Customer> = Vec::new();
    let mut vendors: Vec<Vendor> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut invoices: Vec<Invoice> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    if let Some(url) = piparr_url.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(hp) = parse_host_port(url) {
            let mut client = PiparrSyncClient::new(hp);
            match client
                .get_json("/api/directory", Duration::from_secs(45))
                .await
            {
                Ok(v) => {
                    if let Some(arr) = v.get("contacts").and_then(|x| x.as_array()) {
                        for (idx, c) in arr.iter().enumerate() {
                            let ty = val_str(c, "type");
                            if ty.eq_ignore_ascii_case("customer") {
                                customers.push(customer_from_dir(c));
                            } else if ty.eq_ignore_ascii_case("vendor") {
                                vendors.push(vendor_from_dir(idx, c));
                            }
                        }
                    }
                }
                Err(e) => {
                    warn!("piparr /api/directory failed: {e}");
                    notes.push(format!("dir_err={e}"));
                }
            }
            match client
                .get_json("/api/inventory?limit=5000&offset=0", Duration::from_secs(30))
                .await
            {
                Ok(v) => {
                    if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
                        for (idx, it) in arr.iter().enumerate() {
                            items.push(item_from_inv_json(idx, it));
                        }
                    }
                }
                Err(e) => {
                    warn!("piparr /api/inventory failed: {e}");
                    notes.push(format!("inv_err={e}"));
                }
            }
            match client
                .get_json("/api/owner/metrics", Duration::from_secs(15))
                .await
            {
                Ok(v) => {
                    if let Some(arr) = v
                        .get("metrics")
                        .and_then(|m| m.get("accounts"))
                        .and_then(|a| a.as_array())
                    {
                        for (idx, a) in arr.iter().enumerate() {
                            let name = val_str(a, "name");
                            if name.is_empty() {
                                continue;
                            }
                            let ty_s = a
                                .get("type")
                                .and_then(|x| x.as_str())
                                .unwrap_or("OtherAsset");
                            let bal = a.get("balance").and_then(|x| x.as_f64()).unwrap_or(0.0);
                            accounts.push(Account {
                                list_id: format!("acct-live-{idx}"),
                                edit_sequence: 1,
                                account_number: String::new(),
                                name: name.clone(),
                                full_name: name,
                                account_type: map_acct_type(ty_s),
                                description: ty_s.to_string(),
                                balance: Money((bal * 100.0).round() as i64),
                                is_active: true,
                            });
                        }
                    }
                }
                Err(e) => {
                    warn!("piparr /api/owner/metrics failed: {e}");
                    notes.push(format!("metrics_err={e}"));
                }
            }
            match client
                .get_json("/api/orders?limit=250", Duration::from_secs(20))
                .await
            {
                Ok(v) => {
                    if let Some(arr) = v.get("orders").and_then(|x| x.as_array()) {
                        for o in arr {
                            invoices.push(invoice_from_order(o));
                        }
                    }
                }
                Err(e) => {
                    warn!("piparr /api/orders failed: {e}");
                    notes.push(format!("orders_err={e}"));
                }
            }
        }
    }

    let need_qbw_entities = accounts.is_empty()
        || customers.is_empty()
        || vendors.is_empty()
        || items.is_empty()
        || invoices.is_empty();
    if let Some(qp) = qbw_path {
        if sync_qbw_users || need_qbw_entities {
            let candidates = qbw_readable_candidates(qp);
            if !candidates.is_empty() {
                let store_clone = store.clone();
                let qbw_res = tokio::task::spawn_blocking(
                    move || -> Result<(Option<fossbooks_urd::QbwExtractedDataset>, usize), String> {
                        let mut last_err = String::from("no readable qbw/adr candidate");
                        for cand in candidates {
                            if need_qbw_entities {
                                match extract_qbw_dataset(&cand) {
                                    Ok(ds) => {
                                        let synced = if sync_qbw_users {
                                            store_clone
                                                .sync_qbw_isys_users(&ds.isys_users, "qbw-user-sync")
                                                .unwrap_or(0)
                                        } else {
                                            0
                                        };
                                        return Ok((Some(ds), synced));
                                    }
                                    Err(e) => last_err = format!("{}: {e}", cand.display()),
                                }
                            } else {
                                match fossbooks_urd::FastQbwStore::open_read_only(&cand)
                                    .and_then(|fast| {
                                        let cat = fast.scan_catalog_single_pass(Some(
                                            DEFAULT_CATALOG_SCAN_PAGES,
                                        ))?;
                                        Ok(fast.read_isysuser_accounts(&cat))
                                    }) {
                                    Ok(users) => {
                                        let synced = store_clone
                                            .sync_qbw_isys_users(&users, "qbw-user-sync")
                                            .map_err(|e| e.to_string())?;
                                        info!("background ISYSUSER sync updated {synced} accounts from {}", cand.display());
                                        return Ok((None, synced));
                                    }
                                    Err(e) => last_err = format!("{}: {e}", cand.display()),
                                }
                            }
                        }
                        Err(last_err)
                    },
                )
                .await;

                match qbw_res {
                    Ok(Ok((ds_opt, synced_u))) => {
                        if synced_u > 0 {
                            notes.push(format!("isys_users={synced_u}"));
                        }
                        if let Some(ds) = ds_opt {
                            if accounts.is_empty() {
                                accounts = ds.accounts;
                            }
                            if customers.is_empty() {
                                customers = ds.customers;
                            }
                            if vendors.is_empty() {
                                vendors = ds.vendors;
                            }
                            if items.is_empty() {
                                items = ds.items;
                            }
                            if invoices.is_empty() {
                                invoices = ds.invoices;
                            }
                        }
                    }
                    Ok(Err(e)) => {
                        // Non-fatal when live .qbw is exclusively locked by QBDBMgrN; still save Piparr snapshot.
                        warn!("qbw sync skipped (locked or unreadable): {e}");
                        notes.push(format!("qbw_skip={e}"));
                    }
                    Err(e) => {
                        warn!("qbw sync task join error: {e}");
                        notes.push(format!("qbw_join={e}"));
                    }
                }
            }
        }
    }

    let mut upserted = 0u64;
    if !accounts.is_empty()
        || !customers.is_empty()
        || !vendors.is_empty()
        || !items.is_empty()
        || !invoices.is_empty()
    {
        let st = store.clone();
        let cn = company_name.map(String::from);
        let accts_len = accounts.len();
        let custs_len = customers.len();
        let vends_len = vendors.len();
        let items_len = items.len();
        let invs_len = invoices.len();
        upserted = tokio::task::spawn_blocking(move || {
            st.sync_mirror_snapshot(
                cn.as_deref(),
                &accounts,
                &customers,
                &vendors,
                &items,
                &invoices,
                "piparr-mirror-sync",
            )
            .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| format!("mirror upsert join: {e}"))??;
        notes.push(format!(
            "upserted={upserted} (accts={accts_len}, custs={custs_len}, vends={vends_len}, items={items_len}, invs={invs_len})"
        ));
    }
    Ok(if notes.is_empty() {
        format!("upserted={upserted}")
    } else {
        notes.join("; ")
    })
}

fn qbw_readable_candidates(primary: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if primary.exists() {
        out.push(primary.to_path_buf());
    }
    // Check QuickBooks Auto Data Recovery (.qbw.adr) sibling directory when live .qbw is exclusively locked
    if let Some(parent) = primary.parent() {
        let adr_dir = parent.join("QuickBooksAutoDataRecovery");
        if adr_dir.is_dir() {
            let mut adrs: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&adr_dir) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    if p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_ascii_lowercase().ends_with(".qbw.adr"))
                        .unwrap_or(false)
                    {
                        let mtime = ent
                            .metadata()
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::UNIX_EPOCH);
                        adrs.push((mtime, p));
                    }
                }
            }
            adrs.sort_by_key(|a| std::cmp::Reverse(a.0));
            for (_, p) in adrs {
                out.push(p);
            }
        }
    }
    out
}

struct PiparrSyncClient {
    host_port: String,
    session_token: Option<String>,
    cookies: BTreeMap<String, String>,
}

impl PiparrSyncClient {
    fn new(host_port: String) -> Self {
        Self {
            host_port,
            session_token: None,
            cookies: BTreeMap::new(),
        }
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
        Some(
            self.cookies
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    async fn ensure_token(&mut self) -> Result<String, String> {
        if let Some(t) = &self.session_token {
            return Ok(t.clone());
        }
        let ch = self.cookie_header();
        let (code, body, sc) = local_http_get_raw(
            &self.host_port,
            "/api/session/token",
            None,
            ch.as_deref(),
            Duration::from_secs(5),
        )
        .await?;
        self.ingest_cookies(sc);
        if code != 200 {
            return Err(format!("HTTP {code} on /api/session/token"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|e| format!("json /api/session/token: {e}"))?;
        let tok = v
            .get("session_token")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "missing session_token field".to_string())?
            .to_string();
        self.session_token = Some(tok.clone());
        Ok(tok)
    }

    async fn get_json(&mut self, path: &str, dur: Duration) -> Result<Value, String> {
        let tok = self.ensure_token().await.ok();
        let ch = self.cookie_header();
        let (mut code, mut body, sc) = local_http_get_raw(
            &self.host_port,
            path,
            tok.as_deref(),
            ch.as_deref(),
            dur,
        )
        .await?;
        self.ingest_cookies(sc);
        if code == 401 || code == 403 {
            self.session_token = None;
            let new_tok = self.ensure_token().await?;
            let ch2 = self.cookie_header();
            let retry = local_http_get_raw(
                &self.host_port,
                path,
                Some(&new_tok),
                ch2.as_deref(),
                dur,
            )
            .await?;
            self.ingest_cookies(retry.2);
            code = retry.0;
            body = retry.1;
        }
        if code != 200 {
            return Err(format!("HTTP {code} on {path}"));
        }
        serde_json::from_slice::<Value>(&body).map_err(|e| format!("json {path}: {e}"))
    }
}

fn parse_host_port(url: &str) -> Result<String, String> {
    let without = url
        .trim()
        .strip_prefix("http://")
        .or_else(|| url.trim().strip_prefix("https://"))
        .unwrap_or(url.trim());
    let hp = without.split('/').next().unwrap_or("").trim();
    if hp.is_empty() {
        return Err("empty host".into());
    }
    if hp.contains(':') {
        Ok(hp.to_string())
    } else {
        Ok(format!("{hp}:80"))
    }
}

async fn local_http_get_raw(
    host_port: &str,
    path: &str,
    session_token: Option<&str>,
    cookie_hdr: Option<&str>,
    dur: Duration,
) -> Result<(u16, Vec<u8>, Vec<String>), String> {
    let mut stream = tokio::time::timeout(dur, TcpStream::connect(host_port))
        .await
        .map_err(|_| format!("timeout connecting {host_port}"))?
        .map_err(|e| format!("connect {host_port}: {e}"))?;
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nUser-Agent: FOSSBooks/{FOSSBOOKS_VERSION}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if let Some(tok) = session_token {
        req.push_str(&format!("X-Piparr-Session-Token: {tok}\r\n"));
    }
    if let Some(ck) = cookie_hdr {
        if !ck.trim().is_empty() {
            req.push_str(&format!("Cookie: {ck}\r\n"));
        }
    }
    req.push_str("\r\n");
    let raw = tokio::time::timeout(dur, async {
        stream.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
        let mut buf = Vec::with_capacity(32 * 1024);
        stream.read_to_end(&mut buf).await.map_err(|e| e.to_string())?;
        Ok::<Vec<u8>, String>(buf)
    })
    .await
    .map_err(|_| format!("timeout reading {path}"))??;
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response".to_string())?;
    let hdr = String::from_utf8_lossy(&raw[..sep]);
    let code = hdr
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let mut set_cookies = Vec::new();
    for line in hdr.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("set-cookie") {
                set_cookies.push(v.trim().to_string());
            }
        }
    }
    let chunked = hdr
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    let body_raw = &raw[sep + 4..];
    let body = if chunked {
        decode_chunked_bytes(body_raw)
    } else {
        body_raw.to_vec()
    };
    Ok((code, body, set_cookies))
}

fn decode_chunked_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < input.len() {
        let Some(rel) = input[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let line = String::from_utf8_lossy(&input[pos..pos + rel]);
        let hex_sz = line.split(';').next().unwrap_or("").trim();
        let Ok(sz) = usize::from_str_radix(hex_sz, 16) else {
            break;
        };
        pos += rel + 2;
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

fn val_str(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn money_val(v: Option<&Value>) -> Money {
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

fn map_acct_type(s: &str) -> AccountType {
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

fn customer_from_dir(v: &Value) -> Customer {
    let name = val_str(v, "name");
    let serial = val_str(v, "serial");
    let addr = Address {
        addr1: val_str(v, "address"),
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
        balance: money_val(v.get("balance")),
        customer_type: "Wholesale".into(),
        is_active: v.get("active").and_then(|x| x.as_bool()).unwrap_or(true),
        notes: String::new(),
    }
}

fn vendor_from_dir(idx: usize, v: &Value) -> Vendor {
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
        balance: money_val(v.get("balance")),
        is_1099: false,
        is_active: v.get("active").and_then(|x| x.as_bool()).unwrap_or(true),
    }
}

fn item_from_inv_json(idx: usize, v: &Value) -> Item {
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
    let stock = v.get("stock_on_hand").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let mut uom = val_str(v, "default_uom");
    if uom.is_empty() {
        uom = "case".into();
    }
    Item {
        list_id,
        edit_sequence: 1,
        name: display.clone(),
        full_name: if item_name.is_empty() { display } else { item_name },
        sku: code,
        kind: ItemKind::Inventory,
        sales_desc: if desc.is_empty() {
            val_str(v, "item_name")
        } else {
            desc.clone()
        },
        purchase_desc: desc,
        sales_price: money_val(v.get("base_price")),
        purchase_cost: money_val(v.get("cost_basis")),
        uom,
        income_account_id: String::new(),
        cogs_account_id: String::new(),
        asset_account_id: String::new(),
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

fn invoice_from_order(v: &Value) -> Invoice {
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
            format!("mir-{ref_number}")
        } else {
            id
        }
    };
    let customer = val_str(v, "customer");
    let txn_date = NaiveDate::parse_from_str(&val_str(v, "txn_date"), "%Y-%m-%d")
        .unwrap_or_else(|_| Utc::now().date_naive());
    let total = money_val(v.get("total_amount"));
    let now = Utc::now();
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
            account_id: String::new(),
            class_name: String::new(),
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
        template_name: "Invoice".into(),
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

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gui;

use fossbooks_core::starter::demo_dataset;
use fossbooks_db::{
    build_http_router, spawn_tcp_listener, ServerState, DEFAULT_HTTP_ADDR, DEFAULT_PIPE_NAME,
    DEFAULT_TCP_ADDR,
};
use fossbooks_urd::import_piparr::import_piparr_directory;
use fossbooks_urd::{load_or_create_master_key, restrict_dir_to_admins, DerivedKeys, UrdStore};
use gui::{run_server_manager_gui, ServerManagerConfig};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing::{error, info};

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
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fossbooks-db {}", fossbooks_core::FOSSBOOKS_VERSION);
        return;
    }
    let mut data_dir = default_data_dir();
    let mut company_file: Option<PathBuf> = None;
    let mut pipe_name = DEFAULT_PIPE_NAME.to_string();
    let mut tcp_addr = DEFAULT_TCP_ADDR.to_string();
    let mut http_addr = DEFAULT_HTTP_ADDR.to_string();
    let mut seed_demo = false;
    let mut import_dir: Option<PathBuf> = None;
    let mut sync_qbw_users: Option<PathBuf> = None;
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
            "--pipe-name" if i + 1 < args.len() => {
                pipe_name = args[i + 1].clone();
                i += 2;
            }
            "--tcp-addr" if i + 1 < args.len() => {
                tcp_addr = args[i + 1].clone();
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
            pipe_name,
            tcp_addr,
            http_addr,
            seed_demo,
            import_dir,
            sync_qbw_users,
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
    pipe_name: String,
    tcp_addr: String,
    http_addr: String,
    seed_demo: bool,
    import_dir: Option<PathBuf>,
    sync_qbw_users: Option<PathBuf>,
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
        let cat = fast.scan_catalog_single_pass(Some(1_500)).unwrap_or_else(|e| {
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
        info!("synced {synced} ISYSUSER accounts read-only from {}", qbw_path.display());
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

    let state = Arc::new(ServerState::new(store.clone(), backup_dir, web_dist));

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
    info!("listening on LAN TCP {bound_tcp}");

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

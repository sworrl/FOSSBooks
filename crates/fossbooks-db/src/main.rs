use fossbooks_core::starter::demo_dataset;
use fossbooks_db::{
    build_http_router, spawn_tcp_listener, ServerState, DEFAULT_HTTP_ADDR, DEFAULT_PIPE_NAME,
    DEFAULT_TCP_ADDR,
};
use fossbooks_urd::import_piparr::import_piparr_directory;
use fossbooks_urd::{load_or_create_master_key, restrict_dir_to_admins, DerivedKeys, UrdStore};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing::{error, info};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "fossbooks_db=info,info".into()),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    let mut data_dir = PathBuf::from(r"C:\FOSSBooks\data");
    if !cfg!(windows) {
        data_dir = PathBuf::from("./fossbooks_data");
    }
    let mut company_file: Option<PathBuf> = None;
    let mut pipe_name = DEFAULT_PIPE_NAME.to_string();
    let mut tcp_addr = DEFAULT_TCP_ADDR.to_string();
    let mut http_addr = DEFAULT_HTTP_ADDR.to_string();
    let mut seed_demo = false;
    let mut import_dir: Option<PathBuf> = None;
    let mut verify_only = false;
    let mut backup_out: Option<PathBuf> = None;
    let mut web_dist: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" if i + 1 < args.len() => {
                data_dir = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--company-file" if i + 1 < args.len() => {
                company_file = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--pipe-name" if i + 1 < args.len() => {
                pipe_name = args[i + 1].clone();
                i += 2;
            }
            "--tcp-addr" if i + 1 < args.len() => {
                tcp_addr = args[i + 1].clone();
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
                i += 2;
            }
            "--backup" if i + 1 < args.len() => {
                backup_out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--seed-demo" => {
                seed_demo = true;
                i += 1;
            }
            "--verify-chain" => {
                verify_only = true;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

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

    if verify_only {
        let rep = store.verify_audit_chain().expect("verify audit chain");
        println!("{}", serde_json::to_string_pretty(&rep).unwrap());
        if !rep.ok {
            std::process::exit(2);
        }
        return;
    }

    if let Some(out) = backup_out {
        let rep = store.backup_sealed(&out, 64 * 1024 * 1024).expect("sealed backup");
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

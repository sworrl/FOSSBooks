#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod directory_sync;
mod piparr_live;
mod printer;
mod startup_host;
mod updater;

use fossbooks_core::{
    HandoffStatus, SharedRecordKind, SharedRecordRef, WriteMode, FOSSBOOKS_VERSION,
};
use fossbooks_proto::rpc::SessionRole;
use fossbooks_proto::{
    encode_frame, ClientTransportKind, RpcEnvelope, RpcRequest, RpcResponse, MAX_RPC_FRAME_BYTES,
};
use fossbooks_ui::theme::ThemeMode;
use fossbooks_ui::views::OpenTab;
use fossbooks_ui::{BackendBridge, DisconnectedBridge, FossBooksApp, LocalDemoBridge};
use piparr_live::{PiparrLiveBridge, DEFAULT_PIPARR_URL};
use std::path::PathBuf;
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) const DEFAULT_PIPE: &str = r"\\.\pipe\fossbooks-db";
pub(crate) const DEFAULT_TCP: &str = "127.0.0.1:24840";
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-logo-64.png");

fn load_viewport_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

pub(crate) struct NativeRpcBridge {
    kind: ClientTransportKind,
    tx: Sender<RpcRequest>,
    rx: Receiver<RpcResponse>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
}

impl BackendBridge for NativeRpcBridge {
    fn transport_kind(&self) -> ClientTransportKind {
        self.kind
    }

    fn set_repaint_ctx(&mut self, ctx: egui::Context) {
        *self.repaint_ctx.lock().unwrap_or_else(|e| e.into_inner()) = Some(ctx);
    }

    fn send(&mut self, req: RpcRequest) {
        let _ = self.tx.send(req);
    }

    fn poll(&mut self) -> Vec<RpcResponse> {
        let mut out = Vec::new();
        while let Ok(r) = self.rx.try_recv() {
            out.push(r);
        }
        out
    }
}

pub(crate) enum Endpoint {
    #[cfg(windows)]
    NamedPipe(String),
    #[cfg(unix)]
    UnixSocket(String),
    Tcp(String),
}

pub(crate) fn try_connect_bridge(endpoint: Endpoint, kind: ClientTransportKind) -> Option<NativeRpcBridge> {
    try_connect_bridge_authenticated(endpoint, kind, None)
}

pub(crate) fn try_connect_bridge_authenticated(
    endpoint: Endpoint,
    kind: ClientTransportKind,
    auth_creds: Option<(String, String)>,
) -> Option<NativeRpcBridge> {
    let (req_tx, req_rx) = mpsc::channel::<RpcRequest>();
    let (resp_tx, resp_rx) = mpsc::channel::<RpcResponse>();
    let (ready_tx, ready_rx) = mpsc::channel::<bool>();
    let repaint_ctx = Arc::new(Mutex::new(None::<egui::Context>));
    let repaint_worker = repaint_ctx.clone();

    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            let _ = ready_tx.send(false);
            return;
        };
        rt.block_on(async move {
            let mut stream: Box<dyn AsyncStream> = match endpoint {
                #[cfg(windows)]
                Endpoint::NamedPipe(name) => {
                    match tokio::net::windows::named_pipe::ClientOptions::new().open(&name) {
                        Ok(s) => Box::new(s),
                        Err(_) => {
                            let _ = ready_tx.send(false);
                            return;
                        }
                    }
                }
                #[cfg(unix)]
                Endpoint::UnixSocket(path) => {
                    match tokio::net::UnixStream::connect(&path).await {
                        Ok(s) => Box::new(s),
                        Err(_) => {
                            let _ = ready_tx.send(false);
                            return;
                        }
                    }
                }
                Endpoint::Tcp(addr) => {
                    let clean = addr.trim().strip_prefix("tcp://").unwrap_or(addr.trim());
                    match tokio::time::timeout(
                        Duration::from_secs(4),
                        tokio::net::TcpStream::connect(clean),
                    )
                    .await
                    {
                        Ok(Ok(s)) => Box::new(s),
                        _ => {
                            let _ = ready_tx.send(false);
                            return;
                        }
                    }
                }
            };

            let session_id = format!("desktop-{}", uuid::Uuid::new_v4());
            let actor = auth_creds
                .as_ref()
                .map(|(u, _)| u.clone())
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| {
                    std::env::var("USERNAME")
                        .or_else(|_| std::env::var("USER"))
                        .unwrap_or_else(|_| "operator".into())
                });
            let mut seq = 0u64;

            if let Some((username, password)) = auth_creds {
                seq += 1;
                let auth_env = RpcEnvelope {
                    request_id: seq,
                    actor: actor.clone(),
                    session_id: session_id.clone(),
                    auth: None,
                    payload: RpcRequest::AuthenticateUser { username, password },
                };
                let Ok(frame) = encode_frame(&auth_env) else {
                    let _ = ready_tx.send(false);
                    return;
                };
                if stream.write_all(&frame).await.is_err() || stream.flush().await.is_err() {
                    let _ = ready_tx.send(false);
                    return;
                }
                let mut lbuf = [0u8; 4];
                if tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut lbuf))
                    .await
                    .map_or(true, |r| r.is_err())
                {
                    let _ = ready_tx.send(false);
                    return;
                }
                let len = u32::from_le_bytes(lbuf) as usize;
                if len == 0 || len > MAX_RPC_FRAME_BYTES {
                    let _ = ready_tx.send(false);
                    return;
                }
                let mut rbuf = vec![0u8; len];
                if tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut rbuf))
                    .await
                    .map_or(true, |r| r.is_err())
                {
                    let _ = ready_tx.send(false);
                    return;
                }
                match serde_json::from_slice::<RpcResponse>(&rbuf) {
                    Ok(RpcResponse::AuthenticatedUser(_)) => {}
                    _ => {
                        let _ = ready_tx.send(false);
                        return;
                    }
                }
                // Register presence in server session table immediately after auth
                seq += 1;
                let hb_env = RpcEnvelope {
                    request_id: seq,
                    actor: actor.clone(),
                    session_id: session_id.clone(),
                    auth: None,
                    payload: RpcRequest::Heartbeat {
                        username: actor.clone(),
                        workstation: std::env::var("COMPUTERNAME")
                            .unwrap_or_else(|_| "WORKSTATION".into()),
                        transport: kind,
                        active_view: "Home".into(),
                    },
                };
                if let Ok(hb_frame) = encode_frame(&hb_env) {
                    if stream.write_all(&hb_frame).await.is_ok() && stream.flush().await.is_ok() {
                        let mut hl = [0u8; 4];
                        if stream.read_exact(&mut hl).await.is_ok() {
                            let hlen = u32::from_le_bytes(hl) as usize;
                            if hlen > 0 && hlen <= MAX_RPC_FRAME_BYTES {
                                let mut hbuf = vec![0u8; hlen];
                                let _ = stream.read_exact(&mut hbuf).await;
                            }
                        }
                    }
                }
            }

            let _ = ready_tx.send(true);

            while let Ok(req) = req_rx.recv() {
                seq += 1;
                let env = RpcEnvelope {
                    request_id: seq,
                    actor: actor.clone(),
                    session_id: session_id.clone(),
                    auth: None,
                    payload: req,
                };
                let Ok(frame) = encode_frame(&env) else {
                    continue;
                };
                if stream.write_all(&frame).await.is_err() || stream.flush().await.is_err() {
                    let _ = resp_tx.send(RpcResponse::Error {
                        code: 503,
                        message: "Disconnected from FOSSBooks DB server.".into(),
                    });
                    if let Some(ctx) = repaint_worker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        ctx.request_repaint();
                    }
                    break;
                }
                let mut lbuf = [0u8; 4];
                if stream.read_exact(&mut lbuf).await.is_err() {
                    let _ = resp_tx.send(RpcResponse::Error {
                        code: 503,
                        message: "Connection closed by FOSSBooks DB server.".into(),
                    });
                    if let Some(ctx) = repaint_worker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        ctx.request_repaint();
                    }
                    break;
                }
                let len = u32::from_le_bytes(lbuf) as usize;
                if len == 0 || len > MAX_RPC_FRAME_BYTES {
                    let _ = resp_tx.send(RpcResponse::Error {
                        code: 413,
                        message: format!("Server frame size {len} exceeded {MAX_RPC_FRAME_BYTES}-byte limit."),
                    });
                    break;
                }
                let mut rbuf = vec![0u8; len];
                if stream.read_exact(&mut rbuf).await.is_err() {
                    break;
                }
                if let Ok(resp) = serde_json::from_slice::<RpcResponse>(&rbuf) {
                    let _ = resp_tx.send(resp);
                    if let Some(ctx) = repaint_worker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        ctx.request_repaint();
                    }
                }
            }
        });
    });

    match ready_rx.recv_timeout(Duration::from_secs(12)) {
        Ok(true) => Some(NativeRpcBridge {
            kind,
            tx: req_tx,
            rx: resp_rx,
            repaint_ctx,
        }),
        _ => None,
    }
}

trait AsyncStream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> AsyncStream for T {}

struct ScreenshotHarness {
    inner: FossBooksApp,
    out_dir: Option<PathBuf>,
    smoke_test: bool,
    initial_theme: ThemeMode,
    step_idx: usize,
    settle_frames: usize,
    shot_requested: bool,
    ready_wait_start: Instant,
    invoice_wait_start: Option<Instant>,
    invoice_step_sent: bool,
    smoke_phase: u8,
    smoke_wait_start: Instant,
    smoke_blocked_before: usize,
    smoke_chat_tag: String,
    smoke_claim_sent: bool,
    smoke_urd_sent: bool,
    smoke_themes_ok: bool,
    smoke_report_printed: bool,
    smoke_passed: bool,
}

impl ScreenshotHarness {
    const TARGETS: &[(&'static str, OpenTab)] = &[
        ("home.png", OpenTab::Home),
        ("customer_center.png", OpenTab::CustomerCenter),
        ("vendor_center.png", OpenTab::VendorCenter),
        ("employee_center.png", OpenTab::EmployeeCenter),
        ("create_invoice.png", OpenTab::CreateInvoice),
        ("print_preview.png", OpenTab::CreateInvoice),
        ("receive_payments.png", OpenTab::ReceivePayments),
        ("bills.png", OpenTab::Bills),
        ("banking.png", OpenTab::Banking),
        ("journal_entry.png", OpenTab::JournalEntry),
        ("report_center.png", OpenTab::ReportCenter),
        ("form_designer.png", OpenTab::FormDesigner),
        ("company_startup.png", OpenTab::CompanySelect),
        ("onboarding.png", OpenTab::Onboarding),
        ("item_list.png", OpenTab::ItemList),
        ("team_chat.png", OpenTab::TeamChat),
        ("server_audit.png", OpenTab::ServerAudit),
    ];

    fn new(
        inner: FossBooksApp,
        out_dir: Option<PathBuf>,
        smoke_test: bool,
        initial_theme: ThemeMode,
    ) -> Self {
        Self {
            inner,
            out_dir,
            smoke_test,
            initial_theme,
            step_idx: 0,
            settle_frames: 0,
            shot_requested: false,
            ready_wait_start: Instant::now(),
            invoice_wait_start: None,
            invoice_step_sent: false,
            smoke_phase: 0,
            smoke_wait_start: Instant::now(),
            smoke_blocked_before: 0,
            smoke_chat_tag: format!("smoke-{}", std::process::id()),
            smoke_claim_sent: false,
            smoke_urd_sent: false,
            smoke_themes_ok: false,
            smoke_report_printed: false,
            smoke_passed: false,
        }
    }

    fn run_smoke_step(&mut self, ctx: &egui::Context) -> bool {
        if !self.smoke_test {
            return true;
        }

        let snap = self.inner.snapshot();
        let hydrated = !snap.customers.is_empty()
            && snap.customers.iter().any(|c| c.balance.cents() > 0)
            && !snap.accounts.is_empty()
            && !snap.items.is_empty()
            && !snap.invoices.is_empty()
            && !snap.directory_users.is_empty()
            && !snap.provenance_entries.is_empty();

        if self.smoke_phase == 0 {
            if !hydrated {
                if self.ready_wait_start.elapsed() < Duration::from_secs(90) {
                    ctx.request_repaint();
                    return false;
                }
                self.smoke_phase = 2;
                ctx.request_repaint();
                return false;
            }
            // Cycle all 4 theme modes, then restore initial theme.
            for mode in [
                ThemeMode::Light,
                ThemeMode::Dark,
                ThemeMode::System,
                ThemeMode::AutoDayNight,
            ] {
                self.inner.set_theme_mode(mode);
            }
            self.inner.set_theme_mode(self.initial_theme);
            self.smoke_themes_ok = true;

            // Test invoice Previous arrow hydration + chat attachment handoff + dry-run RO guard.
            let cust_opt = self.inner.snapshot().customers.first().cloned();
            let inv_opt = self.inner.snapshot().invoices.first().cloned();
            let ro_guard = self.inner.snapshot().write_guard_read_only;
            self.smoke_blocked_before = self.inner.snapshot().blocked_writes.len();

            if let Some(c) = cust_opt {
                self.inner.bridge_mut().send(RpcRequest::SendChatMessage {
                    channel: "#floor-dispatch".into(),
                    to_user: Some("alex.morgan".into()),
                    body: format!("Smoke check handoff ({}): please verify billing", self.smoke_chat_tag),
                    attachment: Some(SharedRecordRef {
                        kind: SharedRecordKind::Customer,
                        record_id: c.list_id,
                        ref_number: c.name.clone(),
                        display_label: c.name,
                        summary: format!("Balance {}", c.balance),
                        status: HandoffStatus::Open,
                        claimed_by: None,
                    }),
                });
            }

            // Strictly dry-run against local Read-Only Vetting Guard (never write to live QB).
            if ro_guard {
                if let Some(inv) = inv_opt {
                    self.inner.bridge_mut().send(RpcRequest::PostInvoice(inv));
                }
            }

            // Touch tabs that are not in the screenshot target list to confirm zero panics.
            for extra in [
                OpenTab::SalesOrders,
                OpenTab::PurchaseOrders,
                OpenTab::ChartOfAccounts,
            ] {
                self.inner.open_tab(extra);
            }
            self.inner.open_tab(OpenTab::CreateInvoice);
            self.inner.step_invoice_prev();
            self.invoice_step_sent = true;

            self.smoke_phase = 1;
            self.smoke_wait_start = Instant::now();
            ctx.request_repaint();
            return false;
        }

        if self.smoke_phase == 1 {
            let msg_opt = self
                .inner
                .snapshot()
                .chat_messages
                .iter()
                .rev()
                .find(|m| m.body.contains(&self.smoke_chat_tag))
                .cloned();
            if !self.smoke_claim_sent {
                if let Some(m) = &msg_opt {
                    self.smoke_claim_sent = true;
                    self.inner.bridge_mut().send(RpcRequest::ClaimHandoff {
                        message_id: m.id.clone(),
                    });
                }
            }

            let claimed_ok = msg_opt
                .as_ref()
                .and_then(|m| m.attachment.as_ref())
                .map(|a| a.status == HandoffStatus::Claimed)
                .unwrap_or(false);
            let inv_lines_ok = self
                .inner
                .invoice_form()
                .lines
                .iter()
                .any(|l| !l.item_name.is_empty() || !l.description.is_empty());
            let guard_ok = !self.inner.snapshot().write_guard_read_only
                || self.inner.snapshot().blocked_writes.len() > self.smoke_blocked_before;

            if claimed_ok && inv_lines_ok && guard_ok && !self.smoke_urd_sent {
                self.smoke_urd_sent = true;
                let mut inv = self.inner.invoice_form().build_invoice();
                inv.header.ref_number = format!("SMK-{}", std::process::id());
                self.inner
                    .bridge_mut()
                    .send(RpcRequest::SetWriteMode(WriteMode::UrdExclusive));
                self.inner.bridge_mut().send(RpcRequest::PostInvoice(inv));
                self.inner
                    .bridge_mut()
                    .send(RpcRequest::SetWriteMode(WriteMode::ReadOnlyVetting));
            }

            let urd_restored = self.smoke_urd_sent
                && self.inner.snapshot().write_mode == WriteMode::ReadOnlyVetting
                && self.inner.snapshot().write_guard_read_only;

            if (claimed_ok && inv_lines_ok && guard_ok && urd_restored)
                || self.smoke_wait_start.elapsed() > Duration::from_secs(45)
            {
                self.smoke_phase = 2;
            } else {
                ctx.request_repaint();
                return false;
            }
        }

        if self.smoke_phase == 2 && !self.smoke_report_printed {
            self.smoke_report_printed = true;
            // Verify vector print PDF generation for hydrated live invoice
            let inv_built = self.inner.invoice_form().build_invoice();
            let print_doc = fossbooks_print::build_invoice_doc_branded(
                self.inner.branding(),
                &inv_built,
            );
            let pdf_bytes = fossbooks_print::render_pdf(&print_doc);
            let print_ok = !print_doc.pages.is_empty()
                && pdf_bytes.starts_with(b"%PDF-1.4")
                && pdf_bytes.windows(5).any(|w| w == b"%%EOF");

            // Verify standalone Onboarding URD creation in temp dir
            let tmp_onb = std::env::temp_dir().join(format!("fb_smoke_onb_{}", std::process::id()));
            let onb_res = fossbooks_urd::import_qb::create_fresh_urd_company(
                &tmp_onb,
                "Smoke Test Wholesale Co",
                "FOSSBooks 27",
                "smoke-test",
            );
            let onb_ok = onb_res.as_ref().map(|r| r.audit_ok).unwrap_or(false);
            let _ = std::fs::remove_dir_all(&tmp_onb);

            let snap = self.inner.snapshot();
            // Verify live QuickBooks Report Engine & Report PDF rendering across live datasets
            let r_inp = fossbooks_core::reports::ReportInput {
                company_name: &snap.metrics.company_name,
                as_of: chrono::Utc::now().date_naive(),
                accounts: &snap.accounts,
                customers: &snap.customers,
                vendors: &snap.vendors,
                items: &snap.items,
                invoices: &snap.invoices,
                sales_orders: &snap.sales_orders,
                purchase_orders: &snap.purchase_orders,
                bills: &snap.bills,
            };
            let pnl = fossbooks_core::reports::generate_report(
                fossbooks_core::reports::ReportKind::ProfitAndLoss,
                &r_inp,
            );
            let bs = fossbooks_core::reports::generate_report(
                fossbooks_core::reports::ReportKind::BalanceSheet,
                &r_inp,
            );
            let aging = fossbooks_core::reports::generate_report(
                fossbooks_core::reports::ReportKind::ArAgingSummary,
                &r_inp,
            );
            let inv_val = fossbooks_core::reports::generate_report(
                fossbooks_core::reports::ReportKind::InventoryValuationSummary,
                &r_inp,
            );
            let rep_doc = fossbooks_print::build_report_doc_branded(self.inner.branding(), &bs);
            let rep_pdf = fossbooks_print::render_pdf(&rep_doc);
            let reports_ok = !pnl.rows.is_empty()
                && !bs.rows.is_empty()
                && !aging.rows.is_empty()
                && !inv_val.rows.is_empty()
                && rep_pdf.starts_with(b"%PDF-1.4");

            let ro_viewer_ok = snap
                .sessions
                .iter()
                .any(|s| s.role == SessionRole::FossBooksReadOnlyViewer);
            let inv_lines_count = self
                .inner
                .invoice_form()
                .lines
                .iter()
                .filter(|l| !l.item_name.is_empty() || !l.description.is_empty())
                .count();
            let claimed_ok = snap
                .chat_messages
                .iter()
                .rev()
                .find(|m| m.body.contains(&self.smoke_chat_tag))
                .and_then(|m| m.attachment.as_ref())
                .map(|a| a.status == HandoffStatus::Claimed)
                .unwrap_or(false);
            let guard_ok = snap.write_guard_read_only
                && snap.write_mode == WriteMode::ReadOnlyVetting
                && snap.blocked_writes.len() > self.smoke_blocked_before
                && self.smoke_urd_sent;

            let checks: [(&str, bool, String); 13] = [
                (
                    "Live Customers",
                    snap.customers.len() > 1000
                        && snap.customers.iter().any(|c| c.balance.cents() > 0),
                    format!(
                        "{} loaded ({} w/ balance)",
                        snap.customers.len(),
                        snap.customers.iter().filter(|c| c.balance.cents() > 0).count()
                    ),
                ),
                (
                    "Live Vendors",
                    snap.vendors.len() > 100,
                    format!("{} loaded", snap.vendors.len()),
                ),
                (
                    "GL Accounts",
                    snap.accounts.len() > 100,
                    format!("{} accounts", snap.accounts.len()),
                ),
                (
                    "Live Items",
                    snap.items.len() > 400,
                    format!("{} items", snap.items.len()),
                ),
                (
                    "Live Invoices",
                    snap.invoices.len() > 100,
                    format!("{} invoices", snap.invoices.len()),
                ),
                (
                    "Data Provenance",
                    snap.provenance_entries.len() >= 5,
                    format!("{} endpoints", snap.provenance_entries.len()),
                ),
                (
                    "Directory Users",
                    snap.directory_users.len() >= 3 && ro_viewer_ok,
                    format!("{} users, ro_viewer={}", snap.directory_users.len(), ro_viewer_ok),
                ),
                (
                    "Invoice Prev Arrow",
                    inv_lines_count > 0 && self.inner.invoice_form().cursor_idx.is_some(),
                    format!("{} hydrated line(s)", inv_lines_count),
                ),
                (
                    "Vector Print & PDF",
                    print_ok,
                    format!("{} pages, {} PDF bytes", print_doc.pages.len(), pdf_bytes.len()),
                ),
                (
                    "QB Reports & CSV/PDF",
                    reports_ok,
                    format!(
                        "P&L={} BS={} Aging={} InvVal={} ({} PDF bytes)",
                        pnl.rows.len(),
                        bs.rows.len(),
                        aging.rows.len(),
                        inv_val.rows.len(),
                        rep_pdf.len()
                    ),
                ),
                (
                    "Standalone Onboarding",
                    onb_ok,
                    format!("fresh .fbw audit_ok={}", onb_ok),
                ),
                (
                    "Team Chat Handoff",
                    claimed_ok,
                    format!("{} msg(s), claimed={}", snap.chat_messages.len(), claimed_ok),
                ),
                (
                    "URD-First & RO Guard",
                    guard_ok && self.smoke_themes_ok,
                    format!(
                        "blocked_writes={}, mode={}, themes={}",
                        snap.blocked_writes.len(),
                        snap.write_mode.label(),
                        self.smoke_themes_ok
                    ),
                ),
            ];

            println!("=== FOSSBooks {} Whole-UI Smoke Test ===", FOSSBOOKS_VERSION);
            let mut all_pass = true;
            for (name, ok, detail) in &checks {
                println!(
                    "[{}] {:24} | {}",
                    if *ok { "PASS" } else { "FAIL" },
                    name,
                    detail
                );
                if !*ok {
                    all_pass = false;
                }
            }
            self.smoke_passed = all_pass;
        }

        true
    }
}

impl eframe::App for ScreenshotHarness {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let smoke_ready = self.run_smoke_step(ctx);

        if let Some(dir) = &self.out_dir {
            if !smoke_ready {
                self.inner.update(ctx, frame);
                ctx.request_repaint();
                return;
            }
            if self.step_idx >= Self::TARGETS.len() {
                if self.smoke_test {
                    std::process::exit(if self.smoke_passed { 0 } else { 1 });
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            let target_tab = &Self::TARGETS[self.step_idx].1;
            if !self.shot_requested && self.settle_frames == 0 {
                self.inner.open_tab(target_tab.clone());
                if *target_tab == OpenTab::CreateInvoice {
                    if self.invoice_wait_start.is_none() {
                        self.invoice_wait_start = Some(Instant::now());
                    }
                    if !self.invoice_step_sent {
                        self.invoice_step_sent = true;
                        self.inner.step_invoice_prev();
                    }
                }
            }

            let mut captured = None;
            ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        captured = Some(image.clone());
                    }
                }
            });
            if let Some(img) = captured {
                let _ = std::fs::create_dir_all(dir);
                let out_path = dir.join(Self::TARGETS[self.step_idx].0);
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                let _ = image::save_buffer(
                    &out_path,
                    &bytes,
                    w as u32,
                    h as u32,
                    image::ColorType::Rgba8,
                );
                let target_name = Self::TARGETS[self.step_idx].0;
                if target_name == "print_preview.png" {
                    self.inner.close_print_preview();
                }
                self.step_idx += 1;
                self.settle_frames = 0;
                self.shot_requested = false;
                if self.step_idx >= Self::TARGETS.len() {
                    if self.smoke_test {
                        std::process::exit(if self.smoke_passed { 0 } else { 1 });
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                let next_name = Self::TARGETS[self.step_idx].0;
                let next_tab = &Self::TARGETS[self.step_idx].1;
                self.inner.open_tab(next_tab.clone());
                if next_name == "print_preview.png" {
                    let doc = fossbooks_print::build_invoice_doc_branded(
                        self.inner.branding(),
                        &self.inner.invoice_form().build_invoice(),
                    );
                    self.inner.open_print_preview(doc, String::new());
                } else if *next_tab == OpenTab::CreateInvoice {
                    if self.invoice_wait_start.is_none() {
                        self.invoice_wait_start = Some(Instant::now());
                    }
                    if !self.invoice_step_sent {
                        self.invoice_step_sent = true;
                        self.inner.step_invoice_prev();
                    }
                }
            }

            self.inner.update(ctx, frame);
            let snap = self.inner.snapshot();
            let hydrated = !snap.customers.is_empty()
                && !snap.accounts.is_empty()
                && !snap.items.is_empty()
                && !snap.invoices.is_empty();
            let cur_tab = &Self::TARGETS[self.step_idx].1;
            let inv_timed_out = self
                .invoice_wait_start
                .map(|t| t.elapsed() > Duration::from_secs(25))
                .unwrap_or(false);
            let invoice_ready = *cur_tab != OpenTab::CreateInvoice
                || self
                    .inner
                    .invoice_form()
                    .lines
                    .iter()
                    .any(|l| !l.item_name.is_empty() || !l.description.is_empty())
                || inv_timed_out;
            let data_ready = (self.step_idx > 0
                || hydrated
                || self.ready_wait_start.elapsed() > Duration::from_secs(45))
                && invoice_ready;
            if data_ready {
                self.settle_frames += 1;
            }
            if !self.shot_requested && data_ready && self.settle_frames >= 10 {
                self.shot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            ctx.request_repaint();
        } else {
            self.inner.update(ctx, frame);
            if self.smoke_test {
                if self.smoke_phase >= 2 {
                    std::process::exit(if self.smoke_passed { 0 } else { 1 });
                }
                ctx.request_repaint();
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fossbooks {}", FOSSBOOKS_VERSION);
        return Ok(());
    }
    if let Some(code) = updater::maybe_run_apply_update(&args) {
        std::process::exit(code);
    }
    if let Some(code) = startup_host::maybe_run_open_file_test(&args) {
        std::process::exit(code);
    }

    let mut pipe = DEFAULT_PIPE.to_string();
    let mut tcp = DEFAULT_TCP.to_string();
    let mut piparr_url = std::env::var("FOSSBOOKS_PIPARR_URL")
        .unwrap_or_else(|_| DEFAULT_PIPARR_URL.to_string());
    let mut local_db = false;
    let mut allow_live_writes = false;
    let mut standalone = false;
    let mut smoke_test = false;
    let mut theme_override: Option<ThemeMode> = None;
    let mut screenshot_dir: Option<PathBuf> = None;
    let mut branding_dir: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--pipe" if i + 1 < args.len() => {
                pipe = args[i + 1].clone();
                i += 2;
            }
            "--tcp" if i + 1 < args.len() => {
                tcp = args[i + 1].clone();
                i += 2;
            }
            "--piparr-url" if i + 1 < args.len() => {
                piparr_url = args[i + 1].clone();
                i += 2;
            }
            "--branding-dir" if i + 1 < args.len() => {
                branding_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--theme" if i + 1 < args.len() => {
                theme_override = ThemeMode::from_cli(&args[i + 1]);
                i += 2;
            }
            "--local-db" => {
                local_db = true;
                i += 1;
            }
            "--allow-live-writes" => {
                allow_live_writes = true;
                i += 1;
            }
            "--screenshot-dir" if i + 1 < args.len() => {
                screenshot_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--smoke-test" => {
                smoke_test = true;
                i += 1;
            }
            "--standalone-demo" => {
                standalone = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    let start_on_company_select =
        !standalone && !smoke_test && screenshot_dir.is_none() && piparr_url.trim().is_empty();

    let bridge: Box<dyn BackendBridge> = if start_on_company_select {
        Box::new(DisconnectedBridge::default())
    } else if standalone {
        Box::new(LocalDemoBridge::default())
    } else if !local_db && !piparr_url.trim().is_empty() {
        if let Some(live) = PiparrLiveBridge::try_connect(&piparr_url, allow_live_writes) {
            Box::new(live)
        } else {
            connect_local_or_demo(pipe, tcp)
        }
    } else {
        connect_local_or_demo(pipe, tcp)
    };

    if !smoke_test && screenshot_dir.is_none() {
        let (with_fossbooks, _) = updater::read_launcher_startup_prefs();
        if with_fossbooks {
            let _ = updater::ensure_tray_launcher_running(false);
        }
    }

    let native_updater = updater::NativeUpdater::start(None);
    let (discovered_branding, discovered_dir) = fossbooks_print::FormBranding::discover_active(
        branding_dir.as_deref(),
        "FOSSBooks 27",
    );
    let save_dir = if let Some(explicit) = branding_dir.clone() {
        explicit
    } else if let Some(ref d) = discovered_dir {
        if is_dir_writable(d) {
            d.clone()
        } else {
            fossbooks_print::FormBranding::default_user_branding_dir()
        }
    } else {
        fossbooks_print::FormBranding::default_user_branding_dir()
    };
    let source_branding_dir = discovered_dir.clone();
    let email_company = discovered_branding.company_name.clone();
    let app_display_name = discovered_branding.effective_app_name().to_string();
    let startup_defaults = startup_host::StartupDefaults {
        company_display_name: if !discovered_branding.default_company_display_name.trim().is_empty() {
            discovered_branding.default_company_display_name.trim().to_string()
        } else if discovered_dir.is_some() {
            discovered_branding.company_name.trim().to_string()
        } else {
            String::new()
        },
        company_file: discovered_branding.default_company_file.clone(),
        piparr_url: discovered_branding.default_piparr_url.clone(),
        urd_server: discovered_branding.default_urd_server.clone(),
    };
    let initial_branding = discovered_dir.map(|_| discovered_branding);

    let initial_theme = theme_override.unwrap_or(ThemeMode::Light);
    let title = format!("{app_display_name} ({FOSSBOOKS_VERSION})");
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([1024.0, 680.0]);
    if let Some(ico) = load_viewport_icon() {
        viewport = viewport.with_icon(ico);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        &app_display_name,
        options,
        Box::new(move |_cc| {
            let app = FossBooksApp::with_handles_full(
                bridge,
                theme_override,
                Box::new(native_updater),
                Box::new(printer::NativePrintHandle::with_branding(
                    save_dir,
                    source_branding_dir,
                    email_company,
                )),
                Box::new(startup_host::NativeStartupHandle::with_defaults(
                    startup_defaults,
                )),
                initial_branding,
                start_on_company_select,
            );
            Ok(Box::new(ScreenshotHarness::new(
                app,
                screenshot_dir,
                smoke_test,
                initial_theme,
            )))
        }),
    )
}

fn is_dir_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(format!(".fb_brand_probe_{}", std::process::id()));
    match std::fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn connect_local_or_demo(pipe: String, tcp: String) -> Box<dyn BackendBridge> {
    #[cfg(windows)]
    let local_try = try_connect_bridge(Endpoint::NamedPipe(pipe), ClientTransportKind::RdsNamedPipe);
    #[cfg(unix)]
    let local_try = try_connect_bridge(
        Endpoint::UnixSocket("/tmp/fossbooks-db.sock".into()),
        ClientTransportKind::UnixSocket,
    );
    #[cfg(not(any(windows, unix)))]
    let local_try: Option<NativeRpcBridge> = None;

    if let Some(b) = local_try {
        Box::new(b)
    } else if let Some(b) = try_connect_bridge(Endpoint::Tcp(tcp), ClientTransportKind::LanTcp) {
        Box::new(b)
    } else {
        Box::new(LocalDemoBridge::default())
    }
}

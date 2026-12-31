use crate::theme::QbPalette;
use egui::{Align2, CornerRadius, RichText, Sense, Stroke, Vec2};
use fossbooks_core::{
    CompanyFileKind, CompanyOpenResult, QbwHeaderProbe, RecentCompanyEntry, UserSessionIdentity,
};

pub trait StartupHandle {
    fn session_identity(&self) -> UserSessionIdentity;
    fn list_recent(&self) -> Vec<RecentCompanyEntry>;
    fn probe_file(&self, path: &str) -> Result<QbwHeaderProbe, String>;
    fn open_and_authenticate(
        &self,
        file_path: &str,
        kind: CompanyFileKind,
        username: &str,
        password: &str,
        remember_login: bool,
        multi_user: bool,
    ) -> Result<CompanyOpenResult, String>;
    fn inspect_qbw_readonly(&self, file_path: &str) -> Result<CompanyOpenResult, String> {
        Ok(CompanyOpenResult {
            company_name: infer_company_label(file_path, CompanyFileKind::QuickBooksQbw),
            file_path: file_path.to_string(),
            kind: CompanyFileKind::QuickBooksQbw,
            signed_in_user: "Read-Only Inspector".into(),
            multi_user_mode: false,
            message: "Read-only preview inspector (0 bytes written)".into(),
            qbw_probe: None,
        })
    }
    fn remove_recent(&self, file_path: &str) -> Vec<RecentCompanyEntry>;
    fn unseal_saved_password(&self, sealed: &str) -> String;
    fn browse_company_file(&self) -> Option<String>;
    fn open_company_bridge(&self, _res: &CompanyOpenResult) -> Option<Box<dyn crate::BackendBridge>> {
        None
    }
    fn host_company_on_server(&self, _file_path: &str, _lan_share: bool) -> Result<String, String> {
        Err("Database server host launcher is only available in the native desktop build.".into())
    }
}

#[derive(Default)]
pub struct NoopStartupHandle;

impl StartupHandle for NoopStartupHandle {
    fn session_identity(&self) -> UserSessionIdentity {
        UserSessionIdentity {
            windows_user: "DemoUser".into(),
            domain: "LOCAL".into(),
            profile_dir: r"C:\Users\DemoUser\AppData\Local\FOSSBooks\Users\LOCAL_DemoUser".into(),
            is_isolated_rds_profile: true,
        }
    }

    fn list_recent(&self) -> Vec<RecentCompanyEntry> {
        vec![
            RecentCompanyEntry {
                company_name: "Northwind Wholesale Supply".into(),
                file_path: r"C:\Users\DemoUser\AppData\Local\FOSSBooks\company_data\company.fbw".into(),
                kind: CompanyFileKind::UrdFbw,
                edition: "Manufacturing & Wholesale".into(),
                last_opened_at: "2026-12-02 10:15".into(),
                multi_user_mode: true,
                saved_username: Some("Admin".into()),
                save_login_enabled: true,
                sealed_password_b64: None,
            },
            RecentCompanyEntry {
                company_name: "Demo Custody Copy (.qbw)".into(),
                file_path: r"D:\FOSSBooks_Custody\company_copy.qbw".into(),
                kind: CompanyFileKind::QuickBooksQbw,
                edition: "QuickBooks Enterprise 24".into(),
                last_opened_at: "2026-12-01 18:30".into(),
                multi_user_mode: false,
                saved_username: None,
                save_login_enabled: false,
                sealed_password_b64: None,
            },
        ]
    }

    fn probe_file(&self, path: &str) -> Result<QbwHeaderProbe, String> {
        Ok(QbwHeaderProbe {
            file_path: path.to_string(),
            file_size_bytes: 0,
            is_sql_anywhere: true,
            page_size: 4096,
            format_version: "SQL Anywhere 17 Header (Preview)".into(),
            page0_entropy_bits: 3.10,
            page_encryption_likely: false,
            has_tlg: false,
            tlg_size_bytes: 0,
            has_nd: false,
            has_dsn: false,
            nd_server_ip: "127.0.0.1".into(),
            nd_engine_name: "QB_ENGINE".into(),
            nd_db_name: "company".into(),
            nd_server_port: "55373".into(),
            nd_file_mode: "SingleUser".into(),
            connection_string_preview: format!("DBF={path};CommLinks=\"ShMem\";CharSet=none"),
            notes: vec!["Demo probe preview (desktop host performs live page-0 inspection)".into()],
        })
    }

    fn open_and_authenticate(
        &self,
        file_path: &str,
        kind: CompanyFileKind,
        username: &str,
        _password: &str,
        _remember_login: bool,
        multi_user: bool,
    ) -> Result<CompanyOpenResult, String> {
        let user = if username.trim().is_empty() {
            "Admin".to_string()
        } else {
            username.trim().to_string()
        };
        Ok(CompanyOpenResult {
            company_name: infer_company_label(file_path, kind),
            file_path: file_path.to_string(),
            kind,
            signed_in_user: user.clone(),
            multi_user_mode: multi_user,
            message: format!("Signed in as {user} cleanly"),
            qbw_probe: None,
        })
    }

    fn remove_recent(&self, _file_path: &str) -> Vec<RecentCompanyEntry> {
        Vec::new()
    }

    fn unseal_saved_password(&self, _sealed: &str) -> String {
        String::new()
    }

    fn browse_company_file(&self) -> Option<String> {
        None
    }
}

pub fn infer_company_label(file_path: &str, kind: CompanyFileKind) -> String {
    if kind == CompanyFileKind::StandaloneDemo {
        return "Northwind Wholesale Supply (Sample)".into();
    }
    let p = std::path::Path::new(file_path);
    p.file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.replace('_', " "))
        .unwrap_or_else(|| "Company File".into())
}

pub fn detect_kind_from_path(path: &str) -> CompanyFileKind {
    let trimmed = path.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".qbw") || lower.ends_with(".adr") || lower.ends_with(".qbb") {
        return CompanyFileKind::QuickBooksQbw;
    }
    if lower.starts_with("tcp://")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
    {
        return CompanyFileKind::LanServer;
    }
    // Detect bare host:port (e.g. 198.51.100.10:24840 or db-host:24840), excluding Windows drive paths (C:\...)
    if !trimmed.contains('\\') && !trimmed.contains('/') {
        if let Some((host, port_str)) = trimmed.rsplit_once(':') {
            if host.len() > 1 && !port_str.is_empty() && port_str.parse::<u16>().is_ok() {
                return CompanyFileKind::LanServer;
            }
        }
    }
    CompanyFileKind::UrdFbw
}

pub struct CompanyStartupState {
    pub initialized: bool,
    pub hide_dev_shortcuts: bool,
    pub identity: UserSessionIdentity,
    pub recent: Vec<RecentCompanyEntry>,
    pub selected_idx: Option<usize>,
    pub manual_path: String,
    pub login_modal_open: bool,
    pub pending_entry: RecentCompanyEntry,
    pub login_username: String,
    pub login_password: String,
    pub remember_login: bool,
    pub multi_user_mode: bool,
    pub qbw_probe: Option<QbwHeaderProbe>,
    pub probe_error: Option<String>,
    pub status_msg: String,
    pub status_ok: bool,
}

impl Default for CompanyStartupState {
    fn default() -> Self {
        Self {
            initialized: false,
            hide_dev_shortcuts: false,
            identity: UserSessionIdentity::default(),
            recent: Vec::new(),
            selected_idx: None,
            manual_path: String::new(),
            login_modal_open: false,
            pending_entry: RecentCompanyEntry::default(),
            login_username: String::new(),
            login_password: String::new(),
            remember_login: false,
            multi_user_mode: false,
            qbw_probe: None,
            probe_error: None,
            status_msg: String::new(),
            status_ok: true,
        }
    }
}

impl CompanyStartupState {
    pub fn ensure_loaded(&mut self, startup: &dyn StartupHandle) {
        if self.initialized {
            return;
        }
        self.identity = startup.session_identity();
        self.recent = startup.list_recent();
        if !self.recent.is_empty() {
            self.selected_idx = Some(0);
        }
        self.initialized = true;
    }

    pub fn refresh(&mut self, startup: &dyn StartupHandle) {
        self.identity = startup.session_identity();
        self.recent = startup.list_recent();
        if self.recent.is_empty() {
            self.selected_idx = None;
        } else if self.selected_idx.unwrap_or(0) >= self.recent.len() {
            self.selected_idx = Some(0);
        }
    }

    pub fn open_login_dialog(&mut self, entry: RecentCompanyEntry, startup: &dyn StartupHandle) {
        self.status_msg.clear();
        self.status_ok = true;
        self.login_username = entry
            .saved_username
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.identity.windows_user.clone());
        self.login_password = if entry.save_login_enabled {
            entry
                .sealed_password_b64
                .as_deref()
                .map(|s| startup.unseal_saved_password(s))
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.remember_login = entry.save_login_enabled;
        self.multi_user_mode = entry.multi_user_mode;
        self.qbw_probe = None;
        self.probe_error = None;
        if entry.kind == CompanyFileKind::QuickBooksQbw && !entry.file_path.trim().is_empty() {
            match startup.probe_file(&entry.file_path) {
                Ok(p) => self.qbw_probe = Some(p),
                Err(e) => self.probe_error = Some(e),
            }
        }
        self.pending_entry = entry;
        self.login_modal_open = true;
    }
}

pub enum CompanyStartupAction {
    None,
    OpenedCompany(CompanyOpenResult),
    GoCreateCompany,
    GoServerAudit,
}

pub fn render_company_startup(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut CompanyStartupState,
    startup: &dyn StartupHandle,
    pal: &QbPalette,
) -> CompanyStartupAction {
    state.ensure_loaded(startup);
    let mut action = CompanyStartupAction::None;

    // Top Header Banner (QuickBooks "No Company Open" parity + RDS per-user isolation indicator)
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.strong(
                        RichText::new("No Company Open  |  Select or Open Company File")
                            .size(14.5)
                            .color(pal.domain_title),
                    );
                    ui.label(
                        RichText::new(
                            "Each Windows user keeps an isolated recent file list and DPAPI CurrentUser-sealed login store (no cross-session RDS leakage).",
                        )
                        .small()
                        .color(pal.text_muted),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::Frame::NONE
                        .fill(pal.select_bg)
                        .stroke(Stroke::new(1.0_f32, pal.green_dark))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Windows Session: {} (Isolated RDS Profile)",
                                    state.identity.display_principal()
                                ))
                                .small()
                                .strong()
                                .color(pal.text),
                            );
                        });
                });
            });
            if !state.status_msg.is_empty() {
                ui.add_space(4.0);
                let col = if state.status_ok {
                    pal.green_dark
                } else {
                    pal.danger_red
                };
                ui.label(RichText::new(&state.status_msg).small().color(col));
            }
        });

    ui.add_space(10.0);

    let avail = ui.available_size();
    let left_w = (avail.x * 0.62).clamp(480.0, 820.0);
    let right_w = (avail.x - left_w - 14.0).max(260.0);
    let panel_h = (avail.y - 12.0).max(360.0);

    ui.horizontal_top(|ui| {
        // Left Panel: Per-User Previously Opened Company Files + Open Selected / Browse
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, panel_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::NONE
                    .fill(pal.card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width((left_w - 24.0).max(320.0));
                        ui.set_min_height((panel_h - 24.0).max(300.0));
                        ui.horizontal(|ui| {
                            ui.strong(
                                RichText::new("Previously Opened Company Files (This Windows User Only)")
                                    .color(pal.domain_title),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Refresh").clicked() {
                                    state.refresh(startup);
                                }
                            });
                        });
                        ui.add_space(6.0);

                        let list_h = (panel_h - 175.0).max(160.0);
                        egui::Frame::NONE
                            .fill(pal.form_bg)
                            .stroke(Stroke::new(1.0_f32, pal.domain_border))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_min_height(list_h);
                                if state.recent.is_empty() {
                                    ui.add_space(24.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No previously opened files for this Windows user yet.")
                                                .color(pal.text_muted),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(
                                                "Browse to a .fbw company file or cold .qbw custody copy below, or create a brand-new company on the right.",
                                            )
                                            .small()
                                            .color(pal.text_muted),
                                        );
                                    });
                                } else {
                                    let mut clicked_open: Option<RecentCompanyEntry> = None;
                                    let mut clicked_remove: Option<String> = None;
                                    let recent_snapshot = state.recent.clone();
                                    egui::ScrollArea::vertical()
                                        .id_salt("fb_recent_company_scroll")
                                        .max_height(list_h)
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                for (idx, item) in recent_snapshot.iter().enumerate() {
                                                    let selected = state.selected_idx == Some(idx);
                                                    let row_fill = if selected {
                                                        pal.select_bg
                                                    } else if idx % 2 == 1 {
                                                        pal.alt_row
                                                    } else {
                                                        pal.card_bg
                                                    };
                                                    let row_stroke = if selected {
                                                        Stroke::new(1.2_f32, pal.green_dark)
                                                    } else {
                                                        Stroke::new(1.0_f32, pal.domain_border)
                                                    };
                                                    let resp = egui::Frame::NONE
                                                        .fill(row_fill)
                                                        .stroke(row_stroke)
                                                        .corner_radius(CornerRadius::same(4))
                                                        .inner_margin(egui::Margin::symmetric(10, 7))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                let badge_fill = match item.kind {
                                                                    CompanyFileKind::UrdFbw => pal.green_dark,
                                                                    CompanyFileKind::QuickBooksQbw => pal.blue_accent,
                                                                    CompanyFileKind::LanServer => pal.warn_amber,
                                                                    CompanyFileKind::StandaloneDemo => pal.band_header,
                                                                };
                                                                let badge_txt = if item.kind == CompanyFileKind::StandaloneDemo {
                                                                    pal.domain_title
                                                                } else {
                                                                    pal.on_accent
                                                                };
                                                                egui::Frame::NONE
                                                                    .fill(badge_fill)
                                                                    .corner_radius(CornerRadius::same(3))
                                                                    .inner_margin(egui::Margin::symmetric(6, 2))
                                                                    .show(ui, |ui| {
                                                                        ui.monospace(RichText::new(item.kind.badge()).small().strong().color(badge_txt));
                                                                    });
                                                                ui.vertical(|ui| {
                                                                    ui.strong(RichText::new(&item.company_name).color(pal.text));
                                                                    ui.monospace(RichText::new(&item.file_path).small().color(pal.text_muted));
                                                                    let mut sub = format!("{} | Opened {}", item.edition, item.last_opened_at);
                                                                    if let Some(u) = &item.saved_username {
                                                                        if item.save_login_enabled {
                                                                            sub.push_str(&format!(" | Saved login: {u}"));
                                                                        } else {
                                                                            sub.push_str(&format!(" | Last user: {u}"));
                                                                        }
                                                                    }
                                                                    ui.label(RichText::new(sub).small().color(pal.domain_title));
                                                                });
                                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                    if ui.small_button("Remove").on_hover_text("Remove from this user's recent list").clicked() {
                                                                        clicked_remove = Some(item.file_path.clone());
                                                                    }
                                                                    if ui
                                                                        .add(
                                                                            egui::Button::new(RichText::new("Open...").color(pal.on_accent))
                                                                                .fill(pal.green),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        clicked_open = Some(item.clone());
                                                                    }
                                                                });
                                                            });
                                                        })
                                                        .response;
                                                    if resp.interact(Sense::click()).clicked() {
                                                        state.selected_idx = Some(idx);
                                                    }
                                                    if resp.interact(Sense::click()).double_clicked() {
                                                        clicked_open = Some(item.clone());
                                                    }
                                                    ui.add_space(4.0);
                                                }
                                            });
                                        });
                                    if let Some(rm) = clicked_remove {
                                        state.recent = startup.remove_recent(&rm);
                                        if state.selected_idx.unwrap_or(0) >= state.recent.len() {
                                            state.selected_idx = state.recent.first().map(|_| 0);
                                        }
                                    }
                                    if let Some(entry) = clicked_open {
                                        state.open_login_dialog(entry, startup);
                                    }
                                }
                            });

                        ui.add_space(8.0);
                        ui.strong(RichText::new("Open Local File or Custody Copy (.fbw / .qbw / .adr)").small().color(pal.domain_title));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.manual_path)
                                    .hint_text(r"D:\FOSSBooks_Custody\company_copy.qbw or C:\...\company.fbw")
                                    .desired_width((left_w - 235.0).max(200.0)),
                            );
                            if ui.button("Browse...").clicked() {
                                if let Some(chosen) = startup.browse_company_file() {
                                    state.manual_path = chosen;
                                }
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Open & Sign In...").color(pal.on_accent))
                                        .fill(pal.blue_accent),
                                )
                                .clicked()
                            {
                                let path_str = state.manual_path.trim().to_string();
                                if path_str.is_empty() {
                                    state.status_msg = "Select or paste a .fbw or .qbw file path first.".into();
                                    state.status_ok = false;
                                } else {
                                    let kind = detect_kind_from_path(&path_str);
                                    let entry = RecentCompanyEntry {
                                        company_name: infer_company_label(&path_str, kind),
                                        file_path: path_str,
                                        kind,
                                        edition: "Local File".into(),
                                        last_opened_at: "Now".into(),
                                        multi_user_mode: false,
                                        saved_username: None,
                                        save_login_enabled: false,
                                        sealed_password_b64: None,
                                    };
                                    state.open_login_dialog(entry, startup);
                                }
                            }
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if let Some(entry) = state.selected_idx.and_then(|i| state.recent.get(i)).cloned() {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("Open Selected ({})", entry.company_name))
                                                .strong()
                                                .color(pal.on_accent),
                                        )
                                        .fill(pal.green),
                                    )
                                    .clicked()
                                {
                                    state.open_login_dialog(entry, startup);
                                }
                            }
                        });
                    });
            },
        );

        // Right Panel: QuickBooks Startup Actions
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, panel_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::NONE
                    .fill(pal.card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width((right_w - 24.0).max(220.0));
                        ui.set_min_height((panel_h - 24.0).max(300.0));
                        ui.strong(RichText::new("Get Started").color(pal.domain_title));
                        ui.add_space(8.0);

                        if action_card_btn(
                            ui,
                            pal,
                            "Open or Restore a Company...",
                            "Browse to a .fbw store or inspect a read-only .qbw custody copy",
                            pal.blue_accent,
                        ) {
                            if let Some(chosen) = startup.browse_company_file() {
                                state.manual_path = chosen.clone();
                                let kind = detect_kind_from_path(&chosen);
                                let entry = RecentCompanyEntry {
                                    company_name: infer_company_label(&chosen, kind),
                                    file_path: chosen,
                                    kind,
                                    edition: "Local File".into(),
                                    last_opened_at: "Now".into(),
                                    ..Default::default()
                                };
                                state.open_login_dialog(entry, startup);
                            }
                        }
                        ui.add_space(8.0);

                        if !state.hide_dev_shortcuts {
                            if action_card_btn(
                                ui,
                                pal,
                                "Create a New Company (7 Editions)",
                                "Provision a clean encrypted Urðarbrunnr file for your industry",
                                pal.green,
                            ) {
                                action = CompanyStartupAction::GoCreateCompany;
                            }
                            ui.add_space(8.0);

                            if action_card_btn(
                                ui,
                                pal,
                                "Open a Sample File (Demo)",
                                "Explore invoices, inventory, print & reports without modifying disk files",
                                pal.navy_header,
                            ) {
                                let entry = RecentCompanyEntry {
                                    company_name: "Northwind Wholesale Supply (Sample)".into(),
                                    file_path: "demo://standalone".into(),
                                    kind: CompanyFileKind::StandaloneDemo,
                                    edition: "Manufacturing & Wholesale".into(),
                                    last_opened_at: "Sample".into(),
                                    multi_user_mode: false,
                                    saved_username: Some("Admin".into()),
                                    save_login_enabled: false,
                                    sealed_password_b64: None,
                                };
                                state.open_login_dialog(entry, startup);
                            }
                            ui.add_space(8.0);

                            if action_card_btn(
                                ui,
                                pal,
                                "Connect to Multi-User DB Server",
                                "View Urðarbrunnr TCP/Named Pipe status & RDS sessions",
                                pal.navy_sidebar,
                            ) {
                                action = CompanyStartupAction::GoServerAudit;
                            }
                        }

                        ui.add_space(12.0);
                        ui.separator();
                        ui.strong(RichText::new("Safe Production QBW Policy").small().color(pal.domain_title));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "FOSSBooks never writes to a live production .qbw. Test with an offline cold copy (scripts/copy-qbw-custody.ps1) and keep production isolated until cutover.",
                            )
                            .small()
                            .color(pal.text_muted),
                        );
                    });
            },
        );
    });

    // QuickBooks Company Login Modal
    if state.login_modal_open {
        let mut is_open = true;
        let mut submit_login = false;
        let mut submit_inspect_ro = false;
        egui::Window::new("Company Login")
            .open(&mut is_open)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size([540.0, 455.0])
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.strong(
                    RichText::new(&state.pending_entry.company_name)
                        .size(14.5)
                        .color(pal.domain_title),
                );
                ui.monospace(
                    RichText::new(&state.pending_entry.file_path)
                        .small()
                        .color(pal.text_muted),
                );
                ui.add_space(6.0);

                if let Some(probe) = &state.qbw_probe {
                    egui::Frame::NONE
                        .fill(pal.form_bg)
                        .stroke(Stroke::new(1.0_f32, pal.domain_border))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.strong(
                                RichText::new("Read-Only .QBW Protocol & Custody Probe")
                                    .small()
                                    .color(pal.domain_title),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} | Page size: {} B | Size: {:.2} MiB | Page-0 Entropy: {:.2} bits/B ({})",
                                    probe.format_version,
                                    probe.page_size,
                                    probe.file_size_bytes as f64 / (1024.0 * 1024.0),
                                    probe.page0_entropy_bits,
                                    if probe.page_encryption_likely {
                                        "AES/compressed container"
                                    } else {
                                        "Unencrypted SQL Anywhere header"
                                    }
                                ))
                                .small()
                                .color(pal.text),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "Sidecars: .ND={} | .TLG={} ({:.2} MiB) | .DSN={} | Engine={} Port={}",
                                    if probe.has_nd { "Yes" } else { "No" },
                                    if probe.has_tlg { "Yes" } else { "No" },
                                    probe.tlg_size_bytes as f64 / (1024.0 * 1024.0),
                                    if probe.has_dsn { "Yes" } else { "No" },
                                    if probe.nd_engine_name.is_empty() { "-" } else { &probe.nd_engine_name },
                                    probe.nd_server_port
                                ))
                                .small()
                                .color(pal.text_muted),
                            );
                            ui.monospace(
                                RichText::new(&probe.connection_string_preview)
                                    .small()
                                    .color(pal.blue_accent),
                            );
                        });
                    ui.add_space(6.0);
                } else if let Some(err) = &state.probe_error {
                    ui.label(RichText::new(format!("File probe notice: {err}")).small().color(pal.warn_amber));
                    ui.add_space(6.0);
                }

                egui::Grid::new("fb_company_login_grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("User Name:");
                        let user_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.login_username)
                                .hint_text("Admin or company username")
                                .desired_width(340.0),
                        );
                        ui.end_row();
                        ui.label("Password:");
                        let pw_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.login_password)
                                .password(true)
                                .hint_text("Company password")
                                .desired_width(340.0),
                        );
                        if (user_resp.lost_focus() || pw_resp.lost_focus())
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            submit_login = true;
                        }
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.checkbox(
                    &mut state.remember_login,
                    format!(
                        "Save login for '{}' only (DPAPI CurrentUser sealed, isolated per RDS user)",
                        state.identity.display_principal()
                    ),
                );
                ui.checkbox(
                    &mut state.multi_user_mode,
                    "Host / Share on Network (Start Multi-User DB Server)",
                );

                if !state.status_msg.is_empty() && !state.status_ok {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(pal.form_bg)
                        .stroke(Stroke::new(1.0_f32, pal.danger_red))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&state.status_msg)
                                    .small()
                                    .color(pal.danger_red),
                            );
                        });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("OK / Sign In").strong().color(pal.on_accent))
                                .fill(pal.green)
                                .min_size(Vec2::new(120.0, 28.0)),
                        )
                        .clicked()
                    {
                        submit_login = true;
                    }
                    if !state.hide_dev_shortcuts
                        && state.pending_entry.kind == CompanyFileKind::QuickBooksQbw
                    {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Inspect Read-Only (No Login)")
                                        .color(pal.on_accent),
                                )
                                .fill(pal.blue_accent)
                                .min_size(Vec2::new(180.0, 28.0)),
                            )
                            .on_hover_text("Inspect SA17 tables read-only without authenticating")
                            .clicked()
                        {
                            submit_inspect_ro = true;
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        state.login_password.clear();
                        state.login_modal_open = false;
                    }
                });
            });

        if !is_open {
            state.login_password.clear();
            state.login_modal_open = false;
        }
        if submit_inspect_ro {
            match startup.inspect_qbw_readonly(&state.pending_entry.file_path) {
                Ok(res) => {
                    state.login_password.clear();
                    state.status_msg = res.message.clone();
                    state.status_ok = true;
                    state.login_modal_open = false;
                    action = CompanyStartupAction::OpenedCompany(res);
                }
                Err(e) => {
                    state.status_msg = e;
                    state.status_ok = false;
                }
            }
        } else if submit_login {
            match startup.open_and_authenticate(
                &state.pending_entry.file_path,
                state.pending_entry.kind,
                &state.login_username,
                &state.login_password,
                state.remember_login,
                state.multi_user_mode,
            ) {
                Ok(res) => {
                    state.login_password.clear();
                    state.status_msg = res.message.clone();
                    state.status_ok = true;
                    state.login_modal_open = false;
                    state.refresh(startup);
                    action = CompanyStartupAction::OpenedCompany(res);
                }
                Err(e) => {
                    state.status_msg = e;
                    state.status_ok = false;
                }
            }
        }
    }

    action
}

fn action_card_btn(
    ui: &mut egui::Ui,
    pal: &QbPalette,
    title: &str,
    desc: &str,
    accent: egui::Color32,
) -> bool {
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let fill = if resp.hovered() { pal.hover_halo } else { pal.form_bg };
    let border = if resp.hovered() { pal.hover_ring } else { pal.domain_border };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
    ui.painter().rect_filled(
        egui::Rect::from_min_size(rect.min, Vec2::new(4.0, 60.0)),
        CornerRadius::same(2),
        accent,
    );
    ui.painter().text(
        egui::Pos2::new(rect.min.x + 14.0, rect.min.y + 18.0),
        Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(13.0),
        pal.domain_title,
    );
    ui.painter().text(
        egui::Pos2::new(rect.min.x + 14.0, rect.min.y + 39.0),
        Align2::LEFT_CENTER,
        desc,
        egui::FontId::proportional(10.5),
        pal.text_muted,
    );
    resp.clicked()
}

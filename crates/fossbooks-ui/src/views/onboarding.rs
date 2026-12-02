use crate::client::{AppSnapshot, BackendBridge};
use crate::theme::QbPalette;
use egui::{CornerRadius, RichText, Stroke};
use fossbooks_core::starter::{
    classes_for_edition, coa_for_edition, sites_for_edition, starter_items_for_edition,
};
use fossbooks_core::{CompanyEdition, OnboardingRequest};
use fossbooks_proto::RpcRequest;

pub struct OnboardingState {
    pub company_name: String,
    pub selected_edition: CompanyEdition,
    pub data_dir: String,
    pub qb_source_path: String,
    pub server_url: String,
}

impl Default for OnboardingState {
    fn default() -> Self {
        let base_data = if cfg!(target_arch = "wasm32") {
            "C:\\FOSSBooks\\data".to_string()
        } else {
            std::env::var("LOCALAPPDATA")
                .map(|p| format!("{p}\\FOSSBooks\\company_data"))
                .unwrap_or_else(|_| "C:\\FOSSBooks\\data".into())
        };
        Self {
            company_name: "My Company LLC".into(),
            selected_edition: CompanyEdition::ManufacturingWholesale,
            data_dir: base_data,
            qb_source_path: String::new(),
            server_url: "http://127.0.0.1:8443".into(),
        }
    }
}

pub fn render_onboarding(
    ui: &mut egui::Ui,
    state: &mut OnboardingState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) {
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.heading(
                        RichText::new("Company Onboarding & QuickBooks Incumbent Migration")
                            .color(pal.domain_title),
                    );
                    ui.label(
                        RichText::new(
                            "Standalone sites with no Piparr server can create a brand-new encrypted Urðarbrunnr v2 database or import QuickBooks .IIF / QBXML exports directly.",
                        )
                        .small()
                        .color(pal.text_muted),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Scan This PC for QuickBooks (.QBW / .IIF)")
                                    .color(pal.on_accent),
                            )
                            .fill(pal.blue_accent),
                        )
                        .clicked()
                    {
                        bridge.send(RpcRequest::RunOnboarding {
                            action: OnboardingRequest::ScanLocalQuickBooks,
                        });
                    }
                });
            });
        });

    if let Some((ok, db_path, summary)) = &snap.last_onboarding_result {
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(
                1.5_f32,
                if *ok { pal.green } else { pal.danger_red },
            ))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.strong(
                    RichText::new(if *ok {
                        "Onboarding Status"
                    } else {
                        "Onboarding Error"
                    })
                    .color(if *ok { pal.green_dark } else { pal.danger_red }),
                );
                ui.label(summary);
                if !db_path.is_empty() {
                    ui.monospace(format!("Urðarbrunnr DB: {db_path}"));
                    ui.label(
                        RichText::new(
                            format!("Launch server against this database: fossbooks-db.exe --data-dir \"{}\"", state.data_dir),
                        )
                        .small()
                        .color(pal.text_muted),
                    );
                }
            });
    }

    ui.add_space(8.0);
    ui.columns(3, |cols| {
        // Path 1: Migrate from QuickBooks Incumbent
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::same(10))
            .show(&mut cols[0], |ui| {
                ui.strong(
                    RichText::new("1. Migrate Existing QuickBooks Data")
                        .color(pal.domain_title),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Point to a QuickBooks .IIF list export, QBXML .xml file, or .QBW company folder (auto-ingests companion .IIF/.XML files) and seal into an encrypted .fbw store.",
                    )
                    .small()
                    .color(pal.text_muted),
                );
                ui.add_space(6.0);
                ui.label("Company Name:");
                ui.text_edit_singleline(&mut state.company_name);
                ui.label("Target Urðarbrunnr Data Folder:");
                ui.text_edit_singleline(&mut state.data_dir);
                ui.label("Source File (.iif, .xml, or .qbw):");
                ui.text_edit_singleline(&mut state.qb_source_path);
                ui.add_space(8.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Import & Create Urðarbrunnr DB").color(pal.on_accent),
                        )
                        .fill(pal.green),
                    )
                    .clicked()
                {
                    bridge.send(RpcRequest::RunOnboarding {
                        action: OnboardingRequest::ImportQuickBooksFile {
                            file_path: state.qb_source_path.clone(),
                            company_name: state.company_name.clone(),
                            data_dir: state.data_dir.clone(),
                        },
                    });
                }
            });

        // Path 2: Fresh Company (New URD Store)
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::same(10))
            .show(&mut cols[1], |ui| {
                ui.strong(
                    RichText::new("2. Create Brand-New Company Database")
                        .color(pal.domain_title),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Starts a clean XChaCha20-Poly1305 + SHA-512 hash-chained Urðarbrunnr database with an industry Chart of Accounts, DPAPI master key, classes, sites, and starter items.",
                    )
                    .small()
                    .color(pal.text_muted),
                );
                ui.add_space(6.0);
                ui.label("Company Name:");
                ui.text_edit_singleline(&mut state.company_name);
                ui.add_space(4.0);
                ui.label("QuickBooks / Industry Edition:");
                egui::ComboBox::from_id_salt("onboarding_edition_combo")
                    .selected_text(state.selected_edition.label())
                    .width(ui.available_width().max(180.0))
                    .show_ui(ui, |ui| {
                        for &ed in CompanyEdition::all() {
                            ui.selectable_value(&mut state.selected_edition, ed, ed.label());
                        }
                    });
                ui.add_space(4.0);
                let ed = state.selected_edition;
                let preview_coa = coa_for_edition(ed);
                let preview_classes = classes_for_edition(ed);
                let preview_sites = sites_for_edition(ed);
                let preview_items = starter_items_for_edition(ed);
                egui::Frame::NONE
                    .fill(pal.form_bg)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.label(RichText::new(ed.tagline()).small().color(pal.text));
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(format!(
                                "Seeds: {} GL accounts | {} classes | {} sites | {} starter items",
                                preview_coa.len(),
                                preview_classes.len(),
                                preview_sites.len(),
                                preview_items.len()
                            ))
                            .small()
                            .color(pal.domain_title),
                        );
                    });
                ui.add_space(4.0);
                ui.label("Target Urðarbrunnr Data Folder:");
                ui.text_edit_singleline(&mut state.data_dir);
                ui.add_space(8.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Create Fresh Urðarbrunnr DB").color(pal.on_accent),
                        )
                        .fill(pal.blue_accent),
                    )
                    .clicked()
                {
                    bridge.send(RpcRequest::RunOnboarding {
                        action: OnboardingRequest::CreateFreshCompany {
                            company_name: state.company_name.clone(),
                            edition: state.selected_edition.label().to_string(),
                            data_dir: state.data_dir.clone(),
                        },
                    });
                }
            });

        // Path 3: Server / Piparr Parallel Beta Bridge
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::same(10))
            .show(&mut cols[2], |ui| {
                ui.strong(
                    RichText::new("3. Parallel Beta / LAN Server Connection")
                        .color(pal.domain_title),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Connect up to 15+ concurrent workstations via FOSSBooks DB Server (TCP :24840 / RDS Pipe) or run alongside QuickBooks during migration using URD-First + QB Outbox mode.",
                    )
                    .small()
                    .color(pal.text_muted),
                );
                ui.add_space(6.0);
                ui.label("Current Transport:");
                ui.monospace(snap.transport.label());
                ui.label("Live Write Mode:");
                ui.monospace(snap.write_mode.label());
                ui.label("Piparr / Server Endpoint:");
                ui.text_edit_singleline(&mut state.server_url);
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Tip: Use 'DB Server & Audit -> URD Exclusive' for standalone URD beta testing, or 'URD -> QB Outbox' to queue entries back to QuickBooks.",
                    )
                    .small()
                    .color(pal.text_muted),
                );
            });
    });

    ui.add_space(10.0);
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.strong(
                RichText::new("New User Quick-Start Checklist (Any Industry)")
                    .color(pal.domain_title),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "1) Pick your industry edition above and click Create Fresh Urðarbrunnr DB (or import a QuickBooks .IIF / QBXML export on the left).",
                )
                .small()
                .color(pal.text),
            );
            ui.label(
                RichText::new(
                    "2) Review your Chart of Accounts, Classes, Tax Codes, and starter Items under Lists, then add real Customers and Vendors in Centers.",
                )
                .small()
                .color(pal.text),
            );
            ui.label(
                RichText::new(
                    "3) Set up company employees / Entra / AD accounts in Company -> Users & Collaboration so invoices and orders can be assigned cleanly.",
                )
                .small()
                .color(pal.text),
            );
            ui.label(
                RichText::new(
                    "4) Open FOSSBooks Launcher in your Windows tray to track release updates from GitHub (sworrl/FOSSBooks).",
                )
                .small()
                .color(pal.text_muted),
            );
        });
}

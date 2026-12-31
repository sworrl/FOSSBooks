use crate::client::{AppSnapshot, BackendBridge};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{DirectoryConfig, DirectoryUser, EntraAuthMode, IdentitySource};
use fossbooks_proto::RpcRequest;

pub struct EmployeeCenterState {
    pub search: String,
    pub selected_id: Option<String>,
    pub show_sync_config: bool,
    pub cfg_draft: DirectoryConfig,
    pub cfg_loaded: bool,
}

impl Default for EmployeeCenterState {
    fn default() -> Self {
        Self {
            search: String::new(),
            selected_id: None,
            show_sync_config: false,
            cfg_draft: DirectoryConfig::default(),
            cfg_loaded: false,
        }
    }
}

pub enum EmployeeAction {
    None,
    OpenChatDm(String),
}

pub fn render_employee_center(
    ui: &mut egui::Ui,
    state: &mut EmployeeCenterState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> EmployeeAction {
    let mut act = EmployeeAction::None;

    let cfg_has_data = !snap.directory_config.ad_domain.is_empty()
        || !snap.directory_config.entra_tenant_id.is_empty()
        || !snap.directory_config.entra_client_id.is_empty()
        || snap.directory_config.ad_enabled
        || snap.directory_config.entra_enabled;
    if !state.cfg_loaded && cfg_has_data {
        state.cfg_draft = snap.directory_config.clone();
        state.cfg_loaded = true;
    } else if !snap.directory_config.entra_signed_in_user.is_empty() {
        state.cfg_draft.entra_signed_in_user = snap.directory_config.entra_signed_in_user.clone();
    }

    // Build effective list from unified directory users (with fallback to legacy employees)
    let fallback_users: Vec<DirectoryUser> = if snap.directory_users.is_empty() {
        snap.employees
            .iter()
            .map(|e| DirectoryUser {
                id: e.list_id.clone(),
                display_name: e.name.clone(),
                sam_account: e.initials.to_ascii_lowercase(),
                upn_email: e.email.clone(),
                qb_username: e.name.clone(),
                rep_initials: e.initials.clone(),
                phone: e.phone.clone(),
                department: "Wholesale".into(),
                title: if e.is_sales_rep { "Sales Rep" } else { "Staff" }.into(),
                workstation: String::new(),
                sources: vec![IdentitySource::QuickBooks],
                is_active: e.is_active,
                is_sales_rep: e.is_sales_rep,
                can_email_invoices: true,
            })
            .collect()
    } else {
        snap.directory_users.clone()
    };

    if state.selected_id.is_none() {
        if let Some(first) = fallback_users.first() {
            state.selected_id = Some(first.id.clone());
        }
    }

    // Top Directory & Payroll Action Bar
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if emp_btn(ui, QbIcon::Directory, "Sync Local AD + Entra", pal).clicked() {
                    bridge.send(RpcRequest::SaveDirectoryConfig(state.cfg_draft.clone()));
                    bridge.send(RpcRequest::SyncDirectory {
                        sync_ad: true,
                        sync_entra: true,
                    });
                }
                if emp_btn(ui, QbIcon::CloudSync, "AD / M365 Settings", pal).clicked() {
                    state.show_sync_config = !state.show_sync_config;
                }
                if emp_btn(ui, QbIcon::EnterTime, "Refresh QB Users", pal).clicked() {
                    bridge.send(RpcRequest::ListDirectoryUsers);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let st = &snap.directory_status;
                    ui.label(
                        RichText::new(format!(
                            "QB: {} | Local AD: {} | M365/Entra: {} | Total: {}",
                            st.qb_count, st.ad_count, st.entra_count, st.merged_count
                        ))
                        .small()
                        .color(pal.text_muted),
                    );
                });
            });
        });

    if state.show_sync_config {
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(
                        RichText::new("Unified Identity & Mail Config (Local AD + Azure AD / M365 Graph)")
                            .color(pal.domain_title),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            state.show_sync_config = false;
                        }
                    });
                });
                ui.separator();
                ui.columns(2, |cols| {
                    cols[0].checkbox(&mut state.cfg_draft.ad_enabled, "Enable Local Active Directory Sync");
                    cols[0].horizontal(|ui| {
                        ui.label("AD Domain:");
                        ui.text_edit_singleline(&mut state.cfg_draft.ad_domain);
                    });
                    cols[0].horizontal(|ui| {
                        ui.label("DC Host (optional):");
                        ui.text_edit_singleline(&mut state.cfg_draft.ad_dc_host);
                    });
                    cols[0].horizontal(|ui| {
                        ui.label("Base DN:");
                        ui.text_edit_singleline(&mut state.cfg_draft.ad_base_dn);
                    });

                    cols[1].checkbox(&mut state.cfg_draft.entra_enabled, "Enable Azure AD / Entra ID & M365 Graph");
                    cols[1].horizontal(|ui| {
                        ui.label("Auth Mode:");
                        egui::ComboBox::from_id_salt("ec_entra_mode")
                            .selected_text(state.cfg_draft.entra_auth_mode.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut state.cfg_draft.entra_auth_mode,
                                    EntraAuthMode::DelegatedOAuthPkce,
                                    EntraAuthMode::DelegatedOAuthPkce.label(),
                                );
                                ui.selectable_value(
                                    &mut state.cfg_draft.entra_auth_mode,
                                    EntraAuthMode::AppClientSecretLegacy,
                                    EntraAuthMode::AppClientSecretLegacy.label(),
                                );
                            });
                    });
                    cols[1].horizontal(|ui| {
                        ui.label("Tenant ID:");
                        ui.text_edit_singleline(&mut state.cfg_draft.entra_tenant_id);
                    });
                    cols[1].horizontal(|ui| {
                        ui.label("Client ID:");
                        ui.text_edit_singleline(&mut state.cfg_draft.entra_client_id);
                    });
                    if state.cfg_draft.entra_auth_mode == EntraAuthMode::DelegatedOAuthPkce {
                        let signed_user = if snap.directory_config.entra_signed_in_user.is_empty() {
                            &state.cfg_draft.entra_signed_in_user
                        } else {
                            &snap.directory_config.entra_signed_in_user
                        };
                        cols[1].horizontal(|ui| {
                            if signed_user.is_empty() {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Sign in with Microsoft (PKCE)")
                                                .color(pal.on_accent),
                                        )
                                        .fill(pal.blue_accent),
                                    )
                                    .clicked()
                                {
                                    bridge.send(RpcRequest::SaveDirectoryConfig(
                                        state.cfg_draft.clone(),
                                    ));
                                    bridge.send(RpcRequest::StartEntraOAuthLogin);
                                }
                            } else {
                                ui.label(
                                    RichText::new(format!("Signed in: {signed_user}"))
                                        .small()
                                        .strong()
                                        .color(pal.green_dark),
                                );
                                if ui.small_button("Sign Out").clicked() {
                                    bridge.send(RpcRequest::SignOutEntra);
                                }
                            }
                        });
                        cols[1].checkbox(
                            &mut state.cfg_draft.entra_allow_direct_send,
                            "Allow direct /me/sendMail (off = create Draft in user's own mailbox)",
                        );
                        cols[1].label(
                            RichText::new(
                                "Per-user blast radius: User.ReadBasic.All + Mail.ReadWrite (no global Client Secret).",
                            )
                            .small()
                            .color(pal.text_muted),
                        );
                    } else {
                        cols[1].horizontal(|ui| {
                            ui.label("Client Secret:");
                            ui.add(egui::TextEdit::singleline(&mut state.cfg_draft.entra_client_secret).password(true));
                        });
                        cols[1].horizontal(|ui| {
                            ui.label("O365 Sender UPN:");
                            ui.text_edit_singleline(&mut state.cfg_draft.o365_sender_upn);
                        });
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Save & Sync Both").color(pal.on_accent)).fill(pal.green))
                        .clicked()
                    {
                        bridge.send(RpcRequest::SaveDirectoryConfig(state.cfg_draft.clone()));
                        bridge.send(RpcRequest::SyncDirectory {
                            sync_ad: state.cfg_draft.ad_enabled,
                            sync_entra: state.cfg_draft.entra_enabled,
                        });
                    }
                    if ui.button("Sync Local AD Only").clicked() {
                        bridge.send(RpcRequest::SaveDirectoryConfig(state.cfg_draft.clone()));
                        bridge.send(RpcRequest::SyncDirectory {
                            sync_ad: true,
                            sync_entra: false,
                        });
                    }
                    if ui.button("Sync Entra / M365 Only").clicked() {
                        bridge.send(RpcRequest::SaveDirectoryConfig(state.cfg_draft.clone()));
                        bridge.send(RpcRequest::SyncDirectory {
                            sync_ad: false,
                            sync_entra: true,
                        });
                    }
                    if !snap.directory_status.note.is_empty() {
                        ui.label(RichText::new(&snap.directory_status.note).small().color(pal.text_muted));
                    }
                });
            });
    }

    ui.add_space(6.0);

    let total_w = ui.available_width();
    let total_h = ui.available_height().max(520.0);
    let left_w = (total_w * 0.34).clamp(290.0, 390.0);
    let right_w = (total_w - left_w - 8.0).max(460.0);

    ui.horizontal_top(|ui| {
        // Left: Searchable Unified User Directory
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .inner_margin(egui::Margin::ZERO)
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.set_min_height(total_h - 6.0);

                    egui::Frame::NONE
                        .fill(pal.table_header)
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(left_w - 16.0);
                            ui.strong(RichText::new("Unified Employee & User Directory").color(pal.domain_title));
                        });

                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(left_w - 12.0);
                            ui.horizontal(|ui| {
                                ui.label("Search:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.search)
                                        .desired_width(left_w - 68.0),
                                );
                            });
                            ui.add_space(4.0);

                            let q = state.search.to_ascii_lowercase();
                            let filtered: Vec<&DirectoryUser> = fallback_users
                                .iter()
                                .filter(|u| {
                                    q.is_empty()
                                        || u.display_name.to_ascii_lowercase().contains(&q)
                                        || u.upn_email.to_ascii_lowercase().contains(&q)
                                        || u.sam_account.to_ascii_lowercase().contains(&q)
                                        || u.rep_initials.to_ascii_lowercase().contains(&q)
                                })
                                .collect();

                            TableBuilder::new(ui)
                                .id_salt("ec_dir_list")
                                .striped(true)
                                .min_scrolled_height(320.0)
                                .max_scroll_height((total_h - 90.0).max(320.0))
                                .column(Column::exact((left_w - 160.0).max(120.0)))
                                .column(Column::exact(68.0))
                                .column(Column::exact(68.0))
                                .header(22.0, |mut h| {
                                    h.col(|ui| { ui.strong("NAME"); });
                                    h.col(|ui| { ui.strong("CODE"); });
                                    h.col(|ui| { ui.strong("SOURCE"); });
                                })
                                .body(|mut body| {
                                    for u in filtered {
                                        let is_sel = state.selected_id.as_deref() == Some(&u.id);
                                        let src_txt = u
                                            .sources
                                            .iter()
                                            .filter(|s| **s != IdentitySource::Merged)
                                            .map(|s| s.badge())
                                            .collect::<Vec<_>>()
                                            .join("+");
                                        body.row(22.0, |mut row| {
                                            row.set_selected(is_sel);
                                            row.col(|ui| {
                                                if ui.selectable_label(is_sel, &u.display_name).clicked() {
                                                    state.selected_id = Some(u.id.clone());
                                                }
                                            });
                                            row.col(|ui| {
                                                ui.monospace(if !u.rep_initials.is_empty() {
                                                    &u.rep_initials
                                                } else {
                                                    &u.sam_account
                                                });
                                            });
                                            row.col(|ui| {
                                                ui.label(RichText::new(src_txt).small().color(pal.green_dark));
                                            });
                                        });
                                    }
                                });
                        });
                });
            });

        // Right: Selected User Profile & Identity Merging Details
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .inner_margin(egui::Margin::ZERO)
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.set_min_height(total_h - 6.0);

                    let selected = fallback_users
                        .iter()
                        .find(|u| Some(&u.id) == state.selected_id.as_ref());

                    egui::Frame::NONE
                        .fill(pal.form_bg)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 20.0);
                            if let Some(u) = selected {
                                ui.horizontal(|ui| {
                                    ui.heading(RichText::new(&u.display_name).color(pal.domain_title));
                                    for src in &u.sources {
                                        if *src == IdentitySource::Merged {
                                            continue;
                                        }
                                        ui.label(
                                            RichText::new(format!("[{}]", src.badge()))
                                                .small()
                                                .strong()
                                                .color(pal.blue_accent),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(if u.is_active { "Active" } else { "Inactive" })
                                                    .strong()
                                                    .color(if u.is_active { pal.green_dark } else { pal.text_muted }),
                                            );
                                            let handle = if !u.qb_username.is_empty() {
                                                u.qb_username.clone()
                                            } else {
                                                u.display_name.clone()
                                            };
                                            if ui.small_button("Message in Team Chat >>").clicked() {
                                                act = EmployeeAction::OpenChatDm(handle);
                                            }
                                        },
                                    );
                                });
                            } else {
                                ui.heading("Employee / User Information");
                            }
                        });

                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 24.0);
                            if let Some(u) = selected {
                                ui.columns(2, |cols| {
                                    cols[0].label(RichText::new("Identity & Contact").small().color(pal.text_muted));
                                    cols[0].label(format!("Display Name: {}", u.display_name));
                                    cols[0].label(format!("QB Username: {}", dash_if_empty(&u.qb_username)));
                                    cols[0].label(format!("AD SAM Account: {}", dash_if_empty(&u.sam_account)));
                                    cols[0].label(format!("M365 / Email UPN: {}", dash_if_empty(&u.upn_email)));
                                    cols[0].label(format!("Phone: {}", dash_if_empty(&u.phone)));

                                    cols[1].label(RichText::new("Role & Workstation").small().color(pal.text_muted));
                                    cols[1].label(format!("Initials / Rep Code: {}", dash_if_empty(&u.rep_initials)));
                                    cols[1].label(format!("Department: {}", dash_if_empty(&u.department)));
                                    cols[1].label(format!("Title: {}", dash_if_empty(&u.title)));
                                    cols[1].label(format!("Last Workstation: {}", dash_if_empty(&u.workstation)));
                                    cols[1].label(format!("Sales Rep: {}", if u.is_sales_rep { "Yes" } else { "No" }));
                                    cols[1].label(format!("Can Email Invoices: {}", if u.can_email_invoices { "Yes" } else { "No" }));
                                });
                            } else {
                                ui.label("Select a user on the left.");
                            }
                        });
                });
            });
    });

    act
}

fn dash_if_empty(s: &str) -> &str {
    if s.trim().is_empty() {
        "-"
    } else {
        s
    }
}

fn emp_btn(ui: &mut egui::Ui, icon: QbIcon, label: &str, pal: &QbPalette) -> egui::Response {
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::new(15.0, 15.0), Sense::hover());
                paint_icon(ui.painter(), ir, icon, pal.is_dark);
                ui.label(RichText::new(label).size(11.5).color(pal.text));
            });
        })
        .response
        .interact(Sense::click())
}

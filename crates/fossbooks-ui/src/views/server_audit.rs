use crate::client::{AppSnapshot, BackendBridge};
use crate::theme::QbPalette;
use crate::views::OpenTab;
use egui::{CornerRadius, RichText, Stroke};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{QbWritebackStatus, WriteMode};
use fossbooks_proto::{DataSourceOrigin, RpcRequest, SessionRole};

pub enum ServerAuditAction {
    None,
    OpenTab(OpenTab),
    LaunchDbServer,
}

pub fn render_server_audit(
    ui: &mut egui::Ui,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> ServerAuditAction {
    let mut act = ServerAuditAction::None;

    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(
                    RichText::new("FOSSBooks DB Server, Live Data Provenance & Audit")
                        .color(pal.domain_title),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Launch DB Server Manager...").color(pal.on_accent),
                            )
                            .fill(pal.blue_accent),
                        )
                        .on_hover_text("Start FOSSBooks Database Server Manager to share a .fbw file over the network")
                        .clicked()
                    {
                        act = ServerAuditAction::LaunchDbServer;
                    }
                    if ui.button("Create Sealed Backup").clicked() {
                        bridge.send(RpcRequest::TriggerBackup);
                    }
                    if ui.button("Rebuild Data").clicked() {
                        bridge.send(RpcRequest::RebuildData);
                    }
                    if ui.button("Verify Data").clicked() {
                        bridge.send(RpcRequest::VerifyData);
                    }
                    if ui.button("Verify SHA-512 Chain").clicked() {
                        bridge.send(RpcRequest::VerifyAuditChain);
                    }
                    if ui.button("Refresh All").clicked() {
                        bridge.send(RpcRequest::ListSessions);
                        bridge.send(RpcRequest::ListAuditEntries(Default::default()));
                        bridge.send(RpcRequest::ListCompanyUsers);
                        bridge.send(RpcRequest::GetMetrics);
                    }
                });
            });
        });

    ui.add_space(6.0);

    // Explicit 3-Way Write Mode & Safety Control Banner
    let mode_color = match snap.write_mode {
        WriteMode::ReadOnlyVetting => pal.warn_amber,
        WriteMode::UrdExclusive => pal.green,
        WriteMode::UrdPrimaryWithQbOutbox => pal.blue_accent,
    };
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.5_f32, mode_color))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("WRITE MODE: {}", snap.write_mode.label()))
                        .strong()
                        .color(mode_color),
                );
                ui.label(RichText::new(snap.write_mode.description()).small().color(pal.text_muted));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (mode, btn_txt, col) in [
                    (WriteMode::ReadOnlyVetting, "Read-Only Vetting (Safe)", pal.warn_amber),
                    (WriteMode::UrdExclusive, "URD Exclusive (Beta Mode 1)", pal.green),
                    (WriteMode::UrdPrimaryWithQbOutbox, "URD-First + QB Outbox (Beta Mode 2)", pal.blue_accent),
                ] {
                    let selected = snap.write_mode == mode;
                    let btn = egui::Button::new(
                        RichText::new(btn_txt)
                            .strong()
                            .color(if selected { pal.on_accent } else { pal.text }),
                    )
                    .fill(if selected { col } else { pal.form_bg });
                    if ui.add(btn).clicked() && !selected {
                        bridge.send(RpcRequest::SetWriteMode(mode));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Onboarding & Migration...").clicked() {
                        act = ServerAuditAction::OpenTab(OpenTab::Onboarding);
                    }
                });
            });
        });

    ui.add_space(6.0);

    // How Am I Reading Data? — Live Provenance Matrix
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(
                    RichText::new("How FOSSBooks Reads Data Right Now (QB vs Urðarbrunnr Provenance)")
                        .color(pal.domain_title),
                );
                if !snap.provenance_summary.is_empty() {
                    ui.label(RichText::new(&snap.provenance_summary).small().color(pal.text_muted));
                }
            });
            ui.separator();

            if snap.provenance_entries.is_empty() {
                ui.label(RichText::new("Waiting for provenance metadata...").color(pal.text_muted));
            } else {
                TableBuilder::new(ui)
                    .id_salt("prov_matrix_tbl")
                    .striped(true)
                    .min_scrolled_height(155.0)
                    .max_scroll_height(210.0)
                    .column(Column::exact(185.0))
                    .column(Column::exact(165.0))
                    .column(Column::exact(68.0))
                    .column(Column::exact(125.0))
                    .column(Column::exact(240.0))
                    .column(Column::remainder().at_least(150.0))
                    .header(22.0, |mut h| {
                        h.col(|ui| { ui.strong("Data Domain"); });
                        h.col(|ui| { ui.strong("Source Origin"); });
                        h.col(|ui| { ui.strong("Rows"); });
                        h.col(|ui| { ui.strong("Freshness"); });
                        h.col(|ui| { ui.strong("Endpoint / Transport"); });
                        h.col(|ui| { ui.strong("Notes"); });
                    })
                    .body(|mut body| {
                        for e in &snap.provenance_entries {
                            let col = match e.origin {
                                DataSourceOrigin::UrdMirror => pal.green_dark,
                                DataSourceOrigin::QbLiveFile => pal.blue_accent,
                                DataSourceOrigin::BothUrdAndQb => pal.green,
                                DataSourceOrigin::LocalDb => pal.text_muted,
                                DataSourceOrigin::BlockedGuard => pal.warn_amber,
                            };
                            body.row(20.0, |mut row| {
                                row.col(|ui| { ui.strong(&e.entity); });
                                row.col(|ui| { ui.label(RichText::new(e.origin.label()).strong().color(col)); });
                                row.col(|ui| { ui.monospace(e.row_count.to_string()); });
                                row.col(|ui| { ui.label(&e.freshness); });
                                row.col(|ui| { ui.monospace(&e.endpoint); });
                                row.col(|ui| { ui.label(RichText::new(&e.notes).small().color(pal.text_muted)); });
                            });
                        }
                    });
            }
        });

    ui.add_space(6.0);

    ui.columns(2, |cols| {
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::same(10))
            .show(&mut cols[0], |ui| {
                ui.strong(RichText::new("Urðarbrunnr & Company Database").color(pal.domain_title));
                ui.separator();
                ui.label(format!("Active Transport: {}", snap.transport.label()));
                if !snap.live_endpoint.is_empty() {
                    ui.monospace(format!("Endpoint: {}", snap.live_endpoint));
                }
                if !snap.live_company_file.is_empty() {
                    ui.monospace(format!("Live .QBW: {}", snap.live_company_file));
                }
                if let Some(ch) = &snap.chain_report {
                    let color = if ch.ok { pal.green_dark } else { pal.danger_red };
                    ui.label(
                        RichText::new(if ch.ok {
                            format!("CHAIN VERIFIED OK ({} batches/entries)", ch.entries_checked)
                        } else {
                            format!("CHAIN BROKEN at seq {:?}: {:?}", ch.broken_at_seq, ch.reason)
                        })
                        .strong()
                        .color(color),
                    );
                }
                ui.label(format!(
                    "Journal Seq: {} | Store Size: {} KB",
                    snap.metrics.journal_seq,
                    snap.metrics.file_bytes / 1024
                ));
                if !snap.urd_entity_counts.is_empty() {
                    ui.add_space(4.0);
                    ui.strong("Live Urðarbrunnr Mirrored Rows:");
                    ui.horizontal_wrapped(|ui| {
                        for (k, v) in &snap.urd_entity_counts {
                            ui.monospace(format!("{k}:{v}"));
                        }
                    });
                }
                if let Some(bak) = &snap.last_backup {
                    ui.label(
                        RichText::new(format!(
                            "Last Backup: {} ({} B, verified={})",
                            bak.path, bak.bytes_written, bak.verified_decrypt
                        ))
                        .small()
                        .color(pal.green_dark),
                    );
                }
                if let Some(ver) = &snap.last_verify {
                    let vcol = if ver.ok { pal.green_dark } else { pal.danger_red };
                    ui.label(RichText::new(&ver.summary).small().strong().color(vcol));
                }
                if let Some(reb) = &snap.last_rebuild {
                    let rcol = if reb.ok { pal.green_dark } else { pal.danger_red };
                    ui.label(RichText::new(&reb.summary).small().color(rcol));
                }
                if let Some(rest) = &snap.last_restore {
                    let scol = if rest.ok { pal.green_dark } else { pal.danger_red };
                    ui.label(RichText::new(&rest.summary).small().color(scol));
                }
                ui.add_space(6.0);
                ui.separator();
                ui.strong(RichText::new("Restore Sealed Backup (.fbwbak -> .fbw)").color(pal.domain_title));
                let bak_in_id = egui::Id::new("restore_bak_src");
                let bak_out_id = egui::Id::new("restore_bak_dst");
                let mut bak_src: String = ui
                    .ctx()
                    .data(|d| d.get_temp::<String>(bak_in_id))
                    .unwrap_or_default();
                let mut bak_dst: String = ui
                    .ctx()
                    .data(|d| d.get_temp::<String>(bak_out_id))
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut bak_src)
                            .hint_text("Source .fbwbak path")
                            .desired_width(175.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut bak_dst)
                            .hint_text("Target .fbw path")
                            .desired_width(175.0),
                    );
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(bak_in_id, bak_src.clone());
                        d.insert_temp(bak_out_id, bak_dst.clone());
                    });
                    if ui.button("Restore...").clicked()
                        && !bak_src.trim().is_empty()
                        && !bak_dst.trim().is_empty()
                    {
                        bridge.send(RpcRequest::RestoreBackup {
                            backup_path: bak_src.trim().to_string(),
                            target_path: bak_dst.trim().to_string(),
                        });
                    }
                });
                ui.add_space(6.0);
                ui.separator();
                ui.strong(RichText::new("Condense Data (Archive Prior Closed Transactions)").color(pal.domain_title));
                let cutoff_id = egui::Id::new("condense_cutoff_date");
                let mut cutoff: String = ui
                    .ctx()
                    .data(|d| d.get_temp::<String>(cutoff_id))
                    .unwrap_or_else(|| "2025-12-31".to_string());
                ui.horizontal(|ui| {
                    ui.label("Remove closed txns before:");
                    ui.add(egui::TextEdit::singleline(&mut cutoff).desired_width(92.0));
                    ui.ctx().data_mut(|d| d.insert_temp(cutoff_id, cutoff.clone()));
                    if ui.button("Condense Data...").clicked() {
                        bridge.send(RpcRequest::CondenseData {
                            cutoff_date: cutoff.clone(),
                        });
                    }
                });
                if let Some(c) = &snap.last_condense {
                    ui.label(
                        RichText::new(format!(
                            "Condensed pre-{}: {} inv, {} bill, {} pmt -> JE {} ({} KB -> {} KB)",
                            c.cutoff_date,
                            c.invoices_condensed,
                            c.bills_condensed,
                            c.payments_condensed,
                            c.summary_je_ref,
                            c.bytes_before / 1024,
                            c.bytes_after / 1024
                        ))
                        .small()
                        .color(pal.green_dark),
                    );
                }
            });

        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::same(10))
            .show(&mut cols[1], |ui| {
                ui.horizontal(|ui| {
                    ui.strong(
                        RichText::new(format!(
                            "Sessions & Company File Presence ({})",
                            snap.sessions.len()
                        ))
                        .color(pal.domain_title),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Open Team Chat").clicked() {
                            act = ServerAuditAction::OpenTab(OpenTab::TeamChat);
                        }
                    });
                });
                ui.separator();

                for s in &snap.sessions {
                    let role_col = match s.role {
                        SessionRole::QbLiveFileUser => pal.green_dark,
                        SessionRole::ExternalConnector => pal.blue_accent,
                        SessionRole::FossBooksReadOnlyViewer => pal.warn_amber,
                        SessionRole::FossBooksUser => pal.green,
                    };
                    egui::Frame::NONE
                        .fill(pal.form_bg)
                        .stroke(Stroke::new(1.0_f32, pal.domain_border))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.strong(format!("{} @ {}", s.username, s.workstation));
                                ui.label(RichText::new(s.role.label()).small().strong().color(role_col));
                            });
                            ui.label(
                                RichText::new(format!("{} | {}", s.active_view, s.source_detail))
                                    .small()
                                    .color(pal.text_muted),
                            );
                        });
                    ui.add_space(4.0);
                }

                if !snap.blocked_writes.is_empty() {
                    ui.add_space(6.0);
                    ui.strong(
                        RichText::new("Intercepted Dry-Run Writes (Read-Only Vetting Log)")
                            .color(pal.warn_amber),
                    );
                    ui.separator();
                    for msg in &snap.blocked_writes {
                        ui.label(RichText::new(msg).small().color(pal.text_muted));
                    }
                }
            });
    });

    ui.add_space(8.0);
    // Piparr / QB Write-Back Outbox Queue (Beta Onboarding Mode)
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(
                    RichText::new(format!(
                        "QB Sync Write-Back Outbox ({} queued)",
                        snap.writeback_outbox.len()
                    ))
                    .color(pal.domain_title),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pending_n = snap
                        .writeback_outbox
                        .iter()
                        .filter(|x| x.status == QbWritebackStatus::Pending)
                        .count();
                    if ui
                        .add_enabled(
                            pending_n > 0,
                            egui::Button::new(
                                RichText::new(format!("Push All Pending to QB ({pending_n})"))
                                    .color(pal.on_accent),
                            )
                            .fill(pal.blue_accent),
                        )
                        .clicked()
                    {
                        bridge.send(RpcRequest::PushAllWritebackPending);
                    }
                    if ui.button("Refresh Outbox").clicked() {
                        bridge.send(RpcRequest::ListWritebackOutbox);
                    }
                });
            });
            ui.separator();
            if snap.writeback_outbox.is_empty() {
                ui.label(
                    RichText::new(
                        "No records queued for legacy .QBW write-back. Switch to 'URD-First + QB Outbox' to stage new Urðarbrunnr entries for bridge push.",
                    )
                    .small()
                    .color(pal.text_muted),
                );
            } else {
                for it in snap.writeback_outbox.iter().take(20) {
                    let st_col = match it.status {
                        QbWritebackStatus::Pending => pal.warn_amber,
                        QbWritebackStatus::Synced => pal.green_dark,
                        QbWritebackStatus::Skipped => pal.text_muted,
                        QbWritebackStatus::Failed => pal.danger_red,
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(it.status.label()).small().strong().color(st_col));
                        ui.monospace(format!("{} #{}", it.entity_kind, it.ref_number));
                        ui.label(&it.summary);
                        if let Some(err) = &it.last_error {
                            ui.label(RichText::new(err).small().color(pal.danger_red));
                        }
                        if it.status == QbWritebackStatus::Pending || it.status == QbWritebackStatus::Failed {
                            if ui.small_button("Push to QB").clicked() {
                                bridge.send(RpcRequest::PushWritebackItem { item_id: it.id.clone() });
                            }
                            if ui.small_button("Skip").clicked() {
                                bridge.send(RpcRequest::SkipWritebackItem { item_id: it.id.clone() });
                            }
                        }
                    });
                }
            }
        });

    ui.add_space(8.0);
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(
                    RichText::new(format!(
                        "Company Users & Login Parity ({})",
                        snap.company_users.len()
                    ))
                    .color(pal.domain_title),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Reload Users").clicked() {
                        bridge.send(RpcRequest::ListCompanyUsers);
                    }
                });
            });
            ui.separator();
            let u_name_id = egui::Id::new("co_user_name");
            let u_role_id = egui::Id::new("co_user_role");
            let u_pass_id = egui::Id::new("co_user_pass");
            let mut u_name: String = ui
                .ctx()
                .data(|d| d.get_temp::<String>(u_name_id))
                .unwrap_or_default();
            let mut u_role: String = ui
                .ctx()
                .data(|d| d.get_temp::<String>(u_role_id))
                .unwrap_or_else(|| "Company User".to_string());
            let mut u_pass: String = ui
                .ctx()
                .data(|d| d.get_temp::<String>(u_pass_id))
                .unwrap_or_default();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut u_name)
                        .hint_text("Username")
                        .desired_width(130.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut u_role)
                        .hint_text("Role")
                        .desired_width(150.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut u_pass)
                        .password(true)
                        .hint_text("Set/Change Password")
                        .desired_width(160.0),
                );
                if ui.button("Save User / Password").clicked() && !u_name.trim().is_empty() {
                    let pw_opt = if u_pass.is_empty() {
                        None
                    } else {
                        Some(u_pass.clone())
                    };
                    bridge.send(RpcRequest::SaveCompanyUser {
                        username: u_name.trim().to_string(),
                        role: u_role.trim().to_string(),
                        password: pw_opt,
                        is_active: true,
                    });
                    u_pass.clear();
                }
                ui.ctx().data_mut(|d| {
                    d.insert_temp(u_name_id, u_name.clone());
                    d.insert_temp(u_role_id, u_role.clone());
                    d.insert_temp(u_pass_id, u_pass.clone());
                });
            });
            ui.add_space(4.0);
            if snap.company_users.is_empty() {
                ui.label(
                    RichText::new("No company login accounts loaded yet. Click Reload Users.")
                        .small()
                        .color(pal.text_muted),
                );
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("company_users_scroll")
                    .max_height(130.0)
                    .show(ui, |ui| {
                        for u in &snap.company_users {
                            ui.horizontal(|ui| {
                                ui.strong(&u.username);
                                ui.label(RichText::new(&u.role).small().color(pal.text_muted));
                                ui.monospace(
                                    RichText::new(if u.has_password {
                                        "SHA-256 Hash Set"
                                    } else {
                                        "No Password"
                                    })
                                    .small()
                                    .color(if u.has_password {
                                        pal.green_dark
                                    } else {
                                        pal.warn_amber
                                    }),
                                );
                                ui.label(RichText::new(&u.auth_origin).small().color(pal.blue_accent));
                                if ui.small_button("Delete").clicked() {
                                    bridge.send(RpcRequest::DeleteCompanyUser {
                                        username: u.username.clone(),
                                    });
                                }
                            });
                        }
                    });
            }
        });

    ui.add_space(8.0);
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.strong(RichText::new("SHA-512 Hash-Chained Audit Ledger / SA17 Audit Trail").color(pal.domain_title));
            ui.separator();
            TableBuilder::new(ui)
                .id_salt("audit_chain_tbl")
                .striped(true)
                .min_scrolled_height(150.0)
                .max_scroll_height(220.0)
                .column(Column::exact(52.0))
                .column(Column::exact(150.0))
                .column(Column::exact(115.0))
                .column(Column::exact(180.0))
                .column(Column::exact(220.0))
                .column(Column::remainder().at_least(150.0))
                .header(22.0, |mut h| {
                    h.col(|ui| { ui.strong("Seq"); });
                    h.col(|ui| { ui.strong("Timestamp (UTC)"); });
                    h.col(|ui| { ui.strong("Actor"); });
                    h.col(|ui| { ui.strong("Action"); });
                    h.col(|ui| { ui.strong("Entity"); });
                    h.col(|ui| { ui.strong("Entry SHA-512"); });
                })
                .body(|mut body| {
                    for a in &snap.audit_entries {
                        body.row(20.0, |mut row| {
                            row.col(|ui| { ui.monospace(a.seq.to_string()); });
                            row.col(|ui| { ui.monospace(a.timestamp.format("%Y-%m-%d %H:%M:%S").to_string()); });
                            row.col(|ui| { ui.label(&a.actor); });
                            row.col(|ui| { ui.label(&a.action); });
                            row.col(|ui| { ui.monospace(&a.entity_ref); });
                            row.col(|ui| {
                                let trunc: String = a.entry_hash.chars().take(28).collect();
                                ui.monospace(trunc);
                            });
                        });
                    }
                });
        });

    act
}

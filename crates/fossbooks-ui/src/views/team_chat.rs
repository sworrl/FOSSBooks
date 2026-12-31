use crate::client::{AppSnapshot, BackendBridge};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use fossbooks_core::{HandoffStatus, SharedRecordKind, SharedRecordRef};
use fossbooks_proto::{RpcRequest, SessionRole};

pub struct TeamChatState {
    pub active_channel: String,
    pub target_user: Option<String>,
    pub draft_body: String,
    pub prefilled_attachment: Option<SharedRecordRef>,
    pub picker_kind: usize, // 0=None, 1=Customer, 2=Invoice
    pub picker_idx: usize,
}

impl Default for TeamChatState {
    fn default() -> Self {
        Self {
            active_channel: "#floor-dispatch".into(),
            target_user: None,
            draft_body: String::new(),
            prefilled_attachment: None,
            picker_kind: 0,
            picker_idx: 0,
        }
    }
}

pub enum TeamChatAction {
    None,
    OpenCustomer(String),
    OpenInvoice {
        ref_number: String,
        txn_id: Option<String>,
    },
    OpenSalesOrder(String),
}

pub fn render_team_chat(
    ui: &mut egui::Ui,
    state: &mut TeamChatState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> TeamChatAction {
    let mut act = TeamChatAction::None;

    // Header Ribbon
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                paint_icon(ui.painter(), ir, QbIcon::TeamChat, pal.is_dark);
                ui.heading(
                    RichText::new("Team Chat & Work Handoffs").color(pal.domain_title),
                );
                ui.label(
                    RichText::new("Pass clients, orders, or invoices directly to teammates")
                        .small()
                        .color(pal.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refresh Chat").clicked() {
                        bridge.send(RpcRequest::ListChatMessages);
                        bridge.send(RpcRequest::ListDirectoryUsers);
                    }
                });
            });
        });

    ui.add_space(6.0);

    let total_w = ui.available_width();
    let total_h = ui.available_height().max(520.0);
    let left_w = (total_w * 0.25).clamp(220.0, 290.0);
    let right_w = (total_w - left_w - 8.0).max(520.0);

    ui.horizontal_top(|ui| {
        // Left Rail: Channels & Teammates
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(left_w - 16.0);
                    ui.set_min_height(total_h - 18.0);

                    ui.strong(RichText::new("CHANNELS").small().color(pal.domain_title));
                    ui.add_space(4.0);
                    for ch in ["#floor-dispatch", "#billing", "#handoffs"] {
                        let sel = state.active_channel == ch;
                        if ui.selectable_label(sel, ch).clicked() {
                            state.active_channel = ch.to_string();
                            state.target_user = None;
                        }
                    }

                    ui.add_space(10.0);
                    ui.strong(
                        RichText::new("ACTIVE QUICKBOOKS USERS")
                            .small()
                            .color(pal.domain_title),
                    );
                    ui.add_space(4.0);
                    let qb_live: Vec<_> = snap
                        .sessions
                        .iter()
                        .filter(|s| s.role == SessionRole::QbLiveFileUser)
                        .collect();
                    if qb_live.is_empty() {
                        ui.label(RichText::new("No active .QBW sessions").small().color(pal.text_muted));
                    } else {
                        for s in qb_live {
                            let dm = format!("dm:{}", s.username);
                            let sel = state.active_channel == dm;
                            if ui
                                .selectable_label(sel, format!("[LIVE] {}", s.username))
                                .on_hover_text(format!("{} ({})", s.workstation, s.active_view))
                                .clicked()
                            {
                                state.active_channel = dm;
                                state.target_user = Some(s.username.clone());
                            }
                        }
                    }

                    ui.add_space(10.0);
                    ui.strong(
                        RichText::new("TEAM DIRECTORY")
                            .small()
                            .color(pal.domain_title),
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("tc_dir_list")
                        .max_height((total_h - 230.0).max(160.0))
                        .show(ui, |ui| {
                            for u in &snap.directory_users {
                                if !u.is_active {
                                    continue;
                                }
                                let handle = if !u.qb_username.is_empty() {
                                    u.qb_username.clone()
                                } else {
                                    u.display_name.clone()
                                };
                                let dm = format!("dm:{handle}");
                                let sel = state.active_channel == dm;
                                let lbl = if !u.upn_email.is_empty() {
                                    format!("{} ({})", u.display_name, u.rep_initials)
                                } else {
                                    u.display_name.clone()
                                };
                                if ui.selectable_label(sel, lbl).clicked() {
                                    state.active_channel = dm;
                                    state.target_user = Some(handle);
                                }
                            }
                        });
                });
            });

        // Main Chat & Handoff Stream + Composer
        ui.vertical(|ui| {
            ui.set_width(right_w);

            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(right_w - 20.0);
                    ui.horizontal(|ui| {
                        ui.strong(
                            RichText::new(format!("Channel: {}", state.active_channel))
                                .color(pal.domain_title),
                        );
                        if let Some(target) = &state.target_user {
                            ui.label(
                                RichText::new(format!("Direct Handoff -> {target}"))
                                    .small()
                                    .color(pal.green_dark),
                            );
                        }
                    });
                    ui.separator();

                    egui::ScrollArea::vertical()
                        .id_salt("tc_msg_scroll")
                        .min_scrolled_height((total_h - 230.0).max(240.0))
                        .max_height((total_h - 230.0).max(240.0))
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            let visible: Vec<_> = snap
                                .chat_messages
                                .iter()
                                .filter(|m| {
                                    (state.active_channel == "#handoffs" && m.attachment.is_some())
                                        || m.channel == state.active_channel
                                })
                                .collect();

                            if visible.is_empty() {
                                ui.label(
                                    RichText::new("No messages in this channel yet. Send a message or attach a client/invoice below.")
                                        .color(pal.text_muted),
                                );
                            }

                            for msg in visible {
                                egui::Frame::NONE
                                    .fill(pal.form_bg)
                                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width((right_w - 48.0).max(200.0));
                                        ui.horizontal(|ui| {
                                            ui.strong(RichText::new(&msg.from_user).color(pal.domain_title));
                                            if let Some(to) = &msg.to_user {
                                                ui.label(RichText::new(format!("-> {to}")).small().color(pal.green_dark));
                                            }
                                            ui.label(RichText::new(&msg.channel).small().color(pal.text_muted));
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.monospace(
                                                    RichText::new(msg.timestamp.format("%m/%d %H:%M").to_string())
                                                        .small()
                                                        .color(pal.text_muted),
                                                );
                                            });
                                        });
                                        ui.label(RichText::new(&msg.body).color(pal.text));

                                        if let Some(att) = &msg.attachment {
                                            ui.add_space(4.0);
                                            let badge_col = match att.status {
                                                HandoffStatus::Open => pal.warn_amber,
                                                HandoffStatus::Claimed => pal.blue_accent,
                                                HandoffStatus::Completed => pal.green_dark,
                                            };
                                            egui::Frame::NONE
                                                .fill(pal.card_bg)
                                                .stroke(Stroke::new(1.0_f32, badge_col))
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(egui::Margin::same(6))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        let (ir, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                                                        paint_icon(ui.painter(), ir, QbIcon::HandOff, pal.is_dark);
                                                        ui.strong(
                                                            RichText::new(format!("[{}] {}", att.kind.label(), att.display_label))
                                                                .color(pal.domain_title),
                                                        );
                                                        ui.label(RichText::new(att.status.label()).small().strong().color(badge_col));
                                                        if let Some(by) = &att.claimed_by {
                                                            ui.label(RichText::new(format!("by {by}")).small().color(pal.text_muted));
                                                        }
                                                    });
                                                    if !att.summary.is_empty() {
                                                        ui.label(RichText::new(&att.summary).small().color(pal.text_muted));
                                                    }
                                                    ui.horizontal(|ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(RichText::new("Pick Up & Open").small().color(pal.on_accent))
                                                                    .fill(pal.green),
                                                            )
                                                            .clicked()
                                                        {
                                                            bridge.send(RpcRequest::ClaimHandoff {
                                                                message_id: msg.id.clone(),
                                                            });
                                                            match att.kind {
                                                                SharedRecordKind::Customer => {
                                                                    act = TeamChatAction::OpenCustomer(att.record_id.clone());
                                                                }
                                                                SharedRecordKind::Invoice => {
                                                                    act = TeamChatAction::OpenInvoice {
                                                                        ref_number: att.ref_number.clone(),
                                                                        txn_id: Some(att.record_id.clone()),
                                                                    };
                                                                }
                                                                SharedRecordKind::SalesOrder => {
                                                                    act = TeamChatAction::OpenSalesOrder(att.ref_number.clone());
                                                                }
                                                                _ => {}
                                                            }
                                                        }
                                                        if att.status != HandoffStatus::Completed {
                                                            if ui.small_button("Mark Done").clicked() {
                                                                bridge.send(RpcRequest::CompleteHandoff {
                                                                    message_id: msg.id.clone(),
                                                                });
                                                            }
                                                        }
                                                    });
                                                });
                                        }
                                    });
                                ui.add_space(5.0);
                            }
                        });
                });

            ui.add_space(6.0);

            // Composer card
            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(right_w - 20.0);

                    if let Some(att) = state.prefilled_attachment.clone() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Attached: [{}] {} ({})", att.kind.label(), att.display_label, att.summary))
                                    .small()
                                    .strong()
                                    .color(pal.green_dark),
                            );
                            if ui.small_button("Clear").clicked() {
                                state.prefilled_attachment = None;
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Attach Item:").small().color(pal.text_muted));
                            for (idx, lbl) in [(0usize, "None"), (1, "Customer"), (2, "Invoice")] {
                                if ui.selectable_value(&mut state.picker_kind, idx, lbl).changed() {
                                    state.picker_idx = 0;
                                }
                            }
                            if state.picker_kind == 1 && !snap.customers.is_empty() {
                                let idx = state.picker_idx.min(snap.customers.len() - 1);
                                egui::ComboBox::from_id_salt("tc_att_cust")
                                    .selected_text(&snap.customers[idx].name)
                                    .width(240.0)
                                    .show_ui(ui, |ui| {
                                        for (i, c) in snap.customers.iter().take(40).enumerate() {
                                            ui.selectable_value(&mut state.picker_idx, i, &c.name);
                                        }
                                    });
                            } else if state.picker_kind == 2 && !snap.invoices.is_empty() {
                                let idx = state.picker_idx.min(snap.invoices.len() - 1);
                                let sel = &snap.invoices[idx];
                                egui::ComboBox::from_id_salt("tc_att_inv")
                                    .selected_text(format!("#{} - {}", sel.header.ref_number, sel.header.entity_name))
                                    .width(260.0)
                                    .show_ui(ui, |ui| {
                                        for (i, inv) in snap.invoices.iter().take(40).enumerate() {
                                            ui.selectable_value(
                                                &mut state.picker_idx,
                                                i,
                                                format!("#{} - {} ({})", inv.header.ref_number, inv.header.entity_name, inv.total),
                                            );
                                        }
                                    });
                            }
                        });
                    }

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.draft_body)
                                .desired_width((right_w - 165.0).max(220.0))
                                .hint_text("Type a message (e.g. 'Here take this client and orders...')"),
                        );
                        let enter_hit =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui
                            .add(
                                egui::Button::new(RichText::new("Send / Hand Off").strong().color(pal.on_accent))
                                    .fill(pal.green),
                            )
                            .clicked()
                            || enter_hit)
                            && !state.draft_body.trim().is_empty()
                        {
                            let att = state.prefilled_attachment.take().or_else(|| {
                                match state.picker_kind {
                                    1 => snap.customers.get(state.picker_idx).map(|c| SharedRecordRef {
                                        kind: SharedRecordKind::Customer,
                                        record_id: c.list_id.clone(),
                                        ref_number: c.list_id.clone(),
                                        display_label: c.name.clone(),
                                        summary: format!("Balance: {} | Terms: {}", c.balance, c.terms_name),
                                        status: HandoffStatus::Open,
                                        claimed_by: None,
                                    }),
                                    2 => snap.invoices.get(state.picker_idx).map(|inv| SharedRecordRef {
                                        kind: SharedRecordKind::Invoice,
                                        record_id: inv.header.txn_id.clone(),
                                        ref_number: inv.header.ref_number.clone(),
                                        display_label: format!("Invoice #{} - {}", inv.header.ref_number, inv.header.entity_name),
                                        summary: format!("Date: {} | Total: {}", inv.header.txn_date, inv.total),
                                        status: HandoffStatus::Open,
                                        claimed_by: None,
                                    }),
                                    _ => None,
                                }
                            });
                            bridge.send(RpcRequest::SendChatMessage {
                                channel: state.active_channel.clone(),
                                to_user: state.target_user.clone(),
                                body: state.draft_body.trim().to_string(),
                                attachment: att,
                            });
                            state.draft_body.clear();
                            state.picker_kind = 0;
                        }
                    });
                });
        });
    });

    act
}

use crate::client::{AppSnapshot, BackendBridge, VENDORS_PAGE};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use crate::views::OpenTab;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{Address, Money, Vendor};
use fossbooks_proto::RpcRequest;

pub struct VendorCenterState {
    pub search: String,
    pub active_only: bool,
    pub left_tab: usize, // 0 = Vendors, 1 = Transactions
    pub selected_id: Option<String>,
    pub edit_modal_open: bool,
    pub edit_draft: Vendor,
}

fn blank_vendor() -> Vendor {
    Vendor {
        list_id: String::new(),
        edit_sequence: 0,
        name: String::new(),
        company_name: String::new(),
        phone: String::new(),
        email: String::new(),
        contact: String::new(),
        address: Address::default(),
        terms_name: "Net 30".into(),
        account_number: String::new(),
        balance: Money::ZERO,
        is_1099: false,
        is_active: true,
    }
}

impl Default for VendorCenterState {
    fn default() -> Self {
        Self {
            search: String::new(),
            active_only: true,
            left_tab: 0,
            selected_id: None,
            edit_modal_open: false,
            edit_draft: blank_vendor(),
        }
    }
}

pub enum VendorAction {
    None,
    OpenTab(OpenTab),
    EnterBillFor(Box<Vendor>),
    PayBills,
}

pub fn render_vendor_center(
    ui: &mut egui::Ui,
    state: &mut VendorCenterState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> VendorAction {
    let mut act = VendorAction::None;

    if state.selected_id.is_none() {
        if let Some(first) = snap.vendors.first() {
            state.selected_id = Some(first.list_id.clone());
        }
    }

    // Classic QB Vendor Center Ribbon Toolbar
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if toolbar_btn(ui, QbIcon::Vendors, "New Vendor...", pal).clicked() {
                    state.edit_draft = blank_vendor();
                    state.edit_modal_open = true;
                }
                if toolbar_btn(ui, QbIcon::PurchaseOrders, "Create Purchase Order", pal).clicked() {
                    act = VendorAction::OpenTab(OpenTab::PurchaseOrders);
                }
                if toolbar_btn(ui, QbIcon::EnterBills, "Enter Bills...", pal).clicked() {
                    if let Some(v) = snap.vendors.iter().find(|v| Some(&v.list_id) == state.selected_id.as_ref()) {
                        act = VendorAction::EnterBillFor(Box::new(v.clone()));
                    } else {
                        act = VendorAction::OpenTab(OpenTab::Bills);
                    }
                }
                if toolbar_btn(ui, QbIcon::PayBills, "Pay Bills...", pal).clicked() {
                    act = VendorAction::PayBills;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut state.active_only, "Active Vendors");
                });
            });
        });

    ui.add_space(6.0);

    let total_w = ui.available_width();
    let total_h = ui.available_height().max(520.0);
    let left_w = (total_w * 0.29).clamp(260.0, 340.0);
    let right_w = (total_w - left_w - 8.0).max(520.0);

    ui.horizontal_top(|ui| {
        // Left Pane: Vendors / Transactions split tabs + Search + Grid
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .inner_margin(egui::Margin::same(0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.set_min_height(total_h - 6.0);

                    egui::Frame::NONE
                        .fill(pal.table_header)
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(left_w - 16.0);
                            ui.horizontal(|ui| {
                                if ui.selectable_label(state.left_tab == 0, "Vendors").clicked() {
                                    state.left_tab = 0;
                                }
                                if ui.selectable_label(state.left_tab == 1, "Transactions").clicked() {
                                    state.left_tab = 1;
                                }
                            });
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
                            let filtered: Vec<&Vendor> = snap
                                .vendors
                                .iter()
                                .filter(|v| !state.active_only || v.is_active)
                                .filter(|v| {
                                    q.is_empty()
                                        || v.name.to_ascii_lowercase().contains(&q)
                                        || v.company_name.to_ascii_lowercase().contains(&q)
                                        || v.phone.to_ascii_lowercase().contains(&q)
                                        || v.email.to_ascii_lowercase().contains(&q)
                                })
                                .collect();

                            TableBuilder::new(ui)
                                .id_salt("vc_vend_list")
                                .striped(true)
                                .min_scrolled_height(320.0)
                                .max_scroll_height((total_h - 90.0).max(320.0))
                                .column(Column::exact((left_w - 112.0).max(120.0)))
                                .column(Column::exact(88.0))
                                .header(22.0, |mut h| {
                                    h.col(|ui| {
                                        ui.strong(RichText::new("NAME").small().color(pal.domain_title));
                                    });
                                    h.col(|ui| {
                                        ui.strong(RichText::new("BALANCE").small().color(pal.domain_title));
                                    });
                                })
                                .body(|mut body| {
                                    for v in filtered {
                                        let is_sel = state.selected_id.as_deref() == Some(&v.list_id);
                                        body.row(21.0, |mut row| {
                                            row.set_selected(is_sel);
                                            row.col(|ui| {
                                                if ui.selectable_label(is_sel, &v.name).clicked() {
                                                    state.selected_id = Some(v.list_id.clone());
                                                }
                                            });
                                            row.col(|ui| {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.monospace(v.balance.to_string());
                                                    },
                                                );
                                            });
                                        });
                                    }
                                });
                        });
                });
            });

        // Right Pane: Vendor Information Card + Purchase Orders / Bills
        ui.vertical(|ui| {
            ui.set_width(right_w);
            let selected = snap
                .vendors
                .iter()
                .find(|v| Some(&v.list_id) == state.selected_id.as_ref());

            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_width(right_w);
                    egui::Frame::NONE
                        .fill(pal.form_bg)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 20.0);
                            if let Some(v) = selected {
                                ui.horizontal(|ui| {
                                    ui.heading(RichText::new(&v.name).color(pal.domain_title));
                                    if ui.small_button("Edit...").clicked() {
                                        state.edit_draft = v.clone();
                                        state.edit_modal_open = true;
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.monospace(
                                                RichText::new(format!("Balance: {}", v.balance))
                                                    .strong()
                                                    .color(pal.green_dark),
                                            );
                                        },
                                    );
                                });
                            } else {
                                ui.heading("Vendor Information");
                            }
                        });

                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 20.0);
                            if let Some(v) = selected {
                                ui.columns(3, |cols| {
                                    cols[0].label(RichText::new("Company / Contact").small().color(pal.text_muted));
                                    cols[0].label(&v.company_name);
                                    cols[0].label(format!("Contact: {}", v.contact));
                                    cols[0].label(format!("Phone: {}", v.phone));
                                    cols[0].label(format!("Email: {}", v.email));

                                    cols[1].label(RichText::new("Address").small().color(pal.text_muted));
                                    cols[1].label(v.address.to_multiline());

                                    cols[2].label(RichText::new("Purchasing Terms").small().color(pal.text_muted));
                                    cols[2].label(format!("Terms: {}", v.terms_name));
                                    cols[2].label(format!("Account #: {}", v.account_number));
                                    cols[2].label(format!(
                                        "1099 Eligible: {}",
                                        if v.is_1099 { "Yes" } else { "No" }
                                    ));
                                });
                            } else {
                                ui.label("Select a vendor on the left.");
                            }
                        });
                });

            ui.add_space(6.0);

            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_width(right_w);

                    egui::Frame::NONE
                        .fill(pal.form_bg)
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 20.0);
                            ui.strong(RichText::new("Transactions (Purchase Orders)").color(pal.domain_title));
                        });

                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 12.0);
                            let v_pos: Vec<_> = snap
                                .purchase_orders
                                .iter()
                                .filter(|po| {
                                    state
                                        .selected_id
                                        .as_deref()
                                        .map(|id| po.header.entity_id == id)
                                        .unwrap_or(true)
                                })
                                .collect();
                            let v_bills: Vec<_> = snap
                                .bills
                                .iter()
                                .filter(|b| {
                                    state
                                        .selected_id
                                        .as_deref()
                                        .map(|id| b.header.entity_id == id)
                                        .unwrap_or(true)
                                })
                                .collect();

                            TableBuilder::new(ui)
                                .id_salt("vc_txns_tbl")
                                .striped(true)
                                .min_scrolled_height(220.0)
                                .max_scroll_height((total_h - 250.0).max(220.0))
                                .column(Column::exact(108.0))
                                .column(Column::exact(84.0))
                                .column(Column::exact(86.0))
                                .column(Column::exact(130.0))
                                .column(Column::exact(95.0))
                                .column(Column::remainder().at_least(120.0))
                                .header(22.0, |mut h| {
                                    h.col(|ui| { ui.strong("Type"); });
                                    h.col(|ui| { ui.strong("Num"); });
                                    h.col(|ui| { ui.strong("Date"); });
                                    h.col(|ui| { ui.strong("Terms"); });
                                    h.col(|ui| { ui.strong("Amount"); });
                                    h.col(|ui| { ui.strong("Memo"); });
                                })
                                .body(|mut body| {
                                    for b in v_bills {
                                        body.row(20.0, |mut row| {
                                            row.col(|ui| { ui.label("Bill"); });
                                            row.col(|ui| { ui.monospace(&b.header.ref_number); });
                                            row.col(|ui| { ui.monospace(b.header.txn_date.to_string()); });
                                            row.col(|ui| { ui.label(&b.header.terms_name); });
                                            row.col(|ui| {
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.monospace(b.total.to_string());
                                                });
                                            });
                                            row.col(|ui| { ui.label(format!("{} (Due: {})", b.header.memo, b.balance_remaining)); });
                                        });
                                    }
                                    for po in v_pos {
                                        body.row(20.0, |mut row| {
                                            row.col(|ui| { ui.label("Purchase Order"); });
                                            row.col(|ui| { ui.monospace(&po.header.ref_number); });
                                            row.col(|ui| { ui.monospace(po.header.txn_date.to_string()); });
                                            row.col(|ui| { ui.label(&po.header.terms_name); });
                                            row.col(|ui| {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.monospace(po.total.to_string());
                                                    },
                                                );
                                            });
                                            row.col(|ui| { ui.label(&po.header.memo); });
                                        });
                                    }
                                });
                        });
                });
        });
    });

    if state.edit_modal_open {
        let mut open = state.edit_modal_open;
        let title = if state.edit_draft.list_id.is_empty() {
            "New Vendor"
        } else {
            "Edit Vendor"
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .default_width(460.0)
            .show(ui.ctx(), |ui| {
                egui::Grid::new("vend_edit_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("Vendor Name:");
                    ui.text_edit_singleline(&mut state.edit_draft.name);
                    ui.end_row();
                    ui.label("Company Name:");
                    ui.text_edit_singleline(&mut state.edit_draft.company_name);
                    ui.end_row();
                    ui.label("Contact / Phone:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.contact).desired_width(140.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.phone).desired_width(120.0));
                    });
                    ui.end_row();
                    ui.label("Email:");
                    ui.text_edit_singleline(&mut state.edit_draft.email);
                    ui.end_row();
                    ui.label("Address Line 1:");
                    ui.text_edit_singleline(&mut state.edit_draft.address.addr1);
                    ui.end_row();
                    ui.label("City / State / Zip:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.address.city).desired_width(120.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.address.state).desired_width(40.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.address.postal_code).desired_width(70.0));
                    });
                    ui.end_row();
                    ui.label("Terms / Account #:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.terms_name).desired_width(100.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.account_number).desired_width(110.0));
                    });
                    ui.end_row();
                    ui.label("Flags:");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut state.edit_draft.is_1099, "1099 Eligible");
                        ui.checkbox(&mut state.edit_draft.is_active, "Active");
                    });
                    ui.end_row();
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Save Vendor").color(pal.on_accent)).fill(pal.green))
                        .clicked()
                        && !state.edit_draft.name.trim().is_empty()
                    {
                        let mut v = state.edit_draft.clone();
                        if v.company_name.is_empty() {
                            v.company_name = v.name.clone();
                        }
                        bridge.send(RpcRequest::SaveVendor(v));
                        bridge.send(RpcRequest::ListVendors(VENDORS_PAGE));
                        state.edit_modal_open = false;
                    }
                    if ui.button("Cancel").clicked() {
                        state.edit_modal_open = false;
                    }
                });
            });
        if !open {
            state.edit_modal_open = false;
        }
    }

    act
}

fn toolbar_btn(ui: &mut egui::Ui, icon: QbIcon, text: &str, pal: &QbPalette) -> egui::Response {
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::new(15.0, 15.0), Sense::hover());
                paint_icon(ui.painter(), ir, icon, pal.is_dark);
                ui.label(RichText::new(text).size(11.5).color(pal.text));
            })
        })
        .response
        .interact(Sense::click())
}

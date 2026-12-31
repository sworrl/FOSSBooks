use crate::client::{AppSnapshot, BackendBridge, TXNS_PAGE};
use crate::theme::QbPalette;
use chrono::Utc;
use egui::{RichText, Stroke};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{Address, LineItem, Money, PurchaseOrder, TxnHeader, TxnKind};
use fossbooks_proto::RpcRequest;

pub struct PurchaseOrderState {
    pub selected_idx: usize,
    pub vendor_id: String,
    pub vendor_name: String,
    pub po_number: String,
    pub item_id: String,
    pub qty: String,
    pub cost: String,
    pub memo: String,
}

impl Default for PurchaseOrderState {
    fn default() -> Self {
        Self {
            selected_idx: 0,
            vendor_id: String::new(),
            vendor_name: String::new(),
            po_number: "PO-5519".into(),
            item_id: String::new(),
            qty: "60".into(),
            cost: "19.80".into(),
            memo: String::new(),
        }
    }
}

pub enum PurchaseOrderAction {
    None,
    PrintPreview(PurchaseOrder),
    ReceiveToBill(PurchaseOrder),
}

pub fn render_purchase_orders(
    ui: &mut egui::Ui,
    state: &mut PurchaseOrderState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> PurchaseOrderAction {
    let mut act = PurchaseOrderAction::None;
    if state.vendor_id.is_empty() {
        if let Some(v) = snap.vendors.first() {
            state.vendor_id = v.list_id.clone();
            state.vendor_name = v.name.clone();
        }
    }
    if state.item_id.is_empty() {
        if let Some(it) = snap.items.first() {
            state.item_id = it.list_id.clone();
            state.cost = it.purchase_cost.to_plain_string();
        }
    }

    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("PURCHASE ORDERS (Vendor Procurement)")
                        .strong()
                        .color(pal.domain_title),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refresh POs").clicked() {
                        bridge.send(RpcRequest::ListPurchaseOrders(TXNS_PAGE));
                    }
                    if let Some(po) = snap.purchase_orders.get(state.selected_idx).or_else(|| snap.purchase_orders.first()) {
                        if ui.button("Print PO...").clicked() {
                            act = PurchaseOrderAction::PrintPreview(po.clone());
                        }
                        if ui
                            .add(egui::Button::new(RichText::new("Receive Inventory / Enter Bill").color(pal.on_accent)).fill(pal.green))
                            .clicked()
                        {
                            act = PurchaseOrderAction::ReceiveToBill(po.clone());
                        }
                    }
                });
            });
        });

    ui.add_space(6.0);

    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(pal.table_header)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(RichText::new("OPEN PURCHASE ORDERS").small().color(pal.domain_title));
                });
            egui::Frame::NONE
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    TableBuilder::new(ui)
                        .id_salt("po_tbl")
                        .striped(true)
                        .column(Column::exact(95.0))
                        .column(Column::exact(90.0))
                        .column(Column::exact(220.0))
                        .column(Column::exact(105.0))
                        .column(Column::remainder().at_least(120.0))
                        .header(22.0, |mut h| {
                            h.col(|ui| { ui.strong("PO #"); });
                            h.col(|ui| { ui.strong("Date"); });
                            h.col(|ui| { ui.strong("Vendor"); });
                            h.col(|ui| { ui.strong("Total"); });
                            h.col(|ui| { ui.strong("Memo"); });
                        })
                        .body(|mut body| {
                            for (idx, po) in snap.purchase_orders.iter().enumerate() {
                                let sel = state.selected_idx == idx;
                                body.row(20.0, |mut row| {
                                    row.set_selected(sel);
                                    row.col(|ui| {
                                        if ui.selectable_label(sel, &po.header.ref_number).clicked() {
                                            state.selected_idx = idx;
                                        }
                                    });
                                    row.col(|ui| { ui.monospace(po.header.txn_date.to_string()); });
                                    row.col(|ui| { ui.label(&po.header.entity_name); });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(po.total.to_string());
                                        });
                                    });
                                    row.col(|ui| { ui.label(&po.header.memo); });
                                });
                            }
                        });
                });
        });

    ui.add_space(8.0);
    egui::Frame::NONE
        .fill(pal.form_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("NEW PURCHASE ORDER")
                            .size(16.0)
                            .strong()
                            .color(pal.domain_title),
                    );
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("VENDOR").small().color(pal.domain_title));
                        egui::ComboBox::from_id_salt("po_vend_combo")
                            .selected_text(&state.vendor_name)
                            .width(220.0)
                            .show_ui(ui, |ui| {
                                for v in &snap.vendors {
                                    if ui.selectable_label(state.vendor_id == v.list_id, &v.name).clicked() {
                                        state.vendor_id = v.list_id.clone();
                                        state.vendor_name = v.name.clone();
                                    }
                                }
                            });
                        ui.strong(RichText::new("P.O. NO.").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.po_number).desired_width(90.0));
                        ui.strong(RichText::new("MEMO").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.memo).desired_width(180.0));
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("ITEM").small().color(pal.domain_title));
                        let sel_name = snap
                            .items
                            .iter()
                            .find(|i| i.list_id == state.item_id)
                            .map(|i| i.name.as_str())
                            .unwrap_or("Select...");
                        egui::ComboBox::from_id_salt("po_item_combo")
                            .selected_text(sel_name)
                            .width(180.0)
                            .show_ui(ui, |ui| {
                                for it in &snap.items {
                                    if ui.selectable_label(state.item_id == it.list_id, &it.name).clicked() {
                                        state.item_id = it.list_id.clone();
                                        state.cost = it.purchase_cost.to_plain_string();
                                    }
                                }
                            });
                        ui.strong(RichText::new("QTY").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.qty).desired_width(55.0));
                        ui.strong(RichText::new("COST ($)").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.cost).desired_width(75.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Save Purchase Order").color(pal.on_accent))
                                        .fill(pal.green),
                                )
                                .clicked()
                            {
                                if let (Some(v), Some(it)) = (
                                    snap.vendors.iter().find(|v| v.list_id == state.vendor_id),
                                    snap.items.iter().find(|i| i.list_id == state.item_id),
                                ) {
                                    let q_m = ((state.qty.trim().parse::<f64>().unwrap_or(1.0)) * 1000.0).round() as i64;
                                    let r = Money::from_str_dollars(&state.cost).unwrap_or(it.purchase_cost);
                                    let amt = r.mul_qty_millis(q_m).unwrap_or(Money::ZERO);
                                    let now = Utc::now();
                                    let po = PurchaseOrder {
                                        header: TxnHeader {
                                            txn_id: String::new(),
                                            edit_sequence: 0,
                                            kind: TxnKind::PurchaseOrder,
                                            ref_number: state.po_number.clone(),
                                            txn_date: now.date_naive(),
                                            due_date: None,
                                            ship_date: None,
                                            entity_id: v.list_id.clone(),
                                            entity_name: v.name.clone(),
                                            account_id: String::new(),
                                            class_name: "Wholesale".into(),
                                            po_number: state.po_number.clone(),
                                            terms_name: v.terms_name.clone(),
                                            sales_rep: String::new(),
                                            ship_via: "LTL Reefer".into(),
                                            fob: "".into(),
                                            memo: state.memo.clone(),
                                            created_at: now,
                                            updated_at: now,
                                            is_closed: false,
                                        },
                                        vendor_address: v.address.clone(),
                                        ship_to_address: Address::default(),
                                        lines: vec![LineItem {
                                            line_id: "po-l1".into(),
                                            item_id: it.list_id.clone(),
                                            item_name: it.name.clone(),
                                            description: it.purchase_desc.clone(),
                                            qty_millis: q_m,
                                            uom: it.uom.clone(),
                                            rate: r,
                                            amount: amt,
                                            taxable: false,
                                            lot_number: String::new(),
                                            site_name: snap
                                                .sites
                                                .first()
                                                .map(|s| s.name.clone())
                                                .unwrap_or_default(),
                                            invoiced_qty_millis: 0,
                                            class_name: "Wholesale".into(),
                                        }],
                                        total: amt,
                                        is_received_full: false,
                                    };
                                    bridge.send(RpcRequest::SavePurchaseOrder(po));
                                    bridge.send(RpcRequest::ListPurchaseOrders(TXNS_PAGE));
                                    bridge.send(RpcRequest::GetMetrics);
                                }
                            }
                        });
                    });
                });
        });
    act
}

use crate::client::{AppSnapshot, BackendBridge, TXNS_PAGE};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use crate::views::invoice_form::{DraftLine, InvoiceFormState};
use chrono::Utc;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{
    HandoffStatus, LineItem, Money, SalesOrder, SharedRecordKind, SharedRecordRef, TxnHeader,
    TxnKind,
};
use fossbooks_proto::RpcRequest;

pub struct SalesOrderState {
    pub selected_idx: usize,
    pub customer_id: String,
    pub customer_name: String,
    pub so_number: String,
    pub po_number: String,
    pub item_id: String,
    pub qty: String,
    pub rate: String,
    pub memo: String,
}

impl Default for SalesOrderState {
    fn default() -> Self {
        Self {
            selected_idx: 0,
            customer_id: String::new(),
            customer_name: String::new(),
            so_number: "SO-10413".into(),
            po_number: String::new(),
            item_id: String::new(),
            qty: "10".into(),
            rate: "26.50".into(),
            memo: String::new(),
        }
    }
}

pub enum SalesOrderAction {
    None,
    ConvertToInvoice(InvoiceFormState),
    PrintPreview(fossbooks_core::SalesOrder),
    PrintPickList {
        so: fossbooks_core::SalesOrder,
        hide_prices: bool,
    },
    HandOff(SharedRecordRef),
}

pub fn render_sales_orders(
    ui: &mut egui::Ui,
    state: &mut SalesOrderState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> SalesOrderAction {
    let mut act = SalesOrderAction::None;

    if !snap.sales_orders.is_empty() && state.selected_idx >= snap.sales_orders.len() {
        state.selected_idx = 0;
    }

    if state.customer_id.is_empty() {
        if let Some(c) = snap.customers.first() {
            state.customer_id = c.list_id.clone();
            state.customer_name = c.name.clone();
        }
    }
    if state.item_id.is_empty() {
        if let Some(it) = snap.items.first() {
            state.item_id = it.list_id.clone();
            state.rate = it.sales_price.to_plain_string();
        }
    }

    // Classic QB Sales Order Ribbon
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(so) = snap.sales_orders.get(state.selected_idx) {
                    let resp = egui::Frame::NONE
                        .fill(pal.green)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (ir, _) = ui.allocate_exact_size(Vec2::new(15.0, 15.0), Sense::hover());
                                paint_icon(ui.painter(), ir, QbIcon::Invoice, true);
                                ui.label(
                                    RichText::new("Create Invoice from Selected SO")
                                        .strong()
                                        .size(11.5)
                                        .color(pal.on_accent),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        let inv = InvoiceFormState {
                            customer_id: so.header.entity_id.clone(),
                            customer_name: so.header.entity_name.clone(),
                            bill_to: so.bill_address.to_multiline(),
                            ship_to: so.ship_address.to_multiline(),
                            po_number: so.header.po_number.clone(),
                            terms_name: so.header.terms_name.clone(),
                            sales_rep: so.header.sales_rep.clone(),
                            memo: format!("From {}", so.header.ref_number),
                            source_sales_order_id: Some(so.header.txn_id.clone()),
                            lines: so
                                .lines
                                .iter()
                                .map(|l| DraftLine {
                                    item_id: l.item_id.clone(),
                                    item_name: l.item_name.clone(),
                                    description: l.description.clone(),
                                    qty: format!("{}", ((l.qty_millis - l.invoiced_qty_millis).max(0) as f64) / 1000.0),
                                    uom: l.uom.clone(),
                                    rate: l.rate.to_plain_string(),
                                    lot_number: l.lot_number.clone(),
                                    site_name: l.site_name.clone(),
                                    taxable: l.taxable,
                                })
                                .collect(),
                            ..InvoiceFormState::default()
                        };
                        act = SalesOrderAction::ConvertToInvoice(inv);
                    }
                    if ui.button("Print SO...").clicked() {
                        act = SalesOrderAction::PrintPreview(so.clone());
                    }
                    if ui.button("Pick List...").clicked() {
                        act = SalesOrderAction::PrintPickList {
                            so: so.clone(),
                            hide_prices: false,
                        };
                    }
                    if ui.button("Packing Slip...").clicked() {
                        act = SalesOrderAction::PrintPickList {
                            so: so.clone(),
                            hide_prices: true,
                        };
                    }
                    if ui.button("Hand Off SO...").clicked() {
                        act = SalesOrderAction::HandOff(SharedRecordRef {
                            kind: SharedRecordKind::SalesOrder,
                            record_id: so.header.txn_id.clone(),
                            ref_number: so.header.ref_number.clone(),
                            display_label: format!("SO #{} - {}", so.header.ref_number, so.header.entity_name),
                            summary: format!("Total: {} | PO: {}", so.total, so.header.po_number),
                            status: HandoffStatus::Open,
                            claimed_by: None,
                        });
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new("SALES ORDER (Wholesale Fulfillment & Backorders)")
                            .strong()
                            .color(pal.domain_title),
                    );
                });
            });
        });

    ui.add_space(6.0);

    // Open Sales Orders table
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
                    ui.strong(RichText::new("OPEN SALES ORDERS").small().color(pal.domain_title));
                });
            egui::Frame::NONE
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    TableBuilder::new(ui)
                        .id_salt("so_list_tbl")
                        .striped(true)
                        .column(Column::exact(95.0))
                        .column(Column::exact(90.0))
                        .column(Column::exact(220.0))
                        .column(Column::exact(105.0))
                        .column(Column::exact(100.0))
                        .column(Column::remainder().at_least(120.0))
                        .header(22.0, |mut h| {
                            h.col(|ui| { ui.strong("SO #"); });
                            h.col(|ui| { ui.strong("Date"); });
                            h.col(|ui| { ui.strong("Customer"); });
                            h.col(|ui| { ui.strong("P.O. #"); });
                            h.col(|ui| { ui.strong("Total"); });
                            h.col(|ui| { ui.strong("Memo"); });
                        })
                        .body(|mut body| {
                            for (idx, so) in snap.sales_orders.iter().enumerate() {
                                let sel = state.selected_idx == idx;
                                body.row(20.0, |mut row| {
                                    row.set_selected(sel);
                                    row.col(|ui| {
                                        if ui.selectable_label(sel, &so.header.ref_number).clicked() {
                                            state.selected_idx = idx;
                                        }
                                    });
                                    row.col(|ui| { ui.monospace(so.header.txn_date.to_string()); });
                                    row.col(|ui| { ui.label(&so.header.entity_name); });
                                    row.col(|ui| { ui.label(&so.header.po_number); });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(so.total.to_string());
                                        });
                                    });
                                    row.col(|ui| { ui.label(&so.header.memo); });
                                });
                            }
                        });
                });
        });

    ui.add_space(8.0);

    // Classic Paper Form Entry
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
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("NEW SALES ORDER")
                                .size(16.0)
                                .strong()
                                .color(pal.domain_title),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label("Non-Posting Backorder");
                        });
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("CUSTOMER:JOB").small().color(pal.domain_title));
                        egui::ComboBox::from_id_salt("so_cust_combo")
                            .selected_text(&state.customer_name)
                            .width(220.0)
                            .show_ui(ui, |ui| {
                                for c in &snap.customers {
                                    if ui.selectable_label(state.customer_id == c.list_id, &c.name).clicked() {
                                        state.customer_id = c.list_id.clone();
                                        state.customer_name = c.name.clone();
                                    }
                                }
                            });
                        ui.strong(RichText::new("S.O. NO.").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.so_number).desired_width(90.0));
                        ui.strong(RichText::new("P.O. #").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.po_number).desired_width(90.0));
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
                        egui::ComboBox::from_id_salt("so_item_combo")
                            .selected_text(sel_name)
                            .width(180.0)
                            .show_ui(ui, |ui| {
                                for it in &snap.items {
                                    if ui.selectable_label(state.item_id == it.list_id, &it.name).clicked() {
                                        state.item_id = it.list_id.clone();
                                        state.rate = it.sales_price.to_plain_string();
                                    }
                                }
                            });
                        ui.strong(RichText::new("QTY").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.qty).desired_width(55.0));
                        ui.strong(RichText::new("RATE").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.rate).desired_width(75.0));
                        ui.strong(RichText::new("MEMO").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.memo).desired_width(150.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new("Save Sales Order").color(pal.on_accent)).fill(pal.green))
                                .clicked()
                            {
                                if let (Some(c), Some(it)) = (
                                    snap.customers.iter().find(|c| c.list_id == state.customer_id),
                                    snap.items.iter().find(|i| i.list_id == state.item_id),
                                ) {
                                    let q_m = ((state.qty.trim().parse::<f64>().unwrap_or(1.0)) * 1000.0).round() as i64;
                                    let r = Money::from_str_dollars(&state.rate).unwrap_or(it.sales_price);
                                    let amt = r.mul_qty_millis(q_m).unwrap_or(Money::ZERO);
                                    let now = Utc::now();
                                    let so = SalesOrder {
                                        header: TxnHeader {
                                            txn_id: String::new(),
                                            edit_sequence: 0,
                                            kind: TxnKind::SalesOrder,
                                            ref_number: state.so_number.clone(),
                                            txn_date: now.date_naive(),
                                            due_date: None,
                                            ship_date: None,
                                            entity_id: c.list_id.clone(),
                                            entity_name: c.name.clone(),
                                            account_id: String::new(),
                                            class_name: "Wholesale".into(),
                                            po_number: state.po_number.clone(),
                                            terms_name: c.terms_name.clone(),
                                            sales_rep: c.sales_rep.clone(),
                                            ship_via: String::new(),
                                            fob: String::new(),
                                            memo: state.memo.clone(),
                                            created_at: now,
                                            updated_at: now,
                                            is_closed: false,
                                        },
                                        bill_address: c.bill_address.clone(),
                                        ship_address: c.ship_address.clone(),
                                        lines: vec![LineItem {
                                            line_id: "so-l1".into(),
                                            item_id: it.list_id.clone(),
                                            item_name: it.name.clone(),
                                            description: it.sales_desc.clone(),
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
                                        subtotal: amt,
                                        tax_amount: Money::ZERO,
                                        total: amt,
                                        is_manually_closed: false,
                                    };
                                    bridge.send(RpcRequest::SaveSalesOrder(so));
                                    bridge.send(RpcRequest::ListSalesOrders(TXNS_PAGE));
                                    bridge.send(RpcRequest::GetMetrics);
                                }
                            }
                        });
                    });
                });
        });

    act
}

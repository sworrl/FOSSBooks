use crate::client::{AppSnapshot, BackendBridge};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use chrono::Utc;
use egui::{RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{
    AccountType, Customer, Invoice, Money, PaymentApplication, ReceivePayment, TxnHeader, TxnKind,
};
use fossbooks_proto::RpcRequest;
use std::collections::BTreeMap;

pub struct ReceivePaymentsState {
    pub customer_id: String,
    pub customer_name: String,
    pub date_str: String,
    pub amount_str: String,
    pub payment_method: String,
    pub ref_number: String,
    pub deposit_to_id: String,
    pub memo: String,
    pub applied_map: BTreeMap<String, String>,
}

impl Default for ReceivePaymentsState {
    fn default() -> Self {
        Self {
            customer_id: String::new(),
            customer_name: String::new(),
            date_str: Utc::now().date_naive().to_string(),
            amount_str: "0.00".into(),
            payment_method: "Check".into(),
            ref_number: "CHK-1001".into(),
            deposit_to_id: "acct-undeposited".into(),
            memo: "Customer Payment".into(),
            applied_map: BTreeMap::new(),
        }
    }
}

impl ReceivePaymentsState {
    pub fn prefill_customer(&mut self, c: &Customer, snap: &AppSnapshot) {
        self.customer_id = c.list_id.clone();
        self.customer_name = c.name.clone();
        self.amount_str = c.balance.to_plain_string();
        self.applied_map.clear();
        self.auto_apply(snap);
    }

    pub fn auto_apply(&mut self, snap: &AppSnapshot) {
        self.applied_map.clear();
        let mut avail = Money::from_str_dollars(&self.amount_str)
            .map(|m| m.cents().max(0))
            .unwrap_or(0);
        let mut open: Vec<&Invoice> = snap
            .invoices
            .iter()
            .filter(|i| {
                (i.header.entity_id == self.customer_id
                    || i.header.entity_name.eq_ignore_ascii_case(&self.customer_name))
                    && (i.balance_remaining.cents() > 0 || !i.header.is_closed)
            })
            .collect();
        open.sort_by(|a, b| a.header.txn_date.cmp(&b.header.txn_date));
        for inv in open {
            if avail <= 0 {
                break;
            }
            let due = if inv.balance_remaining.cents() > 0 {
                inv.balance_remaining.cents()
            } else {
                inv.total.cents()
            };
            let take = due.min(avail);
            if take > 0 {
                self.applied_map
                    .insert(inv.header.txn_id.clone(), Money(take).to_plain_string());
                avail -= take;
            }
        }
    }
}

pub enum ReceivePaymentsAction {
    None,
    CloseTab,
}

pub fn render_receive_payments(
    ui: &mut egui::Ui,
    state: &mut ReceivePaymentsState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> ReceivePaymentsAction {
    let mut act = ReceivePaymentsAction::None;

    if state.customer_id.is_empty() {
        if let Some(c) = snap
            .customers
            .iter()
            .find(|c| c.balance.cents() > 0)
            .or_else(|| snap.customers.first())
            .cloned()
        {
            state.prefill_customer(&c, snap);
        }
    }

    // Ribbon
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), ir, QbIcon::ReceivePayments, pal.is_dark);
                ui.strong(RichText::new("RECEIVE PAYMENTS").color(pal.domain_title));
                ui.separator();
                if ui.button("Auto-Apply (Oldest First)").clicked() {
                    state.auto_apply(snap);
                }
                if ui.button("Clear Applied").clicked() {
                    state.applied_map.clear();
                }
            });
        });

    ui.add_space(6.0);

    // Classic QB Payment Form Header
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
                        ui.label(RichText::new("CUSTOMER PAYMENT").size(16.0).strong().color(pal.domain_title));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(c) = snap.customers.iter().find(|c| c.list_id == state.customer_id) {
                                ui.monospace(RichText::new(format!("Customer Balance: {}", c.balance)).strong().color(pal.green_dark));
                            }
                        });
                    });
                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("RECEIVED FROM").small().color(pal.domain_title));
                        let prev_id = state.customer_id.clone();
                        egui::ComboBox::from_id_salt("rp_cust_combo")
                            .selected_text(&state.customer_name)
                            .width(250.0)
                            .show_ui(ui, |ui| {
                                for c in snap.customers.iter().take(200) {
                                    let lbl = format!("{} ({})", c.name, c.balance);
                                    if ui.selectable_label(state.customer_id == c.list_id, lbl).clicked() {
                                        state.customer_id = c.list_id.clone();
                                        state.customer_name = c.name.clone();
                                        state.amount_str = c.balance.to_plain_string();
                                    }
                                }
                            });
                        if state.customer_id != prev_id {
                            state.auto_apply(snap);
                        }

                        ui.strong(RichText::new("PAYMENT AMOUNT ($)").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.amount_str).desired_width(95.0));

                        ui.strong(RichText::new("DATE").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.date_str).desired_width(90.0));
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("METHOD").small().color(pal.domain_title));
                        egui::ComboBox::from_id_salt("rp_method_combo")
                            .selected_text(&state.payment_method)
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for m in ["Check", "ACH / Wire", "Cash", "Credit Card", "E-Check"] {
                                    if ui.selectable_label(state.payment_method == m, m).clicked() {
                                        state.payment_method = m.into();
                                    }
                                }
                            });

                        ui.strong(RichText::new("REF / CHECK #").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.ref_number).desired_width(95.0));

                        ui.strong(RichText::new("DEPOSIT TO").small().color(pal.domain_title));
                        let dep_name = snap
                            .accounts
                            .iter()
                            .find(|a| a.list_id == state.deposit_to_id)
                            .map(|a| a.name.as_str())
                            .unwrap_or("Undeposited Funds");
                        egui::ComboBox::from_id_salt("rp_dep_combo")
                            .selected_text(dep_name)
                            .width(200.0)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(state.deposit_to_id == "acct-undeposited", "Undeposited Funds").clicked() {
                                    state.deposit_to_id = "acct-undeposited".into();
                                }
                                for a in snap.accounts.iter().filter(|a| matches!(a.account_type, AccountType::Bank | AccountType::OtherCurrentAsset)) {
                                    if ui.selectable_label(state.deposit_to_id == a.list_id, &a.name).clicked() {
                                        state.deposit_to_id = a.list_id.clone();
                                    }
                                }
                            });

                        ui.strong(RichText::new("MEMO").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.memo).desired_width(170.0));
                    });
                });
        });

    ui.add_space(6.0);

    // Open Invoices to Apply Grid
    let open_invs: Vec<&Invoice> = snap
        .invoices
        .iter()
        .filter(|i| {
            (i.header.entity_id == state.customer_id
                || i.header.entity_name.eq_ignore_ascii_case(&state.customer_name))
                && (i.balance_remaining.cents() > 0 || !i.header.is_closed)
        })
        .collect();

    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(pal.table_header)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(RichText::new(format!("OPEN INVOICES FOR {} ({})", state.customer_name, open_invs.len())).small().color(pal.domain_title));
                });

            egui::Frame::NONE
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    TableBuilder::new(ui)
                        .id_salt("rp_open_inv_tbl")
                        .striped(true)
                        .min_scrolled_height(210.0)
                        .max_scroll_height(320.0)
                        .column(Column::exact(48.0))
                        .column(Column::exact(92.0))
                        .column(Column::exact(105.0))
                        .column(Column::exact(105.0))
                        .column(Column::exact(105.0))
                        .column(Column::remainder().at_least(120.0))
                        .header(22.0, |mut h| {
                            h.col(|ui| { ui.strong("Apply"); });
                            h.col(|ui| { ui.strong("Date"); });
                            h.col(|ui| { ui.strong("Invoice #"); });
                            h.col(|ui| { ui.strong("Orig. Amt"); });
                            h.col(|ui| { ui.strong("Amt. Due"); });
                            h.col(|ui| { ui.strong("Payment"); });
                        })
                        .body(|mut body| {
                            for inv in &open_invs {
                                let tid = &inv.header.txn_id;
                                let due = if inv.balance_remaining.cents() > 0 {
                                    inv.balance_remaining
                                } else {
                                    inv.total
                                };
                                let mut checked = state.applied_map.contains_key(tid);
                                body.row(22.0, |mut row| {
                                    row.col(|ui| {
                                        if ui.checkbox(&mut checked, "").changed() {
                                            if checked {
                                                state.applied_map.insert(tid.clone(), due.to_plain_string());
                                            } else {
                                                state.applied_map.remove(tid);
                                            }
                                        }
                                    });
                                    row.col(|ui| { ui.monospace(inv.header.txn_date.to_string()); });
                                    row.col(|ui| { ui.monospace(&inv.header.ref_number); });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(inv.total.to_string());
                                        });
                                    });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(due.to_string());
                                        });
                                    });
                                    row.col(|ui| {
                                        let slot = state.applied_map.entry(tid.clone()).or_default();
                                        let r = ui.add(egui::TextEdit::singleline(slot).desired_width(95.0));
                                        if r.changed() && slot.trim().is_empty() {
                                            state.applied_map.remove(tid);
                                        }
                                    });
                                });
                            }
                        });
                });
        });

    ui.add_space(6.0);

    // Totals & Save Actions
    let pmt_total = Money::from_str_dollars(&state.amount_str).unwrap_or(Money::ZERO);
    let applied_cents: i64 = state
        .applied_map
        .values()
        .filter_map(|s| Money::from_str_dollars(s).ok())
        .map(|m| m.cents().max(0))
        .sum();
    let unused_cents = (pmt_total.cents() - applied_cents).max(0);

    let build_pmt = |s: &ReceivePaymentsState| -> Option<ReceivePayment> {
        let amt = Money::from_str_dollars(&s.amount_str).ok()?;
        if amt.cents() <= 0 {
            return None;
        }
        let date = chrono::NaiveDate::parse_from_str(s.date_str.trim(), "%Y-%m-%d")
            .unwrap_or_else(|_| Utc::now().date_naive());
        let now = Utc::now();
        let mut applied = Vec::new();
        for (tid, amt_str) in &s.applied_map {
            if let Ok(a) = Money::from_str_dollars(amt_str) {
                if a.cents() > 0 {
                    let ref_no = snap
                        .invoices
                        .iter()
                        .find(|i| &i.header.txn_id == tid)
                        .map(|i| i.header.ref_number.clone())
                        .unwrap_or_default();
                    applied.push(PaymentApplication {
                        invoice_txn_id: tid.clone(),
                        invoice_ref: ref_no,
                        amount: a,
                    });
                }
            }
        }
        Some(ReceivePayment {
            header: TxnHeader {
                txn_id: String::new(),
                edit_sequence: 0,
                kind: TxnKind::ReceivePayment,
                ref_number: s.ref_number.clone(),
                txn_date: date,
                due_date: None,
                ship_date: None,
                entity_id: s.customer_id.clone(),
                entity_name: s.customer_name.clone(),
                account_id: s.deposit_to_id.clone(),
                class_name: String::new(),
                po_number: String::new(),
                terms_name: String::new(),
                sales_rep: String::new(),
                ship_via: String::new(),
                fob: String::new(),
                memo: s.memo.clone(),
                created_at: now,
                updated_at: now,
                is_closed: true,
            },
            payment_method: s.payment_method.clone(),
            deposit_to_account_id: s.deposit_to_id.clone(),
            total_amount: amt,
            applied,
            unused_credit: Money(unused_cents),
        })
    };

    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.monospace(format!("Payment Amount: {pmt_total}"));
                ui.separator();
                ui.monospace(RichText::new(format!("Applied to Invoices: {}", Money(applied_cents))).color(pal.green_dark));
                ui.separator();
                ui.monospace(format!("Unused Credit: {}", Money(unused_cents)));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Save & Close").strong().color(pal.on_accent)).fill(pal.green))
                        .clicked()
                    {
                        if let Some(pmt) = build_pmt(state) {
                            bridge.send(RpcRequest::PostReceivePayment(pmt));
                            bridge.send(RpcRequest::ListCustomers(Default::default()));
                            bridge.send(RpcRequest::ListInvoices(Default::default()));
                            bridge.send(RpcRequest::ListAccounts);
                            act = ReceivePaymentsAction::CloseTab;
                        }
                    }
                    if ui.button("Save & New").clicked() {
                        if let Some(pmt) = build_pmt(state) {
                            bridge.send(RpcRequest::PostReceivePayment(pmt));
                            bridge.send(RpcRequest::ListCustomers(Default::default()));
                            bridge.send(RpcRequest::ListInvoices(Default::default()));
                            bridge.send(RpcRequest::ListAccounts);
                            state.applied_map.clear();
                            state.amount_str = "0.00".into();
                        }
                    }
                });
            });
        });

    act
}

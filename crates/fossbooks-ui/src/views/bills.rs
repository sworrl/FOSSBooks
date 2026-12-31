use crate::client::{AppSnapshot, BackendBridge, TXNS_PAGE, VENDORS_PAGE};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use chrono::{Duration, Utc};
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{
    AccountType, Bill, BillPayment, BillPaymentLine, ExpenseLine, LineItem, Money, PurchaseOrder,
    TxnHeader, TxnKind, Vendor,
};
use fossbooks_proto::RpcRequest;
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct BillExpenseDraft {
    pub account_id: String,
    pub account_name: String,
    pub amount_str: String,
    pub memo: String,
}

#[derive(Clone)]
pub struct BillItemDraft {
    pub item_id: String,
    pub item_name: String,
    pub description: String,
    pub qty_str: String,
    pub cost_str: String,
    pub uom: String,
}

pub struct BillsState {
    pub active_subtab: usize, // 0 = Enter Bills, 1 = Pay Bills
    pub line_tab: usize,      // 0 = Expenses, 1 = Items
    pub vendor_id: String,
    pub vendor_name: String,
    pub bill_no: String,
    pub date_str: String,
    pub due_date_str: String,
    pub terms_name: String,
    pub ap_account_id: String,
    pub memo: String,
    pub source_po_id: Option<String>,
    pub expense_rows: Vec<BillExpenseDraft>,
    pub item_rows: Vec<BillItemDraft>,
    // Pay Bills state
    pub selected_bills: BTreeMap<String, String>,
    pub pay_from_account_id: String,
    pub payment_method: String,
    pub pay_date_str: String,
    pub starting_check_no: String,
}

impl Default for BillsState {
    fn default() -> Self {
        let today = Utc::now().date_naive();
        Self {
            active_subtab: 0,
            line_tab: 0,
            vendor_id: String::new(),
            vendor_name: String::new(),
            bill_no: "BILL-1001".into(),
            date_str: today.to_string(),
            due_date_str: (today + Duration::days(30)).to_string(),
            terms_name: "Net 30".into(),
            ap_account_id: "acct-ap".into(),
            memo: String::new(),
            source_po_id: None,
            expense_rows: vec![
                BillExpenseDraft {
                    account_id: String::new(),
                    account_name: String::new(),
                    amount_str: "0.00".into(),
                    memo: String::new(),
                },
                BillExpenseDraft {
                    account_id: String::new(),
                    account_name: String::new(),
                    amount_str: "0.00".into(),
                    memo: String::new(),
                },
            ],
            item_rows: vec![BillItemDraft {
                item_id: String::new(),
                item_name: String::new(),
                description: String::new(),
                qty_str: "1".into(),
                cost_str: "0.00".into(),
                uom: "Case".into(),
            }],
            selected_bills: BTreeMap::new(),
            pay_from_account_id: String::new(),
            payment_method: "Check".into(),
            pay_date_str: today.to_string(),
            starting_check_no: "5001".into(),
        }
    }
}

impl BillsState {
    pub fn prefill_vendor(&mut self, v: &Vendor) {
        self.active_subtab = 0;
        self.vendor_id = v.list_id.clone();
        self.vendor_name = v.name.clone();
        if !v.terms_name.is_empty() {
            self.terms_name = v.terms_name.clone();
        }
    }

    pub fn load_from_po(&mut self, po: &PurchaseOrder) {
        self.active_subtab = 0;
        self.line_tab = 1;
        self.vendor_id = po.header.entity_id.clone();
        self.vendor_name = po.header.entity_name.clone();
        self.bill_no = format!("BILL-{}", po.header.ref_number);
        self.source_po_id = Some(po.header.txn_id.clone());
        self.memo = format!("Received against PO #{}", po.header.ref_number);
        self.item_rows = po
            .lines
            .iter()
            .map(|l| BillItemDraft {
                item_id: l.item_id.clone(),
                item_name: l.item_name.clone(),
                description: l.description.clone(),
                qty_str: format!("{:.2}", l.qty_millis as f64 / 1000.0),
                cost_str: l.rate.to_plain_string(),
                uom: l.uom.clone(),
            })
            .collect();
        if self.item_rows.is_empty() {
            self.item_rows.push(BillItemDraft {
                item_id: String::new(),
                item_name: String::new(),
                description: String::new(),
                qty_str: "1".into(),
                cost_str: "0.00".into(),
                uom: "Case".into(),
            });
        }
    }
}

pub fn render_bills(
    ui: &mut egui::Ui,
    state: &mut BillsState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) {
    if state.vendor_id.is_empty() {
        if let Some(v) = snap.vendors.first() {
            state.vendor_id = v.list_id.clone();
            state.vendor_name = v.name.clone();
        }
    }
    if state.pay_from_account_id.is_empty() {
        if let Some(a) = snap.accounts.iter().find(|a| a.account_type == AccountType::Bank) {
            state.pay_from_account_id = a.list_id.clone();
        }
    }
    if let Some(ap) = snap.accounts.iter().find(|a| a.account_type == AccountType::AccountsPayable) {
        if state.ap_account_id == "acct-ap" && !snap.accounts.iter().any(|x| x.list_id == "acct-ap") {
            state.ap_account_id = ap.list_id.clone();
        }
    }

    // Subtab switcher ribbon
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (idx, lbl, ic) in [
                    (0usize, "Enter Bills / Receive against PO", QbIcon::EnterBills),
                    (1usize, "Pay Bills", QbIcon::PayBills),
                ] {
                    let active = state.active_subtab == idx;
                    let resp = egui::Frame::NONE
                        .fill(if active { pal.card_bg } else { pal.ribbon_bg })
                        .stroke(Stroke::new(1.0_f32, if active { pal.green } else { pal.domain_border }))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (ir, _) = ui.allocate_exact_size(Vec2::new(15.0, 15.0), Sense::hover());
                                paint_icon(ui.painter(), ir, ic, pal.is_dark);
                                ui.label(RichText::new(lbl).strong().color(if active { pal.green_dark } else { pal.text }));
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        state.active_subtab = idx;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refresh Bills").clicked() {
                        bridge.send(RpcRequest::ListBills(TXNS_PAGE));
                    }
                    let open_cnt = snap.bills.iter().filter(|b| b.balance_remaining.cents() > 0).count();
                    ui.label(RichText::new(format!("{open_cnt} unpaid bill(s)")).small().color(pal.text_muted));
                });
            });
        });

    ui.add_space(6.0);

    if state.active_subtab == 0 {
        render_enter_bills(ui, state, snap, bridge, pal);
    } else {
        render_pay_bills(ui, state, snap, bridge, pal);
    }
}

fn render_enter_bills(
    ui: &mut egui::Ui,
    state: &mut BillsState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) {
    let exp_accts: Vec<_> = snap
        .accounts
        .iter()
        .filter(|a| {
            matches!(
                a.account_type,
                AccountType::Expense | AccountType::CostOfGoodsSold | AccountType::OtherCurrentAsset | AccountType::FixedAsset
            )
        })
        .collect();
    if let Some(first_exp) = exp_accts.first() {
        for r in &mut state.expense_rows {
            if r.account_id.is_empty() {
                r.account_id = first_exp.list_id.clone();
                r.account_name = first_exp.name.clone();
            }
        }
    }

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
                        ui.label(RichText::new("VENDOR BILL").size(16.0).strong().color(pal.domain_title));
                        ui.add_space(16.0);
                        egui::ComboBox::from_id_salt("bill_load_po")
                            .selected_text("Load from Open PO...")
                            .width(210.0)
                            .show_ui(ui, |ui| {
                                for po in &snap.purchase_orders {
                                    let lbl = format!("PO #{} - {} ({})", po.header.ref_number, po.header.entity_name, po.total);
                                    if ui.selectable_label(false, lbl).clicked() {
                                        state.load_from_po(po);
                                    }
                                }
                            });
                    });
                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("VENDOR").small().color(pal.domain_title));
                        egui::ComboBox::from_id_salt("bill_vend_combo")
                            .selected_text(&state.vendor_name)
                            .width(220.0)
                            .show_ui(ui, |ui| {
                                for v in &snap.vendors {
                                    if ui.selectable_label(state.vendor_id == v.list_id, &v.name).clicked() {
                                        state.prefill_vendor(v);
                                    }
                                }
                            });
                        ui.strong(RichText::new("BILL NO.").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.bill_no).desired_width(95.0));
                        ui.strong(RichText::new("DATE").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.date_str).desired_width(90.0));
                        ui.strong(RichText::new("DUE DATE").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.due_date_str).desired_width(90.0));
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("TERMS").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.terms_name).desired_width(90.0));
                        ui.strong(RichText::new("MEMO").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.memo).desired_width(280.0));
                    });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.selectable_label(state.line_tab == 0, "Expenses").clicked() {
                            state.line_tab = 0;
                        }
                        if ui.selectable_label(state.line_tab == 1, "Items").clicked() {
                            state.line_tab = 1;
                        }
                    });
                    ui.separator();

                    if state.line_tab == 0 {
                        for (idx, row) in state.expense_rows.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt(("bill_exp_acct", idx))
                                    .selected_text(&row.account_name)
                                    .width(220.0)
                                    .show_ui(ui, |ui| {
                                        for a in &exp_accts {
                                            if ui.selectable_label(row.account_id == a.list_id, &a.name).clicked() {
                                                row.account_id = a.list_id.clone();
                                                row.account_name = a.name.clone();
                                            }
                                        }
                                    });
                                ui.label("Amount ($):");
                                ui.add(egui::TextEdit::singleline(&mut row.amount_str).desired_width(90.0));
                                ui.label("Memo:");
                                ui.add(egui::TextEdit::singleline(&mut row.memo).desired_width(240.0));
                            });
                        }
                        if ui.small_button("+ Add Expense Row").clicked() {
                            state.expense_rows.push(BillExpenseDraft {
                                account_id: exp_accts.first().map(|a| a.list_id.clone()).unwrap_or_default(),
                                account_name: exp_accts.first().map(|a| a.name.clone()).unwrap_or_default(),
                                amount_str: "0.00".into(),
                                memo: String::new(),
                            });
                        }
                    } else {
                        for (idx, row) in state.item_rows.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt(("bill_item_pick", idx))
                                    .selected_text(if row.item_name.is_empty() { "Select Item..." } else { &row.item_name })
                                    .width(180.0)
                                    .show_ui(ui, |ui| {
                                        for it in snap.items.iter().take(150) {
                                            if ui.selectable_label(row.item_id == it.list_id, &it.name).clicked() {
                                                row.item_id = it.list_id.clone();
                                                row.item_name = it.name.clone();
                                                row.description = it.purchase_desc.clone();
                                                row.cost_str = it.purchase_cost.to_plain_string();
                                                row.uom = it.uom.clone();
                                            }
                                        }
                                    });
                                ui.label("Qty:");
                                ui.add(egui::TextEdit::singleline(&mut row.qty_str).desired_width(60.0));
                                ui.label("Cost ($):");
                                ui.add(egui::TextEdit::singleline(&mut row.cost_str).desired_width(80.0));
                                ui.label("Desc:");
                                ui.add(egui::TextEdit::singleline(&mut row.description).desired_width(200.0));
                            });
                        }
                        if ui.small_button("+ Add Item Row").clicked() {
                            state.item_rows.push(BillItemDraft {
                                item_id: String::new(),
                                item_name: String::new(),
                                description: String::new(),
                                qty_str: "1".into(),
                                cost_str: "0.00".into(),
                                uom: "Case".into(),
                            });
                        }
                    }

                    let exp_total: i64 = state
                        .expense_rows
                        .iter()
                        .filter_map(|r| Money::from_str_dollars(&r.amount_str).ok())
                        .map(|m| m.cents())
                        .sum();
                    let item_total: i64 = state
                        .item_rows
                        .iter()
                        .filter(|r| !r.item_id.is_empty())
                        .map(|r| {
                            let q = ((r.qty_str.trim().parse::<f64>().unwrap_or(0.0)) * 1000.0).round() as i64;
                            let c = Money::from_str_dollars(&r.cost_str).unwrap_or(Money::ZERO);
                            c.mul_qty_millis(q).unwrap_or(Money::ZERO).cents()
                        })
                        .sum();
                    let bill_total = Money(exp_total + item_total);

                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.heading(RichText::new(format!("Bill Total: {bill_total}")).color(pal.green_dark));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new("Save & Record Bill").strong().color(pal.on_accent)).fill(pal.green))
                                .clicked()
                                && bill_total.cents() > 0
                            {
                                let d = chrono::NaiveDate::parse_from_str(state.date_str.trim(), "%Y-%m-%d")
                                    .unwrap_or_else(|_| Utc::now().date_naive());
                                let dd = chrono::NaiveDate::parse_from_str(state.due_date_str.trim(), "%Y-%m-%d")
                                    .unwrap_or(d + Duration::days(30));
                                let now = Utc::now();
                                let expense_lines: Vec<ExpenseLine> = state
                                    .expense_rows
                                    .iter()
                                    .filter_map(|r| {
                                        let m = Money::from_str_dollars(&r.amount_str).ok()?;
                                        (m.cents() != 0).then(|| ExpenseLine {
                                            account_id: r.account_id.clone(),
                                            account_name: r.account_name.clone(),
                                            amount: m,
                                            memo: r.memo.clone(),
                                            class_name: "Wholesale".into(),
                                        })
                                    })
                                    .collect();
                                let lines: Vec<LineItem> = state
                                    .item_rows
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, r)| !r.item_id.is_empty())
                                    .map(|(i, r)| {
                                        let q_m = ((r.qty_str.trim().parse::<f64>().unwrap_or(0.0)) * 1000.0).round() as i64;
                                        let c = Money::from_str_dollars(&r.cost_str).unwrap_or(Money::ZERO);
                                        let amt = c.mul_qty_millis(q_m).unwrap_or(Money::ZERO);
                                        LineItem {
                                            line_id: format!("bl-{i}"),
                                            item_id: r.item_id.clone(),
                                            item_name: r.item_name.clone(),
                                            description: r.description.clone(),
                                            qty_millis: q_m,
                                            uom: r.uom.clone(),
                                            rate: c,
                                            amount: amt,
                                            taxable: false,
                                            lot_number: String::new(),
                                            site_name: "Main Warehouse Cooler 1".into(),
                                            invoiced_qty_millis: 0,
                                            class_name: "Wholesale".into(),
                                        }
                                    })
                                    .collect();
                                let bill = Bill {
                                    header: TxnHeader {
                                        txn_id: String::new(),
                                        edit_sequence: 0,
                                        kind: TxnKind::Bill,
                                        ref_number: state.bill_no.clone(),
                                        txn_date: d,
                                        due_date: Some(dd),
                                        ship_date: None,
                                        entity_id: state.vendor_id.clone(),
                                        entity_name: state.vendor_name.clone(),
                                        account_id: state.ap_account_id.clone(),
                                        class_name: "Wholesale".into(),
                                        po_number: String::new(),
                                        terms_name: state.terms_name.clone(),
                                        sales_rep: String::new(),
                                        ship_via: String::new(),
                                        fob: String::new(),
                                        memo: state.memo.clone(),
                                        created_at: now,
                                        updated_at: now,
                                        is_closed: false,
                                    },
                                    ap_account_id: state.ap_account_id.clone(),
                                    expense_lines,
                                    lines,
                                    total: bill_total,
                                    amount_paid: Money::ZERO,
                                    balance_remaining: bill_total,
                                    source_po_id: state.source_po_id.clone(),
                                };
                                bridge.send(RpcRequest::PostBill(bill));
                                bridge.send(RpcRequest::ListBills(TXNS_PAGE));
                                bridge.send(RpcRequest::ListVendors(VENDORS_PAGE));
                                bridge.send(RpcRequest::ListAccounts);
                            }
                        });
                    });
                });
        });
}

fn render_pay_bills(
    ui: &mut egui::Ui,
    state: &mut BillsState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) {
    let unpaid: Vec<&Bill> = snap
        .bills
        .iter()
        .filter(|b| b.balance_remaining.cents() > 0 && !b.header.is_closed)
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
                    ui.strong(RichText::new(format!("UNPAID BILLS ({})", unpaid.len())).small().color(pal.domain_title));
                });

            egui::Frame::NONE
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    if unpaid.is_empty() {
                        ui.label(RichText::new("No unpaid bills queued. Enter a bill on the 'Enter Bills' tab to post to A/P and pay here.").color(pal.text_muted));
                    } else {
                        TableBuilder::new(ui)
                            .id_salt("pay_bills_tbl")
                            .striped(true)
                            .min_scrolled_height(220.0)
                            .max_scroll_height(320.0)
                            .column(Column::exact(42.0))
                            .column(Column::exact(95.0))
                            .column(Column::exact(220.0))
                            .column(Column::exact(95.0))
                            .column(Column::exact(105.0))
                            .column(Column::remainder().at_least(120.0))
                            .header(22.0, |mut h| {
                                h.col(|ui| { ui.strong("Pay"); });
                                h.col(|ui| { ui.strong("Due Date"); });
                                h.col(|ui| { ui.strong("Vendor"); });
                                h.col(|ui| { ui.strong("Ref No."); });
                                h.col(|ui| { ui.strong("Amt. Due"); });
                                h.col(|ui| { ui.strong("Amt. to Pay ($)"); });
                            })
                            .body(|mut body| {
                                for b in &unpaid {
                                    let tid = &b.header.txn_id;
                                    let mut chk = state.selected_bills.contains_key(tid);
                                    body.row(22.0, |mut row| {
                                        row.col(|ui| {
                                            if ui.checkbox(&mut chk, "").changed() {
                                                if chk {
                                                    state.selected_bills.insert(tid.clone(), b.balance_remaining.to_plain_string());
                                                } else {
                                                    state.selected_bills.remove(tid);
                                                }
                                            }
                                        });
                                        row.col(|ui| { ui.monospace(b.header.due_date.unwrap_or(b.header.txn_date).to_string()); });
                                        row.col(|ui| { ui.label(&b.header.entity_name); });
                                        row.col(|ui| { ui.monospace(&b.header.ref_number); });
                                        row.col(|ui| {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.monospace(b.balance_remaining.to_string());
                                            });
                                        });
                                        row.col(|ui| {
                                            if let Some(slot) = state.selected_bills.get_mut(tid) {
                                                let r = ui.add(egui::TextEdit::singleline(slot).desired_width(95.0));
                                                if r.changed() && slot.trim().is_empty() {
                                                    state.selected_bills.remove(tid);
                                                }
                                            } else {
                                                let mut tmp = String::new();
                                                let r = ui.add(
                                                    egui::TextEdit::singleline(&mut tmp)
                                                        .hint_text("0.00")
                                                        .desired_width(95.0),
                                                );
                                                if r.changed() && !tmp.trim().is_empty() {
                                                    state.selected_bills.insert(tid.clone(), tmp);
                                                }
                                            }
                                        });
                                    });
                                }
                            });
                    }
                });
        });

    ui.add_space(6.0);
    let pay_total: i64 = state
        .selected_bills
        .values()
        .filter_map(|s| Money::from_str_dollars(s).ok())
        .map(|m| m.cents().max(0))
        .sum();

    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Pay From:");
                let bank_name = snap
                    .accounts
                    .iter()
                    .find(|a| a.list_id == state.pay_from_account_id)
                    .map(|a| a.name.as_str())
                    .unwrap_or("Select Bank...");
                egui::ComboBox::from_id_salt("pb_bank_combo")
                    .selected_text(bank_name)
                    .width(210.0)
                    .show_ui(ui, |ui| {
                        for a in snap.accounts.iter().filter(|a| a.account_type == AccountType::Bank) {
                            if ui.selectable_label(state.pay_from_account_id == a.list_id, format!("{} ({})", a.name, a.balance)).clicked() {
                                state.pay_from_account_id = a.list_id.clone();
                            }
                        }
                    });
                ui.label("Method:");
                egui::ComboBox::from_id_salt("pb_method")
                    .selected_text(&state.payment_method)
                    .width(95.0)
                    .show_ui(ui, |ui| {
                        for m in ["Check", "ACH", "Wire"] {
                            if ui.selectable_label(state.payment_method == m, m).clicked() {
                                state.payment_method = m.into();
                            }
                        }
                    });
                ui.label("Starting Check #:");
                ui.add(egui::TextEdit::singleline(&mut state.starting_check_no).desired_width(70.0));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(RichText::new(format!("Pay Selected Bills ({})", Money(pay_total))).strong().color(pal.on_accent)).fill(pal.green))
                        .clicked()
                        && pay_total > 0
                    {
                        let mut applied = Vec::new();
                        let mut first_vend_id = String::new();
                        let mut first_vend_name = String::new();
                        for (tid, amt_s) in &state.selected_bills {
                            if let (Ok(amt), Some(b)) = (
                                Money::from_str_dollars(amt_s),
                                snap.bills.iter().find(|x| &x.header.txn_id == tid),
                            ) {
                                if amt.cents() > 0 {
                                    if first_vend_id.is_empty() {
                                        first_vend_id = b.header.entity_id.clone();
                                        first_vend_name = b.header.entity_name.clone();
                                    }
                                    applied.push(BillPaymentLine {
                                        bill_txn_id: tid.clone(),
                                        bill_ref: b.header.ref_number.clone(),
                                        vendor_name: b.header.entity_name.clone(),
                                        amount: amt,
                                    });
                                }
                            }
                        }
                        if !applied.is_empty() {
                            let d = chrono::NaiveDate::parse_from_str(state.pay_date_str.trim(), "%Y-%m-%d")
                                .unwrap_or_else(|_| Utc::now().date_naive());
                            let now = Utc::now();
                            let bp = BillPayment {
                                header: TxnHeader {
                                    txn_id: String::new(),
                                    edit_sequence: 0,
                                    kind: TxnKind::BillPayment,
                                    ref_number: state.starting_check_no.clone(),
                                    txn_date: d,
                                    due_date: None,
                                    ship_date: None,
                                    entity_id: first_vend_id,
                                    entity_name: first_vend_name,
                                    account_id: state.pay_from_account_id.clone(),
                                    class_name: String::new(),
                                    po_number: String::new(),
                                    terms_name: String::new(),
                                    sales_rep: String::new(),
                                    ship_via: String::new(),
                                    fob: String::new(),
                                    memo: "Pay Selected Bills".into(),
                                    created_at: now,
                                    updated_at: now,
                                    is_closed: true,
                                },
                                pay_from_account_id: state.pay_from_account_id.clone(),
                                payment_method: state.payment_method.clone(),
                                total_amount: Money(pay_total),
                                applied,
                            };
                            bridge.send(RpcRequest::PayBills(bp));
                            bridge.send(RpcRequest::ListBills(TXNS_PAGE));
                            bridge.send(RpcRequest::ListVendors(VENDORS_PAGE));
                            bridge.send(RpcRequest::ListAccounts);
                            state.selected_bills.clear();
                        }
                    }
                });
            });
        });
}

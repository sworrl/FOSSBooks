use crate::client::{AppSnapshot, BackendBridge, CUSTOMERS_PAGE, ITEMS_PAGE, TXNS_PAGE};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use chrono::{Duration, NaiveDate, Utc};
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{
    AccountType, Address, Customer, HandoffStatus, Invoice, LineItem, Money, SharedRecordKind,
    SharedRecordRef, TxnHeader, TxnKind,
};
use fossbooks_proto::RpcRequest;

#[derive(Clone)]
pub struct DraftLine {
    pub item_id: String,
    pub item_name: String,
    pub description: String,
    pub qty: String,
    pub uom: String,
    pub rate: String,
    pub lot_number: String,
    pub site_name: String,
    pub taxable: bool,
}

impl Default for DraftLine {
    fn default() -> Self {
        Self {
            item_id: String::new(),
            item_name: String::new(),
            description: String::new(),
            qty: "1".into(),
            uom: "case".into(),
            rate: "0.00".into(),
            lot_number: String::new(),
            site_name: String::new(),
            taxable: false,
        }
    }
}

pub struct InvoiceFormState {
    pub ribbon_tab: usize,
    pub cursor_idx: Option<usize>,
    pub editing_txn_id: String,
    pub editing_edit_sequence: u64,
    pub editing_applied_payments: Money,
    pub customer_id: String,
    pub customer_name: String,
    pub class_name: String,
    pub template_name: String,
    pub date_str: String,
    pub invoice_no: String,
    pub bill_to: String,
    pub ship_to: String,
    pub po_number: String,
    pub terms_name: String,
    pub sales_rep: String,
    pub ship_date_str: String,
    pub via: String,
    pub fob: String,
    pub memo: String,
    pub customer_message: String,
    pub print_later: bool,
    pub email_later: bool,
    pub lines: Vec<DraftLine>,
    pub source_sales_order_id: Option<String>,
    pub validation_msg: String,
}

impl Default for InvoiceFormState {
    fn default() -> Self {
        let today = Utc::now().date_naive().to_string();
        Self {
            ribbon_tab: 0,
            cursor_idx: None,
            editing_txn_id: String::new(),
            editing_edit_sequence: 0,
            editing_applied_payments: Money::ZERO,
            customer_id: String::new(),
            customer_name: String::new(),
            class_name: "Wholesale".into(),
            template_name: "Wholesale Invoice".into(),
            date_str: today.clone(),
            invoice_no: format!("{}", Utc::now().timestamp() % 90000 + 36700),
            bill_to: String::new(),
            ship_to: String::new(),
            po_number: String::new(),
            terms_name: "Net 14".into(),
            sales_rep: String::new(),
            ship_date_str: today,
            via: String::new(),
            fob: String::new(),
            memo: String::new(),
            customer_message: "Thank you for your business.".into(),
            print_later: false,
            email_later: false,
            lines: vec![
                DraftLine::default(),
                DraftLine::default(),
                DraftLine::default(),
            ],
            source_sales_order_id: None,
            validation_msg: String::new(),
        }
    }
}

impl InvoiceFormState {
    pub fn load_customer(&mut self, c: &Customer) {
        self.customer_id = c.list_id.clone();
        self.customer_name = c.name.clone();
        self.bill_to = c.bill_address.to_multiline();
        self.ship_to = c.ship_address.to_multiline();
        self.terms_name = c.terms_name.clone();
        self.sales_rep = c.sales_rep.clone();
    }

    pub fn load_existing(&mut self, inv: &Invoice, idx: usize) {
        self.cursor_idx = Some(idx);
        self.editing_txn_id = inv.header.txn_id.clone();
        self.editing_edit_sequence = inv.header.edit_sequence;
        self.editing_applied_payments = inv.applied_payments;
        self.customer_id = inv.header.entity_id.clone();
        self.customer_name = inv.header.entity_name.clone();
        self.class_name = inv.header.class_name.clone();
        self.template_name = inv.template_name.clone();
        self.date_str = inv.header.txn_date.to_string();
        self.invoice_no = inv.header.ref_number.clone();
        self.bill_to = inv.bill_address.to_multiline();
        self.ship_to = inv.ship_address.to_multiline();
        self.po_number = inv.header.po_number.clone();
        self.terms_name = inv.header.terms_name.clone();
        self.sales_rep = inv.header.sales_rep.clone();
        self.ship_date_str = inv
            .header
            .ship_date
            .map(|d| d.to_string())
            .unwrap_or_else(|| inv.header.txn_date.to_string());
        self.via = inv.header.ship_via.clone();
        self.fob = inv.header.fob.clone();
        self.memo = inv.header.memo.clone();
        self.customer_message = inv.customer_message.clone();
        self.source_sales_order_id = inv.source_sales_order_id.clone();
        self.lines = inv
            .lines
            .iter()
            .map(|l| DraftLine {
                item_id: l.item_id.clone(),
                item_name: l.item_name.clone(),
                description: l.description.clone(),
                qty: format!("{}", (l.qty_millis as f64) / 1000.0),
                uom: l.uom.clone(),
                rate: l.rate.to_plain_string(),
                lot_number: l.lot_number.clone(),
                site_name: l.site_name.clone(),
                taxable: l.taxable,
            })
            .collect();
        if self.lines.is_empty() {
            self.lines.push(DraftLine::default());
        }
    }

    pub fn reset_new(&mut self, snap: &AppSnapshot) {
        let mut next = Self::default();
        if let Some(c) = snap.customers.first() {
            next.load_customer(c);
        }
        next.invoice_no = format!("{}", 36649 + snap.invoices.len());
        *self = next;
    }

    pub fn build_invoice(&self) -> Invoice {
        self.build_invoice_inner("acct-ar".into(), parse_terms_due_days(&self.terms_name, &[]))
    }

    pub fn build_invoice_with_snap(&self, snap: &AppSnapshot) -> Invoice {
        let ar_acct_id = snap
            .accounts
            .iter()
            .find(|a| a.account_type == AccountType::AccountsReceivable)
            .map(|a| a.list_id.clone())
            .unwrap_or_else(|| "acct-ar".into());
        let due_days = parse_terms_due_days(&self.terms_name, &snap.terms);
        self.build_invoice_inner(ar_acct_id, due_days)
    }

    fn build_invoice_inner(&self, ar_acct_id: String, due_days: i64) -> Invoice {
        let txn_date = NaiveDate::parse_from_str(self.date_str.trim(), "%Y-%m-%d")
            .unwrap_or_else(|_| Utc::now().date_naive());
        let ship_date = NaiveDate::parse_from_str(self.ship_date_str.trim(), "%Y-%m-%d").ok();

        let mut built_lines = Vec::new();
        let mut sub = 0i64;
        for (i, dl) in self.lines.iter().enumerate() {
            if dl.item_id.is_empty()
                && dl.item_name.trim().is_empty()
                && dl.description.trim().is_empty()
            {
                continue;
            }
            let q = parse_qty_millis(&dl.qty);
            let r = Money::from_str_dollars(&dl.rate).unwrap_or(Money::ZERO);
            let a = r.mul_qty_millis(q).unwrap_or(Money::ZERO);
            sub = sub.saturating_add(a.cents());
            built_lines.push(LineItem {
                line_id: format!("l-{}", i + 1),
                item_id: dl.item_id.clone(),
                item_name: dl.item_name.clone(),
                description: dl.description.clone(),
                qty_millis: q,
                uom: dl.uom.clone(),
                rate: r,
                amount: a,
                taxable: dl.taxable,
                lot_number: dl.lot_number.clone(),
                site_name: dl.site_name.clone(),
                invoiced_qty_millis: q,
                class_name: self.class_name.clone(),
            });
        }

        let now = Utc::now();
        let applied = self.editing_applied_payments;
        let bal = Money(sub.saturating_sub(applied.cents()).max(0));
        Invoice {
            header: TxnHeader {
                txn_id: self.editing_txn_id.clone(),
                edit_sequence: self.editing_edit_sequence,
                kind: TxnKind::Invoice,
                ref_number: self.invoice_no.clone(),
                txn_date,
                due_date: Some(txn_date + Duration::days(due_days.max(0))),
                ship_date,
                entity_id: self.customer_id.clone(),
                entity_name: self.customer_name.clone(),
                account_id: ar_acct_id,
                class_name: self.class_name.clone(),
                po_number: self.po_number.clone(),
                terms_name: self.terms_name.clone(),
                sales_rep: self.sales_rep.clone(),
                ship_via: self.via.clone(),
                fob: self.fob.clone(),
                memo: self.memo.clone(),
                created_at: now,
                updated_at: now,
                is_closed: bal.cents() == 0 && sub > 0,
            },
            bill_address: Address {
                addr1: self.bill_to.clone(),
                ..Default::default()
            },
            ship_address: Address {
                addr1: self.ship_to.clone(),
                ..Default::default()
            },
            template_name: self.template_name.clone(),
            lines: built_lines,
            subtotal: Money(sub),
            tax_rate_bps: 0,
            tax_amount: Money::ZERO,
            total: Money(sub),
            applied_payments: applied,
            balance_remaining: bal,
            customer_message: self.customer_message.clone(),
            source_sales_order_id: self.source_sales_order_id.clone(),
        }
    }
}

fn parse_terms_due_days(terms_name: &str, terms: &[fossbooks_core::Terms]) -> i64 {
    if let Some(t) = terms
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(terms_name.trim()))
    {
        return t.net_days as i64;
    }
    let lower = terms_name.trim().to_ascii_lowercase();
    if lower.contains("due on receipt") || lower.contains("cod") || lower.contains("cash") {
        return 0;
    }
    if let Some(rest) = lower.strip_prefix("net ") {
        if let Ok(days) = rest.trim().parse::<i64>() {
            return days.clamp(0, 365);
        }
    }
    14
}

fn parse_qty_millis(s: &str) -> i64 {
    let v: f64 = s.trim().parse().unwrap_or(0.0);
    (v * 1000.0).round() as i64
}

fn handle_date_keys(ui: &egui::Ui, date_str: &mut String, resp: &egui::Response) {
    if !resp.has_focus() {
        return;
    }
    let cur = NaiveDate::parse_from_str(date_str.trim(), "%Y-%m-%d")
        .unwrap_or_else(|_| Utc::now().date_naive());
    if ui.input(|i| i.key_pressed(egui::Key::T)) {
        *date_str = Utc::now().date_naive().to_string();
    } else if ui.input(|i| i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)) {
        *date_str = (cur + Duration::days(1)).to_string();
    } else if ui.input(|i| i.key_pressed(egui::Key::Minus)) {
        *date_str = (cur - Duration::days(1)).to_string();
    }
}

pub enum InvoiceAction {
    None,
    CloseTab,
    OpenFind,
    OpenReceivePayments,
    OpenEmailModal,
    PrintPreview,
    HandOff(SharedRecordRef),
    RequestInvoiceDetail {
        ref_number: String,
        txn_id: Option<String>,
    },
}

fn ribbon_btn(ui: &mut egui::Ui, icon: QbIcon, label: &str, pal: &QbPalette) -> egui::Response {
    let w = (label.len() as f32 * 6.4 + 22.0).clamp(58.0, 114.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), pal.hover_halo);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, pal.hover_ring),
            egui::StrokeKind::Inside,
        );
    }
    let ir = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.min.y + 13.0),
        Vec2::new(18.0, 18.0),
    );
    paint_icon(ui.painter(), ir, icon, pal.is_dark);
    ui.painter().text(
        Pos2::new(rect.center().x, rect.min.y + 27.0),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(10.5),
        pal.text,
    );
    resp
}

pub fn render_invoice_form(
    ui: &mut egui::Ui,
    state: &mut InvoiceFormState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    alt_save_pressed: bool,
    pal: &QbPalette,
) -> InvoiceAction {
    let mut act = InvoiceAction::None;

    if let Some(i) = state.cursor_idx {
        if snap.invoices.is_empty() {
            state.cursor_idx = None;
        } else if i >= snap.invoices.len() {
            state.cursor_idx = Some(snap.invoices.len() - 1);
        }
    }

    if state.customer_id.is_empty() {
        if let Some(c) = snap.customers.first() {
            state.load_customer(c);
        }
    }

    let mut req_save_close = alt_save_pressed;
    let mut req_save_new = false;

    // 1. Classic QuickBooks Create Invoices Ribbon (Tab row + 54px icon strip)
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(pal.form_bg)
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        for (idx, name) in ["Main", "Formatting", "Send/Ship", "Reports"].iter().enumerate() {
                            let active = state.ribbon_tab == idx;
                            let resp = ui.selectable_label(
                                active,
                                RichText::new(*name)
                                    .size(11.5)
                                    .strong()
                                    .color(if active { pal.domain_title } else { pal.text }),
                            );
                            if resp.clicked() {
                                state.ribbon_tab = idx;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new("T = Today | +/- = Day | Alt+S = Save")
                                    .small()
                                    .color(pal.text_muted),
                            );
                        });
                    });
                });

            egui::Frame::NONE
                .fill(pal.ribbon_bg)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ribbon_btn(ui, QbIcon::ChevronPrev, "Previous", pal).clicked() && !snap.invoices.is_empty() {
                            let next_i = match state.cursor_idx {
                                None => 0,
                                Some(i) => (i + 1).min(snap.invoices.len().saturating_sub(1)),
                            };
                            if let Some(inv) = snap.invoices.get(next_i).cloned() {
                                state.load_existing(&inv, next_i);
                                act = InvoiceAction::RequestInvoiceDetail {
                                    ref_number: inv.header.ref_number,
                                    txn_id: Some(inv.header.txn_id),
                                };
                            }
                        }
                        if ribbon_btn(ui, QbIcon::ChevronNext, "Next", pal).clicked() && !snap.invoices.is_empty() {
                            match state.cursor_idx {
                                Some(i) if i > 0 => {
                                    let prev_i = (i - 1).min(snap.invoices.len().saturating_sub(1));
                                    if let Some(inv) = snap.invoices.get(prev_i).cloned() {
                                        state.load_existing(&inv, prev_i);
                                        act = InvoiceAction::RequestInvoiceDetail {
                                            ref_number: inv.header.ref_number,
                                            txn_id: Some(inv.header.txn_id),
                                        };
                                    }
                                }
                                Some(0) => {
                                    state.reset_new(snap);
                                }
                                _ => {
                                    if let Some(inv) = snap.invoices.first().cloned() {
                                        state.load_existing(&inv, 0);
                                        act = InvoiceAction::RequestInvoiceDetail {
                                            ref_number: inv.header.ref_number,
                                            txn_id: Some(inv.header.txn_id),
                                        };
                                    }
                                }
                            }
                        }
                        if let Some(idx) = state.cursor_idx {
                            ui.label(
                                RichText::new(format!("#{} ({}/{})", state.invoice_no, idx + 1, snap.invoices.len()))
                                    .small()
                                    .strong()
                                    .color(pal.domain_title),
                            );
                        }
                        if snap.invoice_loading_ref.as_deref() == Some(state.invoice_no.as_str()) {
                            ui.label(
                                RichText::new("Loading lines from mirror...")
                                    .small()
                                    .color(pal.warn_amber),
                            );
                        }
                        ui.separator();
                        if ribbon_btn(ui, QbIcon::Search, "Find", pal).clicked() {
                            act = InvoiceAction::OpenFind;
                        }
                        if ribbon_btn(ui, QbIcon::NewDoc, "New", pal).clicked() {
                            state.reset_new(snap);
                        }
                        if ribbon_btn(ui, QbIcon::Save, "Save", pal).clicked() {
                            req_save_close = true;
                        }
                        if ribbon_btn(ui, QbIcon::Copy, "Create Copy", pal).clicked() {
                            state.cursor_idx = None;
                            state.editing_txn_id.clear();
                            state.editing_edit_sequence = 0;
                            state.editing_applied_payments = Money::ZERO;
                            state.source_sales_order_id = None;
                            state.invoice_no = format!("{}", 36649 + snap.invoices.len() + 1);
                        }
                        ui.separator();
                        if ribbon_btn(ui, QbIcon::Print, "Print", pal).clicked() {
                            act = InvoiceAction::PrintPreview;
                        }
                        if ribbon_btn(ui, QbIcon::EmailSend, "Email Invoice", pal).clicked() {
                            act = InvoiceAction::OpenEmailModal;
                        }
                        if ribbon_btn(ui, QbIcon::HandOff, "Hand Off...", pal).clicked() {
                            act = InvoiceAction::HandOff(SharedRecordRef {
                                kind: SharedRecordKind::Invoice,
                                record_id: state
                                    .cursor_idx
                                    .and_then(|i| snap.invoices.get(i))
                                    .map(|inv| inv.header.txn_id.clone())
                                    .unwrap_or_else(|| state.invoice_no.clone()),
                                ref_number: state.invoice_no.clone(),
                                display_label: format!("Invoice #{} - {}", state.invoice_no, state.customer_name),
                                summary: format!("Date: {} | PO: {}", state.date_str, state.po_number),
                                status: HandoffStatus::Open,
                                claimed_by: None,
                            });
                        }
                        ui.separator();
                        if ribbon_btn(ui, QbIcon::ReceivePayments, "Receive Payments", pal).clicked() {
                            act = InvoiceAction::OpenReceivePayments;
                        }
                    });
                });
        });

    ui.add_space(4.0);

    // 2. Classic Form Chrome Strip (CUSTOMER:JOB | CLASS | TEMPLATE)
    egui::Frame::NONE
        .fill(pal.form_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(RichText::new("CUSTOMER:JOB").small().color(pal.domain_title));
                egui::ComboBox::from_id_salt("inv_cust_combo")
                    .selected_text(&state.customer_name)
                    .width(250.0)
                    .show_ui(ui, |ui| {
                        for c in &snap.customers {
                            if ui
                                .selectable_label(state.customer_id == c.list_id, &c.name)
                                .clicked()
                            {
                                state.load_customer(c);
                            }
                        }
                    });
                ui.add_space(12.0);
                ui.strong(RichText::new("CLASS").small().color(pal.domain_title));
                egui::ComboBox::from_id_salt("inv_class_combo")
                    .selected_text(&state.class_name)
                    .width(115.0)
                    .show_ui(ui, |ui| {
                        for cl in &snap.classes {
                            ui.selectable_value(&mut state.class_name, cl.name.clone(), &cl.name);
                        }
                    });
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&state.template_name).strong().color(pal.text));
                    ui.strong(RichText::new("TEMPLATE").small().color(pal.domain_title));
                });
            });

            ui.add_space(8.0);

            // 3. Classic Paper Invoice Sheet
            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    // Header row: Company imprint on left, large INVOICE + DATE / INVOICE # grid on right
                    ui.columns(2, |cols| {
                        cols[0].label(
                            RichText::new(&snap.metrics.company_name)
                                .size(15.0)
                                .strong()
                                .color(pal.domain_title),
                        );
                        cols[0].label(
                            RichText::new("Enterprise Manufacturing & Wholesale")
                                .small()
                                .color(pal.text_muted),
                        );

                        cols[1].with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            ui.label(
                                RichText::new("INVOICE")
                                    .size(22.0)
                                    .strong()
                                    .color(pal.domain_title),
                            );
                        });
                        cols[1].add_space(4.0);
                        cols[1].with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            egui::Frame::NONE
                                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                                .inner_margin(egui::Margin::ZERO)
                                .show(ui, |ui| {
                                    ui.set_width(216.0);
                                    ui.columns(2, |c| {
                                        egui::Frame::NONE
                                            .fill(pal.table_header)
                                            .inner_margin(egui::Margin::symmetric(8, 2))
                                            .show(&mut c[0], |ui| {
                                                ui.set_width(92.0);
                                                ui.strong(RichText::new("DATE").small().color(pal.domain_title));
                                            });
                                        egui::Frame::NONE
                                            .inner_margin(egui::Margin::symmetric(4, 3))
                                            .show(&mut c[0], |ui| {
                                                let r = ui.add(
                                                    egui::TextEdit::singleline(&mut state.date_str)
                                                        .desired_width(96.0),
                                                );
                                                handle_date_keys(ui, &mut state.date_str, &r);
                                            });

                                        egui::Frame::NONE
                                            .fill(pal.table_header)
                                            .inner_margin(egui::Margin::symmetric(8, 2))
                                            .show(&mut c[1], |ui| {
                                                ui.set_width(92.0);
                                                ui.strong(RichText::new("INVOICE #").small().color(pal.domain_title));
                                            });
                                        egui::Frame::NONE
                                            .inner_margin(egui::Margin::symmetric(4, 3))
                                            .show(&mut c[1], |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut state.invoice_no)
                                                        .desired_width(96.0),
                                                );
                                            });
                                    });
                                });
                        });
                    });

                    ui.add_space(10.0);

                    // Framed BILL TO and SHIP TO boxes
                    ui.columns(2, |cols| {
                        for (col_idx, hdr, text) in [
                            (0usize, "BILL TO", &mut state.bill_to),
                            (1usize, "SHIP TO", &mut state.ship_to),
                        ] {
                            egui::Frame::NONE
                                .fill(pal.card_bg)
                                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                                .inner_margin(egui::Margin::ZERO)
                                .show(&mut cols[col_idx], |ui| {
                                    let w = ui.available_width();
                                    egui::Frame::NONE
                                        .fill(pal.table_header)
                                        .inner_margin(egui::Margin::symmetric(8, 2))
                                        .show(ui, |ui| {
                                            ui.set_width(w - 16.0);
                                            ui.strong(RichText::new(hdr).small().color(pal.domain_title));
                                        });
                                    egui::Frame::NONE
                                        .inner_margin(egui::Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::multiline(text)
                                                    .desired_rows(3)
                                                    .desired_width(w - 14.0),
                                            );
                                        });
                                });
                        }
                    });

                    ui.add_space(8.0);

                    // Classic Joined Horizontal Strip: P.O. NUMBER | TERMS | REP | SHIP | VIA | F.O.B.
                    egui::Frame::NONE
                        .fill(pal.card_bg)
                        .stroke(Stroke::new(1.0_f32, pal.domain_border))
                        .inner_margin(egui::Margin::ZERO)
                        .show(ui, |ui| {
                            ui.columns(6, |cols| {
                                meta_cell_hdr(&mut cols[0], "P.O. NUMBER", pal);
                                cols[0].add(egui::TextEdit::singleline(&mut state.po_number).desired_width(cols[0].available_width() - 8.0));

                                meta_cell_hdr(&mut cols[1], "TERMS", pal);
                                egui::ComboBox::from_id_salt("inv_terms_combo")
                                    .selected_text(&state.terms_name)
                                    .width(cols[1].available_width() - 10.0)
                                    .show_ui(&mut cols[1], |ui| {
                                        for t in &snap.terms {
                                            ui.selectable_value(&mut state.terms_name, t.name.clone(), &t.name);
                                        }
                                    });

                                meta_cell_hdr(&mut cols[2], "REP", pal);
                                cols[2].add(egui::TextEdit::singleline(&mut state.sales_rep).desired_width(cols[2].available_width() - 8.0));

                                meta_cell_hdr(&mut cols[3], "SHIP", pal);
                                let sr = cols[3].add(egui::TextEdit::singleline(&mut state.ship_date_str).desired_width(cols[3].available_width() - 8.0));
                                handle_date_keys(&cols[3], &mut state.ship_date_str, &sr);

                                meta_cell_hdr(&mut cols[4], "VIA", pal);
                                cols[4].add(egui::TextEdit::singleline(&mut state.via).desired_width(cols[4].available_width() - 8.0));

                                meta_cell_hdr(&mut cols[5], "F.O.B.", pal);
                                cols[5].add(egui::TextEdit::singleline(&mut state.fob).desired_width(cols[5].available_width() - 8.0));
                            });
                            ui.add_space(4.0);
                        });

                    ui.add_space(8.0);

                    // Line items spreadsheet grid with QB blue header strip
                    let mut remove_idx: Option<usize> = None;
                    let mut subtotal_cents: i64 = 0;

                    egui::Frame::NONE
                        .fill(pal.card_bg)
                        .stroke(Stroke::new(1.0_f32, pal.domain_border))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            TableBuilder::new(ui)
                                .id_salt("inv_lines_tbl")
                                .striped(true)
                                .min_scrolled_height(130.0)
                                .max_scroll_height(185.0)
                                .column(Column::exact(54.0)) // Qty
                                .column(Column::exact(150.0)) // Item
                                .column(Column::remainder().at_least(170.0)) // Description
                                .column(Column::exact(58.0)) // UOM
                                .column(Column::exact(78.0)) // Rate
                                .column(Column::exact(92.0)) // Lot #
                                .column(Column::exact(88.0)) // Amount
                                .column(Column::exact(32.0)) // Del
                                .header(22.0, |mut h| {
                                    for title in ["QUANTITY", "ITEM CODE", "DESCRIPTION", "U/M", "PRICE EACH", "LOT #", "AMOUNT", ""] {
                                        h.col(|ui| {
                                            ui.strong(RichText::new(title).small().color(pal.domain_title));
                                        });
                                    }
                                })
                                .body(|mut body| {
                                    let cust_pl_bps = snap
                                        .customers
                                        .iter()
                                        .find(|c| c.list_id == state.customer_id)
                                        .and_then(|c| c.price_level_id.as_ref())
                                        .and_then(|pid| snap.price_levels.iter().find(|p| &p.list_id == pid))
                                        .map(|p| p.fixed_pct_bps)
                                        .unwrap_or(0);

                                    for (idx, line) in state.lines.iter_mut().enumerate() {
                                        let q_millis = parse_qty_millis(&line.qty);
                                        let rate_money = Money::from_str_dollars(&line.rate).unwrap_or(Money::ZERO);
                                        let amt = rate_money.mul_qty_millis(q_millis).unwrap_or(Money::ZERO);
                                        subtotal_cents += amt.cents();

                                        body.row(22.0, |mut row| {
                                            row.col(|ui| {
                                                ui.add(egui::TextEdit::singleline(&mut line.qty).desired_width(48.0));
                                            });
                                            row.col(|ui| {
                                                egui::ComboBox::from_id_salt(("inv_item", idx))
                                                    .selected_text(if line.item_name.is_empty() { "Select..." } else { &line.item_name })
                                                    .width(142.0)
                                                    .show_ui(ui, |ui| {
                                                        for it in &snap.items {
                                                            if ui.selectable_label(line.item_id == it.list_id, &it.name).clicked() {
                                                                line.item_id = it.list_id.clone();
                                                                line.item_name = it.name.clone();
                                                                line.description = it.sales_desc.clone();
                                                                line.uom = it.uom.clone();
                                                                line.taxable = it.is_taxable;
                                                                let base = it.sales_price.cents();
                                                                let adj = base + (base * cust_pl_bps as i64) / 10_000;
                                                                line.rate = Money(adj).to_plain_string();
                                                            }
                                                        }
                                                    });
                                            });
                                            row.col(|ui| {
                                                ui.add(egui::TextEdit::singleline(&mut line.description).desired_width(ui.available_width() - 4.0));
                                            });
                                            row.col(|ui| {
                                                ui.add(egui::TextEdit::singleline(&mut line.uom).desired_width(50.0));
                                            });
                                            row.col(|ui| {
                                                ui.add(egui::TextEdit::singleline(&mut line.rate).desired_width(70.0));
                                            });
                                            row.col(|ui| {
                                                ui.add(egui::TextEdit::singleline(&mut line.lot_number).desired_width(84.0));
                                            });
                                            row.col(|ui| {
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.monospace(amt.to_string());
                                                });
                                            });
                                            row.col(|ui| {
                                                if ui.small_button("X").clicked() {
                                                    remove_idx = Some(idx);
                                                }
                                            });
                                        });
                                    }
                                });
                        });

                    if let Some(rm) = remove_idx {
                        if state.lines.len() > 1 {
                            state.lines.remove(rm);
                        }
                    }

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("+ Add Line").clicked() {
                            state.lines.push(DraftLine::default());
                        }
                        if !state.validation_msg.is_empty() {
                            ui.label(RichText::new(&state.validation_msg).color(pal.danger_red));
                        }
                    });

                    ui.add_space(8.0);
                    let total = Money(subtotal_cents);

                    // Footer inside paper sheet: Customer Message + Memo on left, Totals box on right
                    ui.columns(2, |cols| {
                        cols[0].horizontal(|ui| {
                            ui.strong(RichText::new("CUSTOMER MESSAGE").small().color(pal.domain_title));
                            ui.add(egui::TextEdit::singleline(&mut state.customer_message).desired_width(250.0));
                        });
                        cols[0].horizontal(|ui| {
                            ui.strong(RichText::new("MEMO").small().color(pal.domain_title));
                            ui.add(egui::TextEdit::singleline(&mut state.memo).desired_width(250.0));
                        });

                        cols[1].with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            egui::Frame::NONE
                                .fill(pal.table_header)
                                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.strong(RichText::new("TOTAL:").color(pal.domain_title));
                                            ui.add_space(12.0);
                                            ui.monospace(RichText::new(total.to_string()).size(15.5).strong().color(pal.green_dark));
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("BALANCE DUE:").small());
                                            ui.add_space(8.0);
                                            ui.monospace(RichText::new(total.to_string()).strong());
                                        });
                                    });
                                });
                        });
                    });
                });

            ui.add_space(8.0);
            // 4. Bottom Action Bar
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.print_later, "Print Later");
                ui.checkbox(&mut state.email_later, "Email Later");

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Save & Close").strong().color(pal.on_accent))
                                .fill(pal.green)
                                .min_size(Vec2::new(100.0, 26.0)),
                        )
                        .clicked()
                    {
                        req_save_close = true;
                    }
                    if ui
                        .add(egui::Button::new("Save & New").min_size(Vec2::new(90.0, 26.0)))
                        .clicked()
                    {
                        req_save_new = true;
                    }
                    if ui
                        .add(egui::Button::new("Clear").min_size(Vec2::new(72.0, 26.0)))
                        .clicked()
                    {
                        state.reset_new(snap);
                    }
                });
            });

            if req_save_close || req_save_new {
                let inv = state.build_invoice_with_snap(snap);
                if state.customer_id.is_empty() || inv.lines.is_empty() || inv.total.cents() <= 0 {
                    state.validation_msg =
                        "Select a customer and enter at least one positive line item.".into();
                } else {
                    bridge.send(RpcRequest::PostInvoice(inv));
                    bridge.send(RpcRequest::ListInvoices(TXNS_PAGE));
                    bridge.send(RpcRequest::ListCustomers(CUSTOMERS_PAGE));
                    bridge.send(RpcRequest::ListAccounts);
                    bridge.send(RpcRequest::ListItems(ITEMS_PAGE));
                    bridge.send(RpcRequest::GetMetrics);
                    bridge.send(RpcRequest::ListAuditEntries(TXNS_PAGE));
                    state.validation_msg.clear();
                    if req_save_new {
                        state.reset_new(snap);
                    } else {
                        act = InvoiceAction::CloseTab;
                    }
                }
            }
        });

    act
}

fn meta_cell_hdr(ui: &mut egui::Ui, label: &str, pal: &QbPalette) {
    let w = ui.available_width();
    egui::Frame::NONE
        .fill(pal.table_header)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.set_width((w - 12.0).max(20.0));
            ui.strong(RichText::new(label).small().color(pal.domain_title));
        });
}

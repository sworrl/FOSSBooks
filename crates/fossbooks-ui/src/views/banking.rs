use crate::client::{AppSnapshot, BackendBridge};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use chrono::Utc;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{
    AccountType, CheckTxn, DepositLine, DepositTxn, ExpenseLine, Money, TxnHeader, TxnKind,
};
use fossbooks_proto::RpcRequest;

#[derive(Clone)]
pub struct CheckExpenseDraft {
    pub account_id: String,
    pub account_name: String,
    pub amount_str: String,
    pub memo: String,
}

#[derive(Clone)]
pub struct DepositDraftRow {
    pub received_from: String,
    pub from_account_id: String,
    pub from_account_name: String,
    pub method: String,
    pub check_ref: String,
    pub memo: String,
    pub amount_str: String,
}

pub struct BankingState {
    pub active_subtab: usize, // 0 = Write Checks, 1 = Make Deposits, 2 = Account Register
    // Write Checks
    pub bank_account_id: String,
    pub check_no: String,
    pub chk_date_str: String,
    pub payee_name: String,
    pub chk_memo: String,
    pub to_be_printed: bool,
    pub chk_rows: Vec<CheckExpenseDraft>,
    // Make Deposits
    pub deposit_to_id: String,
    pub dep_date_str: String,
    pub dep_memo: String,
    pub dep_rows: Vec<DepositDraftRow>,
    // Account Register
    pub register_account_id: String,
}

impl Default for BankingState {
    fn default() -> Self {
        let today = Utc::now().date_naive().to_string();
        Self {
            active_subtab: 0,
            bank_account_id: String::new(),
            check_no: "1050".into(),
            chk_date_str: today.clone(),
            payee_name: String::new(),
            chk_memo: String::new(),
            to_be_printed: true,
            chk_rows: vec![
                CheckExpenseDraft {
                    account_id: String::new(),
                    account_name: String::new(),
                    amount_str: "0.00".into(),
                    memo: String::new(),
                },
                CheckExpenseDraft {
                    account_id: String::new(),
                    account_name: String::new(),
                    amount_str: "0.00".into(),
                    memo: String::new(),
                },
            ],
            deposit_to_id: String::new(),
            dep_date_str: today,
            dep_memo: "Daily Bank Deposit".into(),
            dep_rows: vec![
                DepositDraftRow {
                    received_from: String::new(),
                    from_account_id: String::new(),
                    from_account_name: String::new(),
                    method: "Check".into(),
                    check_ref: String::new(),
                    memo: String::new(),
                    amount_str: "0.00".into(),
                },
                DepositDraftRow {
                    received_from: String::new(),
                    from_account_id: String::new(),
                    from_account_name: String::new(),
                    method: "Cash".into(),
                    check_ref: String::new(),
                    memo: String::new(),
                    amount_str: "0.00".into(),
                },
            ],
            register_account_id: String::new(),
        }
    }
}

impl BankingState {
    pub fn open_register(&mut self, account_id: String, bridge: &mut dyn BackendBridge) {
        self.active_subtab = 2;
        self.register_account_id = account_id.clone();
        bridge.send(RpcRequest::GetAccountRegister { account_id });
    }
}

pub enum BankingAction {
    None,
    PrintCheck(Box<CheckTxn>),
}

pub fn render_banking(
    ui: &mut egui::Ui,
    state: &mut BankingState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> BankingAction {
    let mut act = BankingAction::None;

    if state.bank_account_id.is_empty() {
        if let Some(b) = snap.accounts.iter().find(|a| a.account_type == AccountType::Bank) {
            state.bank_account_id = b.list_id.clone();
        }
    }
    if state.deposit_to_id.is_empty() {
        state.deposit_to_id = state.bank_account_id.clone();
    }
    if state.register_account_id.is_empty() {
        if let Some(a) = snap
            .accounts
            .iter()
            .find(|a| a.account_type == AccountType::Bank)
            .or_else(|| snap.accounts.first())
        {
            state.register_account_id = a.list_id.clone();
            bridge.send(RpcRequest::GetAccountRegister {
                account_id: state.register_account_id.clone(),
            });
        }
    }

    // Subtab Header
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (idx, lbl, ic) in [
                    (0usize, "Write Checks", QbIcon::WriteChecks),
                    (1usize, "Make Deposits", QbIcon::RecordDeposits),
                    (2usize, "Account Register", QbIcon::CheckRegister),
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
                        if idx == 2 && !state.register_account_id.is_empty() {
                            bridge.send(RpcRequest::GetAccountRegister {
                                account_id: state.register_account_id.clone(),
                            });
                        }
                    }
                }
            });
        });

    ui.add_space(6.0);

    match state.active_subtab {
        0 => act = render_write_checks(ui, state, snap, bridge, pal),
        1 => render_make_deposits(ui, state, snap, bridge, pal),
        _ => render_account_register(ui, state, snap, bridge, pal),
    }

    act
}

fn render_write_checks(
    ui: &mut egui::Ui,
    state: &mut BankingState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> BankingAction {
    let mut act = BankingAction::None;
    let banks: Vec<_> = snap.accounts.iter().filter(|a| a.account_type == AccountType::Bank).collect();
    let exp_accts: Vec<_> = snap
        .accounts
        .iter()
        .filter(|a| !matches!(a.account_type, AccountType::Bank))
        .collect();
    if let Some(first_exp) = exp_accts.first() {
        for r in &mut state.chk_rows {
            if r.account_id.is_empty() {
                r.account_id = first_exp.list_id.clone();
                r.account_name = first_exp.name.clone();
            }
        }
    }
    let chk_total_cents: i64 = state
        .chk_rows
        .iter()
        .filter_map(|r| Money::from_str_dollars(&r.amount_str).ok())
        .map(|m| m.cents())
        .sum();
    let chk_total = Money(chk_total_cents);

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
                        ui.label(RichText::new("WRITE CHECKS").size(16.0).strong().color(pal.domain_title));
                        ui.add_space(12.0);
                        ui.label("Bank Account:");
                        let bname = banks
                            .iter()
                            .find(|a| a.list_id == state.bank_account_id)
                            .map(|a| format!("{} ({})", a.name, a.balance))
                            .unwrap_or_else(|| "Select Checking...".into());
                        egui::ComboBox::from_id_salt("chk_bank_combo")
                            .selected_text(bname)
                            .width(240.0)
                            .show_ui(ui, |ui| {
                                for b in &banks {
                                    if ui.selectable_label(state.bank_account_id == b.list_id, format!("{} ({})", b.name, b.balance)).clicked() {
                                        state.bank_account_id = b.list_id.clone();
                                    }
                                }
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.checkbox(&mut state.to_be_printed, "Print Later");
                        });
                    });
                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("PAY TO THE ORDER OF").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.payee_name).desired_width(240.0));
                        egui::ComboBox::from_id_salt("chk_vend_pick")
                            .selected_text("Pick Vendor...")
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for v in snap.vendors.iter().take(120) {
                                    if ui.selectable_label(false, &v.name).clicked() {
                                        state.payee_name = v.name.clone();
                                    }
                                }
                            });
                        ui.strong(RichText::new("NO.").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.check_no).desired_width(80.0));
                        ui.strong(RichText::new("DATE").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.chk_date_str).desired_width(90.0));
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let dollars = chk_total.cents().abs() / 100;
                        let cents = chk_total.cents().abs() % 100;
                        ui.monospace(RichText::new(format!("Amount Preview: {chk_total}  |  *** {dollars} DOLLARS AND {cents:02}/100 ***")).color(pal.green_dark));
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("MEMO").small().color(pal.domain_title));
                        ui.add(egui::TextEdit::singleline(&mut state.chk_memo).desired_width(360.0));
                    });

                    ui.add_space(8.0);
                    ui.strong(RichText::new("EXPENSE DISTRIBUTION").small().color(pal.domain_title));
                    for (idx, r) in state.chk_rows.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(("chk_acct", idx))
                                .selected_text(&r.account_name)
                                .width(230.0)
                                .show_ui(ui, |ui| {
                                    for a in &exp_accts {
                                        if ui.selectable_label(r.account_id == a.list_id, &a.name).clicked() {
                                            r.account_id = a.list_id.clone();
                                            r.account_name = a.name.clone();
                                        }
                                    }
                                });
                            ui.label("Amount ($):");
                            ui.add(egui::TextEdit::singleline(&mut r.amount_str).desired_width(90.0));
                            ui.label("Memo:");
                            ui.add(egui::TextEdit::singleline(&mut r.memo).desired_width(240.0));
                        });
                    }
                    if ui.small_button("+ Add Split Row").clicked() {
                        state.chk_rows.push(CheckExpenseDraft {
                            account_id: exp_accts.first().map(|a| a.list_id.clone()).unwrap_or_default(),
                            account_name: exp_accts.first().map(|a| a.name.clone()).unwrap_or_default(),
                            amount_str: "0.00".into(),
                            memo: String::new(),
                        });
                    }

                    let build_chk = |s: &BankingState| -> CheckTxn {
                        let d = chrono::NaiveDate::parse_from_str(s.chk_date_str.trim(), "%Y-%m-%d")
                            .unwrap_or_else(|_| Utc::now().date_naive());
                        let now = Utc::now();
                        let exps: Vec<ExpenseLine> = s
                            .chk_rows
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
                        CheckTxn {
                            header: TxnHeader {
                                txn_id: String::new(),
                                edit_sequence: 0,
                                kind: TxnKind::Check,
                                ref_number: s.check_no.clone(),
                                txn_date: d,
                                due_date: None,
                                ship_date: None,
                                entity_id: String::new(),
                                entity_name: s.payee_name.clone(),
                                account_id: s.bank_account_id.clone(),
                                class_name: String::new(),
                                po_number: String::new(),
                                terms_name: String::new(),
                                sales_rep: String::new(),
                                ship_via: String::new(),
                                fob: String::new(),
                                memo: s.chk_memo.clone(),
                                created_at: now,
                                updated_at: now,
                                is_closed: true,
                            },
                            bank_account_id: s.bank_account_id.clone(),
                            payee_name: s.payee_name.clone(),
                            expense_lines: exps,
                            item_lines: Vec::new(),
                            total: chk_total,
                            to_be_printed: s.to_be_printed,
                        }
                    };

                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Print Check Preview...").clicked() {
                            act = BankingAction::PrintCheck(Box::new(build_chk(state)));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new("Save & Record Check").strong().color(pal.on_accent)).fill(pal.green))
                                .clicked()
                                && chk_total.cents() > 0
                                && !state.payee_name.trim().is_empty()
                            {
                                bridge.send(RpcRequest::PostCheck(build_chk(state)));
                                bridge.send(RpcRequest::ListAccounts);
                                if !state.register_account_id.is_empty() {
                                    bridge.send(RpcRequest::GetAccountRegister {
                                        account_id: state.register_account_id.clone(),
                                    });
                                }
                            }
                        });
                    });
                });
        });

    act
}

fn render_make_deposits(
    ui: &mut egui::Ui,
    state: &mut BankingState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) {
    let banks: Vec<_> = snap.accounts.iter().filter(|a| a.account_type == AccountType::Bank).collect();
    if let Some(first_from) = snap.accounts.iter().find(|a| a.account_type != AccountType::Bank).or_else(|| snap.accounts.first()) {
        for r in &mut state.dep_rows {
            if r.from_account_id.is_empty() {
                r.from_account_id = first_from.list_id.clone();
                r.from_account_name = first_from.name.clone();
            }
        }
    }
    let dep_total: i64 = state
        .dep_rows
        .iter()
        .filter_map(|r| Money::from_str_dollars(&r.amount_str).ok())
        .map(|m| m.cents())
        .sum();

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
                    ui.label(RichText::new("MAKE DEPOSITS").size(16.0).strong().color(pal.domain_title));
                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.strong("DEPOSIT TO:");
                        let dname = banks
                            .iter()
                            .find(|a| a.list_id == state.deposit_to_id)
                            .map(|a| format!("{} ({})", a.name, a.balance))
                            .unwrap_or_else(|| "Select Bank...".into());
                        egui::ComboBox::from_id_salt("dep_bank_combo")
                            .selected_text(dname)
                            .width(240.0)
                            .show_ui(ui, |ui| {
                                for b in &banks {
                                    if ui.selectable_label(state.deposit_to_id == b.list_id, format!("{} ({})", b.name, b.balance)).clicked() {
                                        state.deposit_to_id = b.list_id.clone();
                                    }
                                }
                            });
                        ui.strong("DATE:");
                        ui.add(egui::TextEdit::singleline(&mut state.dep_date_str).desired_width(90.0));
                        ui.strong("MEMO:");
                        ui.add(egui::TextEdit::singleline(&mut state.dep_memo).desired_width(220.0));
                    });

                    ui.add_space(8.0);
                    for (idx, r) in state.dep_rows.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label("Received From:");
                            ui.add(egui::TextEdit::singleline(&mut r.received_from).desired_width(150.0));
                            ui.label("From Acct:");
                            egui::ComboBox::from_id_salt(("dep_from_acct", idx))
                                .selected_text(&r.from_account_name)
                                .width(175.0)
                                .show_ui(ui, |ui| {
                                    for a in &snap.accounts {
                                        if ui.selectable_label(r.from_account_id == a.list_id, &a.name).clicked() {
                                            r.from_account_id = a.list_id.clone();
                                            r.from_account_name = a.name.clone();
                                        }
                                    }
                                });
                            ui.label("Method:");
                            ui.add(egui::TextEdit::singleline(&mut r.method).desired_width(70.0));
                            ui.label("Ref #:");
                            ui.add(egui::TextEdit::singleline(&mut r.check_ref).desired_width(70.0));
                            ui.label("Amount ($):");
                            ui.add(egui::TextEdit::singleline(&mut r.amount_str).desired_width(85.0));
                        });
                    }
                    if ui.small_button("+ Add Deposit Line").clicked() {
                        state.dep_rows.push(DepositDraftRow {
                            received_from: String::new(),
                            from_account_id: snap.accounts.first().map(|a| a.list_id.clone()).unwrap_or_default(),
                            from_account_name: snap.accounts.first().map(|a| a.name.clone()).unwrap_or_default(),
                            method: "Check".into(),
                            check_ref: String::new(),
                            memo: String::new(),
                            amount_str: "0.00".into(),
                        });
                    }

                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.heading(RichText::new(format!("Deposit Total: {}", Money(dep_total))).color(pal.green_dark));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new("Save Deposit").strong().color(pal.on_accent)).fill(pal.green))
                                .clicked()
                                && dep_total > 0
                            {
                                let d = chrono::NaiveDate::parse_from_str(state.dep_date_str.trim(), "%Y-%m-%d")
                                    .unwrap_or_else(|_| Utc::now().date_naive());
                                let now = Utc::now();
                                let lines: Vec<DepositLine> = state
                                    .dep_rows
                                    .iter()
                                    .filter_map(|r| {
                                        let amt = Money::from_str_dollars(&r.amount_str).ok()?;
                                        (amt.cents() != 0).then(|| DepositLine {
                                            received_from: r.received_from.clone(),
                                            from_account_id: r.from_account_id.clone(),
                                            from_account_name: r.from_account_name.clone(),
                                            memo: r.memo.clone(),
                                            payment_method: r.method.clone(),
                                            check_ref: r.check_ref.clone(),
                                            amount: amt,
                                        })
                                    })
                                    .collect();
                                let dep = DepositTxn {
                                    header: TxnHeader {
                                        txn_id: String::new(),
                                        edit_sequence: 0,
                                        kind: TxnKind::Deposit,
                                        ref_number: format!("DEP-{}", now.timestamp() % 10000),
                                        txn_date: d,
                                        due_date: None,
                                        ship_date: None,
                                        entity_id: String::new(),
                                        entity_name: "Bank Deposit".into(),
                                        account_id: state.deposit_to_id.clone(),
                                        class_name: String::new(),
                                        po_number: String::new(),
                                        terms_name: String::new(),
                                        sales_rep: String::new(),
                                        ship_via: String::new(),
                                        fob: String::new(),
                                        memo: state.dep_memo.clone(),
                                        created_at: now,
                                        updated_at: now,
                                        is_closed: true,
                                    },
                                    deposit_to_account_id: state.deposit_to_id.clone(),
                                    lines,
                                    total: Money(dep_total),
                                };
                                bridge.send(RpcRequest::PostDeposit(dep));
                                bridge.send(RpcRequest::ListAccounts);
                            }
                        });
                    });
                });
        });
}

fn render_account_register(
    ui: &mut egui::Ui,
    state: &mut BankingState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) {
    let sel_acct = snap
        .accounts
        .iter()
        .find(|a| a.list_id == state.register_account_id);

    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(pal.table_header)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("ACCOUNT REGISTER:").color(pal.domain_title));
                        let aname = sel_acct
                            .map(|a| format!("{} ({}) - {}", a.name, a.account_type.label(), a.balance))
                            .unwrap_or_else(|| "Select Account...".into());
                        let prev = state.register_account_id.clone();
                        egui::ComboBox::from_id_salt("reg_acct_combo")
                            .selected_text(aname)
                            .width(340.0)
                            .show_ui(ui, |ui| {
                                for a in &snap.accounts {
                                    if ui.selectable_label(state.register_account_id == a.list_id, format!("{} [{}] ({})", a.name, a.account_type.label(), a.balance)).clicked() {
                                        state.register_account_id = a.list_id.clone();
                                    }
                                }
                            });
                        if state.register_account_id != prev {
                            bridge.send(RpcRequest::GetAccountRegister {
                                account_id: state.register_account_id.clone(),
                            });
                        }
                        if ui.button("Refresh Register").clicked() {
                            bridge.send(RpcRequest::GetAccountRegister {
                                account_id: state.register_account_id.clone(),
                            });
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(a) = sel_acct {
                                ui.monospace(RichText::new(format!("Ending Balance: {}", a.balance)).strong().color(pal.green_dark));
                            }
                        });
                    });
                });

            egui::Frame::NONE
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    if snap.account_register.is_empty() {
                        ui.label(RichText::new("No posted journal entries for this account yet in the current ledger.").color(pal.text_muted));
                    } else {
                        TableBuilder::new(ui)
                            .id_salt("acct_reg_tbl")
                            .striped(true)
                            .min_scrolled_height(320.0)
                            .max_scroll_height(460.0)
                            .column(Column::exact(90.0))
                            .column(Column::exact(95.0))
                            .column(Column::exact(95.0))
                            .column(Column::exact(150.0))
                            .column(Column::remainder().at_least(150.0))
                            .column(Column::exact(92.0))
                            .column(Column::exact(92.0))
                            .column(Column::exact(105.0))
                            .header(22.0, |mut h| {
                                h.col(|ui| { ui.strong("Date"); });
                                h.col(|ui| { ui.strong("Type"); });
                                h.col(|ui| { ui.strong("Ref"); });
                                h.col(|ui| { ui.strong("Payee"); });
                                h.col(|ui| { ui.strong("Memo"); });
                                h.col(|ui| { ui.strong("Debit"); });
                                h.col(|ui| { ui.strong("Credit"); });
                                h.col(|ui| { ui.strong("Balance"); });
                            })
                            .body(|mut body| {
                                for e in &snap.account_register {
                                    body.row(20.0, |mut row| {
                                        row.col(|ui| { ui.monospace(e.txn_date.to_string()); });
                                        row.col(|ui| { ui.label(e.txn_kind.label()); });
                                        row.col(|ui| { ui.monospace(&e.ref_number); });
                                        row.col(|ui| { ui.label(&e.payee); });
                                        row.col(|ui| { ui.label(&e.memo); });
                                        row.col(|ui| {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if e.debit.cents() != 0 {
                                                    ui.monospace(e.debit.to_string());
                                                }
                                            });
                                        });
                                        row.col(|ui| {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if e.credit.cents() != 0 {
                                                    ui.monospace(e.credit.to_string());
                                                }
                                            });
                                        });
                                        row.col(|ui| {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.monospace(RichText::new(e.running_balance.to_string()).strong());
                                            });
                                        });
                                    });
                                }
                            });
                    }
                });
        });
}

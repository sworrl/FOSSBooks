use crate::client::{AppSnapshot, BackendBridge};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use chrono::Utc;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use fossbooks_core::{JournalEntry, JournalLine, Money, TxnHeader, TxnKind};
use fossbooks_proto::RpcRequest;

#[derive(Clone)]
pub struct JeDraftLine {
    pub account_id: String,
    pub account_name: String,
    pub debit_str: String,
    pub credit_str: String,
    pub memo: String,
    pub entity_name: String,
}

pub struct JournalEntryState {
    pub entry_no: String,
    pub date_str: String,
    pub memo: String,
    pub lines: Vec<JeDraftLine>,
}

impl Default for JournalEntryState {
    fn default() -> Self {
        Self {
            entry_no: "JE-101".into(),
            date_str: Utc::now().date_naive().to_string(),
            memo: "General Journal Adjustment".into(),
            lines: (0..4)
                .map(|_| JeDraftLine {
                    account_id: String::new(),
                    account_name: String::new(),
                    debit_str: "0.00".into(),
                    credit_str: "0.00".into(),
                    memo: String::new(),
                    entity_name: String::new(),
                })
                .collect(),
        }
    }
}

pub fn render_journal_entry(
    ui: &mut egui::Ui,
    state: &mut JournalEntryState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) {
    if let Some(first) = snap.accounts.first() {
        for r in &mut state.lines {
            if r.account_id.is_empty() {
                r.account_id = first.list_id.clone();
                r.account_name = first.name.clone();
            }
        }
    }

    let mut dr_cents = 0i64;
    let mut cr_cents = 0i64;
    let mut has_negative = false;
    let mut missing_account = false;
    for l in &state.lines {
        let d_cents = Money::from_str_dollars(&l.debit_str).map(|m| m.cents()).unwrap_or(0);
        let c_cents = Money::from_str_dollars(&l.credit_str).map(|m| m.cents()).unwrap_or(0);
        if d_cents < 0 || c_cents < 0 {
            has_negative = true;
        }
        if (d_cents != 0 || c_cents != 0) && l.account_id.trim().is_empty() {
            missing_account = true;
        }
        dr_cents = dr_cents.saturating_add(d_cents.max(0));
        cr_cents = cr_cents.saturating_add(c_cents.max(0));
    }
    let balanced = !has_negative && !missing_account && dr_cents == cr_cents && dr_cents > 0;

    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), ir, QbIcon::ChartOfAccounts, pal.is_dark);
                ui.strong(RichText::new("MAKE GENERAL JOURNAL ENTRIES").color(pal.domain_title));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (badge_txt, badge_col) = if has_negative {
                        ("NEGATIVE AMOUNT INVALID", pal.danger_red)
                    } else if missing_account {
                        ("SELECT ACCOUNT", pal.danger_red)
                    } else if balanced {
                        ("BALANCED", pal.green)
                    } else if dr_cents == 0 && cr_cents == 0 {
                        ("ENTER AMOUNTS", pal.warn_amber)
                    } else {
                        ("OUT OF BALANCE", pal.danger_red)
                    };
                    egui::Frame::NONE
                        .fill(badge_col)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(badge_txt).small().strong().color(pal.on_accent));
                        });
                });
            });
        });

    ui.add_space(6.0);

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
                        ui.strong("ENTRY NO.");
                        ui.add(egui::TextEdit::singleline(&mut state.entry_no).desired_width(100.0));
                        ui.strong("DATE");
                        ui.add(egui::TextEdit::singleline(&mut state.date_str).desired_width(95.0));
                        ui.strong("MEMO");
                        ui.add(egui::TextEdit::singleline(&mut state.memo).desired_width(300.0));
                    });
                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.add_sized([240.0, 18.0], egui::Label::new(RichText::new("ACCOUNT").small().strong().color(pal.domain_title)));
                        ui.add_sized([95.0, 18.0], egui::Label::new(RichText::new("DEBIT ($)").small().strong().color(pal.domain_title)));
                        ui.add_sized([95.0, 18.0], egui::Label::new(RichText::new("CREDIT ($)").small().strong().color(pal.domain_title)));
                        ui.add_sized([220.0, 18.0], egui::Label::new(RichText::new("MEMO").small().strong().color(pal.domain_title)));
                        ui.add_sized([150.0, 18.0], egui::Label::new(RichText::new("NAME").small().strong().color(pal.domain_title)));
                    });

                    for (idx, r) in state.lines.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(("je_acct", idx))
                                .selected_text(&r.account_name)
                                .width(234.0)
                                .show_ui(ui, |ui| {
                                    for a in &snap.accounts {
                                        if ui.selectable_label(r.account_id == a.list_id, format!("{} - {}", a.account_number, a.name)).clicked() {
                                            r.account_id = a.list_id.clone();
                                            r.account_name = a.name.clone();
                                        }
                                    }
                                });
                            ui.add(egui::TextEdit::singleline(&mut r.debit_str).desired_width(89.0));
                            ui.add(egui::TextEdit::singleline(&mut r.credit_str).desired_width(89.0));
                            ui.add(egui::TextEdit::singleline(&mut r.memo).desired_width(214.0));
                            ui.add(egui::TextEdit::singleline(&mut r.entity_name).desired_width(144.0));
                        });
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.small_button("+ Add Row").clicked() {
                            state.lines.push(JeDraftLine {
                                account_id: snap.accounts.first().map(|a| a.list_id.clone()).unwrap_or_default(),
                                account_name: snap.accounts.first().map(|a| a.name.clone()).unwrap_or_default(),
                                debit_str: "0.00".into(),
                                credit_str: "0.00".into(),
                                memo: String::new(),
                                entity_name: String::new(),
                            });
                        }
                        if state.lines.len() > 2 && ui.small_button("- Remove Last").clicked() {
                            state.lines.pop();
                        }
                    });

                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.monospace(RichText::new(format!("Total Debits: {}", Money(dr_cents))).strong());
                        ui.separator();
                        ui.monospace(RichText::new(format!("Total Credits: {}", Money(cr_cents))).strong());
                        ui.separator();
                        ui.monospace(format!("Difference: {}", Money(dr_cents - cr_cents)));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let btn = egui::Button::new(RichText::new("Post Journal Entry").strong().color(pal.on_accent))
                                .fill(if balanced { pal.green } else { pal.text_muted });
                            if ui.add_enabled(balanced, btn).clicked() {
                                let d = chrono::NaiveDate::parse_from_str(state.date_str.trim(), "%Y-%m-%d")
                                    .unwrap_or_else(|_| Utc::now().date_naive());
                                let now = Utc::now();
                                let lines: Vec<JournalLine> = state
                                    .lines
                                    .iter()
                                    .filter_map(|r| {
                                        let debit = Money::from_str_dollars(&r.debit_str).unwrap_or(Money::ZERO);
                                        let credit = Money::from_str_dollars(&r.credit_str).unwrap_or(Money::ZERO);
                                        (debit.cents() != 0 || credit.cents() != 0).then(|| JournalLine {
                                            account_id: r.account_id.clone(),
                                            account_name: r.account_name.clone(),
                                            debit,
                                            credit,
                                            memo: r.memo.clone(),
                                            entity_name: r.entity_name.clone(),
                                            class_name: "Wholesale".into(),
                                        })
                                    })
                                    .collect();
                                let je = JournalEntry {
                                    header: TxnHeader {
                                        txn_id: String::new(),
                                        edit_sequence: 0,
                                        kind: TxnKind::JournalEntry,
                                        ref_number: state.entry_no.clone(),
                                        txn_date: d,
                                        due_date: None,
                                        ship_date: None,
                                        entity_id: String::new(),
                                        entity_name: "General Journal".into(),
                                        account_id: String::new(),
                                        class_name: String::new(),
                                        po_number: String::new(),
                                        terms_name: String::new(),
                                        sales_rep: String::new(),
                                        ship_via: String::new(),
                                        fob: String::new(),
                                        memo: state.memo.clone(),
                                        created_at: now,
                                        updated_at: now,
                                        is_closed: true,
                                    },
                                    lines,
                                };
                                bridge.send(RpcRequest::PostJournalEntry(je));
                                bridge.send(RpcRequest::ListAccounts);
                                for r in &mut state.lines {
                                    r.debit_str = "0.00".into();
                                    r.credit_str = "0.00".into();
                                    r.memo.clear();
                                    r.entity_name.clear();
                                }
                                state.entry_no = format!("JE-{}", Utc::now().timestamp() % 9000 + 1000);
                            }
                        });
                    });
                });
        });
}

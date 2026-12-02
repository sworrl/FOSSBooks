use crate::client::{AppSnapshot, BackendBridge};
use crate::theme::QbPalette;
use egui::{CornerRadius, RichText, Stroke};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::reports::ReportKind;
use fossbooks_core::{Account, AccountType, Money};
use fossbooks_proto::RpcRequest;

pub struct ChartOfAccountsState {
    pub filter: String,
    pub include_inactive: bool,
    pub selected_id: Option<String>,
    pub edit_modal_open: bool,
    pub edit_draft: Account,
    pub edit_balance: String,
}

fn blank_account() -> Account {
    Account {
        list_id: String::new(),
        edit_sequence: 0,
        account_number: String::new(),
        name: String::new(),
        full_name: String::new(),
        account_type: AccountType::Expense,
        description: String::new(),
        balance: Money::ZERO,
        is_active: true,
    }
}

impl Default for ChartOfAccountsState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            include_inactive: false,
            selected_id: None,
            edit_modal_open: false,
            edit_draft: blank_account(),
            edit_balance: "0.00".into(),
        }
    }
}

pub enum CoaAction {
    None,
    OpenRegister(String),
    OpenReport(ReportKind),
}

pub fn render_chart_of_accounts(
    ui: &mut egui::Ui,
    state: &mut ChartOfAccountsState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> CoaAction {
    let mut act = CoaAction::None;
    if state.selected_id.is_none() {
        state.selected_id = snap.accounts.first().map(|a| a.list_id.clone());
    }
    let q = state.filter.to_ascii_lowercase();
    let rows: Vec<_> = snap
        .accounts
        .iter()
        .filter(|a| state.include_inactive || a.is_active)
        .filter(|a| {
            q.is_empty()
                || a.name.to_ascii_lowercase().contains(&q)
                || a.account_number.to_ascii_lowercase().contains(&q)
                || a.account_type.label().to_ascii_lowercase().contains(&q)
        })
        .collect();

    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(pal.table_header)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("Chart of Accounts").color(pal.domain_title));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} accounts", rows.len())).small().color(pal.text_muted));
                        });
                    });
                });

            egui::Frame::NONE
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    TableBuilder::new(ui)
                        .id_salt("coa_tbl")
                        .striped(true)
                        .min_scrolled_height(340.0)
                        .max_scroll_height(520.0)
                        .column(Column::exact(75.0))
                        .column(Column::exact(250.0))
                        .column(Column::exact(150.0))
                        .column(Column::exact(115.0))
                        .column(Column::remainder().at_least(150.0))
                        .header(22.0, |mut h| {
                            h.col(|ui| { ui.strong("Number"); });
                            h.col(|ui| { ui.strong("Name"); });
                            h.col(|ui| { ui.strong("Type"); });
                            h.col(|ui| { ui.strong("Balance Total"); });
                            h.col(|ui| { ui.strong("Description"); });
                        })
                        .body(|mut body| {
                            for acct in rows {
                                let sel = state.selected_id.as_deref() == Some(&acct.list_id);
                                body.row(20.0, |mut row| {
                                    row.set_selected(sel);
                                    row.col(|ui| { ui.monospace(&acct.account_number); });
                                    row.col(|ui| {
                                        let r = ui.selectable_label(sel, &acct.name);
                                        if r.clicked() {
                                            state.selected_id = Some(acct.list_id.clone());
                                        }
                                        if r.double_clicked() {
                                            act = CoaAction::OpenRegister(acct.list_id.clone());
                                        }
                                    });
                                    row.col(|ui| { ui.label(acct.account_type.label()); });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(acct.balance.to_string());
                                        });
                                    });
                                    row.col(|ui| {
                                        ui.horizontal(|ui| {
                                            if ui.small_button("Register").clicked() {
                                                act = CoaAction::OpenRegister(acct.list_id.clone());
                                            }
                                            ui.label(&acct.description);
                                        });
                                    });
                                });
                            }
                        });
                });

            egui::Frame::NONE
                .fill(pal.ribbon_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.menu_button("Account v", |ui| {
                            if ui.button("New Account...").clicked() {
                                state.edit_draft = blank_account();
                                state.edit_balance = "0.00".into();
                                state.edit_modal_open = true;
                                ui.close_menu();
                            }
                            if ui.button("Edit Selected Account...").clicked() {
                                if let Some(a) = snap.accounts.iter().find(|x| Some(&x.list_id) == state.selected_id.as_ref()) {
                                    state.edit_draft = a.clone();
                                    state.edit_balance = a.balance.to_plain_string();
                                    state.edit_modal_open = true;
                                }
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Refresh Accounts").clicked() {
                                bridge.send(RpcRequest::ListAccounts);
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("Activities v", |ui| {
                            if ui.button("Use Register...").clicked() {
                                if let Some(id) = &state.selected_id {
                                    act = CoaAction::OpenRegister(id.clone());
                                }
                                ui.close_menu();
                            }
                            if ui.button("Refresh Balances").clicked() {
                                bridge.send(RpcRequest::ListAccounts);
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("Reports v", |ui| {
                            if ui.button("Account Listing").clicked() {
                                act = CoaAction::OpenReport(ReportKind::AccountListing);
                                ui.close_menu();
                            }
                            if ui.button("Trial Balance").clicked() {
                                act = CoaAction::OpenReport(ReportKind::TrialBalance);
                                ui.close_menu();
                            }
                        });
                        ui.separator();
                        ui.checkbox(&mut state.include_inactive, "Include inactive");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(egui::TextEdit::singleline(&mut state.filter).desired_width(180.0));
                            ui.label("Search:");
                        });
                    });
                });
        });

    if state.edit_modal_open {
        let mut open = state.edit_modal_open;
        let title = if state.edit_draft.list_id.is_empty() { "New Account" } else { "Edit Account" };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .default_width(430.0)
            .show(ui.ctx(), |ui| {
                egui::Grid::new("coa_edit_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("Account Number:");
                    ui.text_edit_singleline(&mut state.edit_draft.account_number);
                    ui.end_row();
                    ui.label("Account Name:");
                    ui.text_edit_singleline(&mut state.edit_draft.name);
                    ui.end_row();
                    ui.label("Account Type:");
                    egui::ComboBox::from_id_salt("coa_type_pick")
                        .selected_text(state.edit_draft.account_type.label())
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for t in [
                                AccountType::Bank,
                                AccountType::AccountsReceivable,
                                AccountType::OtherCurrentAsset,
                                AccountType::FixedAsset,
                                AccountType::AccountsPayable,
                                AccountType::CreditCard,
                                AccountType::OtherCurrentLiability,
                                AccountType::LongTermLiability,
                                AccountType::Equity,
                                AccountType::Income,
                                AccountType::CostOfGoodsSold,
                                AccountType::Expense,
                            ] {
                                ui.selectable_value(&mut state.edit_draft.account_type, t, t.label());
                            }
                        });
                    ui.end_row();
                    ui.label("Description:");
                    ui.text_edit_singleline(&mut state.edit_draft.description);
                    ui.end_row();
                    ui.label("Opening / Current Balance ($):");
                    ui.text_edit_singleline(&mut state.edit_balance);
                    ui.end_row();
                    ui.label("Active:");
                    ui.checkbox(&mut state.edit_draft.is_active, "Account is active");
                    ui.end_row();
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Save Account").color(pal.on_accent)).fill(pal.green))
                        .clicked()
                        && !state.edit_draft.name.trim().is_empty()
                    {
                        let mut a = state.edit_draft.clone();
                        if a.full_name.is_empty() {
                            a.full_name = a.name.clone();
                        }
                        a.balance = Money::from_str_dollars(&state.edit_balance).unwrap_or(Money::ZERO);
                        bridge.send(RpcRequest::SaveAccount(a));
                        bridge.send(RpcRequest::ListAccounts);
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

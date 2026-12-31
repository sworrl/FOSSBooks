use crate::client::{AppSnapshot, BackendBridge, CUSTOMERS_PAGE};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use crate::views::OpenTab;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::{
    AccountType, Address, Customer, HandoffStatus, Money, ReceivePayment, SharedRecordKind,
    SharedRecordRef, TxnHeader, TxnKind,
};
use fossbooks_proto::RpcRequest;

pub struct CustomerCenterState {
    pub search: String,
    pub active_only: bool,
    pub left_tab: usize, // 0 = Customers & Jobs, 1 = Transactions
    pub txn_filter: usize, // 0 = All Transactions, 1 = Invoices, 2 = Sales Orders, 3 = Payments
    pub selected_id: Option<String>,
    pub payment_modal_open: bool,
    pub payment_amount: String,
    pub payment_ref: String,
    pub edit_modal_open: bool,
    pub edit_draft: Customer,
    pub edit_credit_limit: String,
}

fn blank_customer() -> Customer {
    Customer {
        list_id: String::new(),
        edit_sequence: 0,
        name: String::new(),
        full_name: String::new(),
        company_name: String::new(),
        phone: String::new(),
        alt_phone: String::new(),
        email: String::new(),
        contact: String::new(),
        bill_address: Address::default(),
        ship_address: Address::default(),
        terms_id: None,
        terms_name: "Net 30".into(),
        price_level_id: None,
        price_level_name: "Standard Wholesale".into(),
        sales_rep: String::new(),
        resale_number: String::new(),
        credit_limit: Money(1_000_000),
        balance: Money::ZERO,
        customer_type: "Wholesale".into(),
        is_active: true,
        notes: String::new(),
    }
}

impl Default for CustomerCenterState {
    fn default() -> Self {
        Self {
            search: String::new(),
            active_only: true,
            left_tab: 0,
            txn_filter: 0,
            selected_id: None,
            payment_modal_open: false,
            payment_amount: String::new(),
            payment_ref: "CHK-1001".into(),
            edit_modal_open: false,
            edit_draft: blank_customer(),
            edit_credit_limit: "10000.00".into(),
        }
    }
}

pub enum CustomerAction {
    None,
    OpenNewInvoiceFor(Customer),
    OpenReceivePayments(Customer),
    OpenExistingInvoice(String),
    PrintStatement(Customer),
    HandOffCustomer(SharedRecordRef),
    OpenTab(OpenTab),
}

fn cc_toolbar_btn(ui: &mut egui::Ui, icon: QbIcon, label: &str, pal: &QbPalette) -> egui::Response {
    egui::Frame::NONE
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::new(15.0, 15.0), Sense::hover());
                paint_icon(ui.painter(), ir, icon, pal.is_dark);
                ui.label(RichText::new(label).size(11.5).color(pal.text));
            });
        })
        .response
        .interact(Sense::click())
}

pub fn render_customer_center(
    ui: &mut egui::Ui,
    state: &mut CustomerCenterState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> CustomerAction {
    let mut action = CustomerAction::None;

    if state.selected_id.is_none() {
        if let Some(first) = snap.customers.first() {
            state.selected_id = Some(first.list_id.clone());
            bridge.send(RpcRequest::GetCustomerTxns {
                customer_id: first.list_id.clone(),
            });
        }
    }

    // Top Customer Center Action Ribbon
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if cc_toolbar_btn(ui, QbIcon::Customers, "New Customer & Job...", pal).clicked() {
                    state.edit_draft = blank_customer();
                    state.edit_credit_limit = "10000.00".into();
                    state.edit_modal_open = true;
                }
                if cc_toolbar_btn(ui, QbIcon::Invoice, "New Invoice...", pal).clicked() {
                    if let Some(c) = snap
                        .customers
                        .iter()
                        .find(|c| Some(&c.list_id) == state.selected_id.as_ref())
                    {
                        action = CustomerAction::OpenNewInvoiceFor(c.clone());
                    } else {
                        action = CustomerAction::OpenTab(OpenTab::CreateInvoice);
                    }
                }
                if cc_toolbar_btn(ui, QbIcon::ReceivePayments, "Receive Payments...", pal).clicked() {
                    if let Some(c) = snap
                        .customers
                        .iter()
                        .find(|c| Some(&c.list_id) == state.selected_id.as_ref())
                    {
                        action = CustomerAction::OpenReceivePayments(c.clone());
                    } else {
                        action = CustomerAction::OpenTab(OpenTab::ReceivePayments);
                    }
                }
                if cc_toolbar_btn(ui, QbIcon::SalesOrders, "Sales Orders", pal).clicked() {
                    action = CustomerAction::OpenTab(OpenTab::SalesOrders);
                }
                if cc_toolbar_btn(ui, QbIcon::Print, "Print Statement", pal).clicked() {
                    if let Some(c) = snap
                        .customers
                        .iter()
                        .find(|c| Some(&c.list_id) == state.selected_id.as_ref())
                    {
                        action = CustomerAction::PrintStatement(c.clone());
                    }
                }
                if cc_toolbar_btn(ui, QbIcon::HandOff, "Hand Off...", pal).clicked() {
                    if let Some(c) = snap
                        .customers
                        .iter()
                        .find(|c| Some(&c.list_id) == state.selected_id.as_ref())
                    {
                        action = CustomerAction::HandOffCustomer(SharedRecordRef {
                            kind: SharedRecordKind::Customer,
                            record_id: c.list_id.clone(),
                            ref_number: c.list_id.clone(),
                            display_label: c.name.clone(),
                            summary: format!("Open Balance: {} | Terms: {} | Rep: {}", c.balance, c.terms_name, c.sales_rep),
                            status: HandoffStatus::Open,
                            claimed_by: None,
                        });
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut state.active_only, "Active Customers");
                });
            });
        });

    ui.add_space(6.0);

    let total_w = ui.available_width();
    let total_h = ui.available_height().max(520.0);
    let left_w = (total_w * 0.29).clamp(260.0, 340.0);
    let right_w = (total_w - left_w - 8.0).max(520.0);

    ui.horizontal_top(|ui| {
        // Left pane: Customers & Jobs / Transactions split tabs + List
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .inner_margin(egui::Margin::ZERO)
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
                                if ui.selectable_label(state.left_tab == 0, "Customers & Jobs").clicked() {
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
                            let filtered: Vec<&Customer> = snap
                                .customers
                                .iter()
                                .filter(|c| !state.active_only || c.is_active)
                                .filter(|c| {
                                    q.is_empty()
                                        || c.name.to_ascii_lowercase().contains(&q)
                                        || c.company_name.to_ascii_lowercase().contains(&q)
                                        || c.phone.to_ascii_lowercase().contains(&q)
                                        || c.email.to_ascii_lowercase().contains(&q)
                                })
                                .collect();

                            TableBuilder::new(ui)
                                .id_salt("cc_cust_list")
                                .striped(true)
                                .min_scrolled_height(320.0)
                                .max_scroll_height((total_h - 90.0).max(320.0))
                                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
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
                                    for cust in filtered {
                                        let is_sel = state.selected_id.as_deref() == Some(&cust.list_id);
                                        body.row(21.0, |mut row| {
                                            row.set_selected(is_sel);
                                            row.col(|ui| {
                                                let txt = if is_sel {
                                                    RichText::new(&cust.name).strong()
                                                } else {
                                                    RichText::new(&cust.name)
                                                };
                                                if ui.selectable_label(is_sel, txt).clicked() {
                                                    state.selected_id = Some(cust.list_id.clone());
                                                    bridge.send(RpcRequest::GetCustomerTxns {
                                                        customer_id: cust.list_id.clone(),
                                                    });
                                                }
                                            });
                                            row.col(|ui| {
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.monospace(cust.balance.to_string());
                                                });
                                            });
                                        });
                                    }
                                });
                        });
                });
            });

        // Right pane: Customer Information + Transactions table (`CentersColumns.dat`)
        ui.vertical(|ui| {
            ui.set_width(right_w);
            let selected = snap
                .customers
                .iter()
                .find(|c| Some(&c.list_id) == state.selected_id.as_ref());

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
                            if let Some(c) = selected {
                                ui.horizontal(|ui| {
                                    ui.heading(RichText::new(&c.name).color(pal.domain_title));
                                    if ui.small_button("Edit...").clicked() {
                                        state.edit_draft = c.clone();
                                        state.edit_credit_limit = c.credit_limit.to_plain_string();
                                        state.edit_modal_open = true;
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.monospace(
                                            RichText::new(format!("Open Balance: {}", c.balance))
                                                .strong()
                                                .color(pal.green_dark),
                                        );
                                    });
                                });
                            } else {
                                ui.heading("Customer Information");
                            }
                        });

                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 20.0);
                            if let Some(c) = selected {
                                ui.columns(3, |cols| {
                                    cols[0].label(RichText::new("Company / Contact").small().color(pal.text_muted));
                                    cols[0].label(&c.company_name);
                                    cols[0].label(format!("Contact: {}", c.contact));
                                    cols[0].label(format!("Phone: {}", c.phone));
                                    cols[0].label(format!("Email: {}", c.email));

                                    cols[1].label(RichText::new("Bill To").small().color(pal.text_muted));
                                    cols[1].label(c.bill_address.to_multiline());
                                    cols[1].add_space(4.0);
                                    cols[1].label(RichText::new("Ship To").small().color(pal.text_muted));
                                    cols[1].label(c.ship_address.to_multiline());

                                    cols[2].label(RichText::new("Wholesale Terms & Pricing").small().color(pal.text_muted));
                                    cols[2].label(format!("Terms: {}", c.terms_name));
                                    cols[2].label(format!("Price Level: {}", c.price_level_name));
                                    cols[2].label(format!("Sales Rep: {}", c.sales_rep));
                                    cols[2].label(format!("Resale #: {}", c.resale_number));
                                    cols[2].label(format!("Credit Limit: {}", c.credit_limit));
                                });
                            } else {
                                ui.label("Select a customer on the left.");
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
                            ui.horizontal(|ui| {
                                ui.strong(RichText::new("Transactions").color(pal.domain_title));
                                ui.add_space(16.0);
                                ui.label("Show:");
                                let filter_labels = ["All Transactions", "Invoices", "Sales Orders", "Payments"];
                                let sel_lbl = filter_labels
                                    .get(state.txn_filter)
                                    .copied()
                                    .unwrap_or("All Transactions");
                                egui::ComboBox::from_id_salt("cc_txn_filter")
                                    .selected_text(sel_lbl)
                                    .width(135.0)
                                    .show_ui(ui, |ui| {
                                        for (idx, lbl) in filter_labels.iter().enumerate() {
                                            ui.selectable_value(&mut state.txn_filter, idx, *lbl);
                                        }
                                    });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new("Click Invoice # to open in Create Invoices").small().color(pal.text_muted));
                                });
                            });
                        });

                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 12.0);
                            let visible_txns: Vec<_> = snap
                                .selected_customer_txns
                                .iter()
                                .filter(|tx| match state.txn_filter {
                                    1 => tx.kind == TxnKind::Invoice,
                                    2 => tx.kind == TxnKind::SalesOrder,
                                    3 => tx.kind == TxnKind::ReceivePayment,
                                    _ => true,
                                })
                                .collect();

                            TableBuilder::new(ui)
                                .id_salt("cc_txns_tbl")
                                .striped(true)
                                .min_scrolled_height(220.0)
                                .max_scroll_height((total_h - 270.0).max(220.0))
                                .column(Column::exact(96.0))
                                .column(Column::exact(84.0))
                                .column(Column::exact(84.0))
                                .column(Column::exact(125.0))
                                .column(Column::exact(95.0))
                                .column(Column::exact(95.0))
                                .column(Column::remainder().at_least(120.0))
                                .header(22.0, |mut h| {
                                    h.col(|ui| { ui.strong("Type"); });
                                    h.col(|ui| { ui.strong("Num"); });
                                    h.col(|ui| { ui.strong("Date"); });
                                    h.col(|ui| { ui.strong("Account"); });
                                    h.col(|ui| { ui.strong("Amount"); });
                                    h.col(|ui| { ui.strong("Open Bal"); });
                                    h.col(|ui| { ui.strong("Memo"); });
                                })
                                .body(|mut body| {
                                    for tx in visible_txns {
                                        body.row(20.0, |mut row| {
                                            row.col(|ui| { ui.label(tx.kind.label()); });
                                            row.col(|ui| {
                                                if tx.kind == TxnKind::Invoice {
                                                    if ui.link(&tx.ref_number).clicked() {
                                                        action = CustomerAction::OpenExistingInvoice(tx.ref_number.clone());
                                                    }
                                                } else {
                                                    ui.monospace(&tx.ref_number);
                                                }
                                            });
                                            row.col(|ui| { ui.monospace(tx.txn_date.to_string()); });
                                            row.col(|ui| { ui.label(&tx.account_name); });
                                            row.col(|ui| {
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.monospace(tx.amount.to_string());
                                                });
                                            });
                                            row.col(|ui| {
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.monospace(tx.open_balance.to_string());
                                                });
                                            });
                                            row.col(|ui| { ui.label(&tx.memo); });
                                        });
                                    }
                                });
                        });
                });
        });
    });

    // Receive Payment modal
    if state.payment_modal_open {
        let cust = snap
            .customers
            .iter()
            .find(|c| Some(&c.list_id) == state.selected_id.as_ref())
            .cloned();
        if let Some(c) = cust {
            let mut open = state.payment_modal_open;
            egui::Window::new("Receive Payments")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("Received From: {}", c.name));
                    ui.horizontal(|ui| {
                        ui.label("Payment Amount ($):");
                        ui.text_edit_singleline(&mut state.payment_amount);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Reference / Check #:");
                        ui.text_edit_singleline(&mut state.payment_ref);
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Save & Close").color(pal.on_accent)).fill(pal.green))
                            .clicked()
                        {
                            if let Ok(amt) = Money::from_str_dollars(&state.payment_amount) {
                                if amt.cents() > 0 {
                                    let deposit_acct_id = snap
                                        .accounts
                                        .iter()
                                        .find(|a| {
                                            a.list_id == "acct-undeposited"
                                                || a.name.to_ascii_lowercase().contains("undeposited")
                                        })
                                        .or_else(|| {
                                            snap.accounts
                                                .iter()
                                                .find(|a| a.account_type == AccountType::Bank)
                                        })
                                        .map(|a| a.list_id.clone())
                                        .unwrap_or_else(|| "acct-undeposited".into());
                                    let now = chrono::Utc::now();
                                    let pmt = ReceivePayment {
                                        header: TxnHeader {
                                            txn_id: String::new(),
                                            edit_sequence: 0,
                                            kind: TxnKind::ReceivePayment,
                                            ref_number: state.payment_ref.clone(),
                                            txn_date: now.date_naive(),
                                            due_date: None,
                                            ship_date: None,
                                            entity_id: c.list_id.clone(),
                                            entity_name: c.name.clone(),
                                            account_id: deposit_acct_id.clone(),
                                            class_name: String::new(),
                                            po_number: String::new(),
                                            terms_name: String::new(),
                                            sales_rep: c.sales_rep.clone(),
                                            ship_via: String::new(),
                                            fob: String::new(),
                                            memo: "Customer Payment".into(),
                                            created_at: now,
                                            updated_at: now,
                                            is_closed: true,
                                        },
                                        payment_method: "Check".into(),
                                        deposit_to_account_id: deposit_acct_id,
                                        total_amount: amt,
                                        applied: vec![],
                                        unused_credit: Money::ZERO,
                                    };
                                    bridge.send(RpcRequest::PostReceivePayment(pmt));
                                    bridge.send(RpcRequest::ListCustomers(CUSTOMERS_PAGE));
                                    bridge.send(RpcRequest::ListAccounts);
                                    bridge.send(RpcRequest::GetCustomerTxns { customer_id: c.list_id.clone() });
                                    state.payment_modal_open = false;
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            state.payment_modal_open = false;
                        }
                    });
                });
            if !open {
                state.payment_modal_open = false;
            }
        }
    }

    if state.edit_modal_open {
        let mut open = state.edit_modal_open;
        let title = if state.edit_draft.list_id.is_empty() {
            "New Customer & Job"
        } else {
            "Edit Customer"
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .show(ui.ctx(), |ui| {
                egui::Grid::new("cust_edit_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("Customer / Job Name:");
                    ui.text_edit_singleline(&mut state.edit_draft.name);
                    ui.end_row();
                    ui.label("Company Name:");
                    ui.text_edit_singleline(&mut state.edit_draft.company_name);
                    ui.end_row();
                    ui.label("Contact:");
                    ui.text_edit_singleline(&mut state.edit_draft.contact);
                    ui.end_row();
                    ui.label("Phone:");
                    ui.text_edit_singleline(&mut state.edit_draft.phone);
                    ui.end_row();
                    ui.label("Email:");
                    ui.text_edit_singleline(&mut state.edit_draft.email);
                    ui.end_row();
                    ui.label("Bill Street:");
                    ui.text_edit_singleline(&mut state.edit_draft.bill_address.addr1);
                    ui.end_row();
                    ui.label("Bill City / State / Zip:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.bill_address.city).desired_width(120.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.bill_address.state).desired_width(40.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.bill_address.postal_code).desired_width(70.0));
                    });
                    ui.end_row();
                    ui.label("Terms / Sales Rep:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.terms_name).desired_width(110.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.sales_rep).desired_width(80.0));
                    });
                    ui.end_row();
                    ui.label("Credit Limit ($):");
                    ui.text_edit_singleline(&mut state.edit_credit_limit);
                    ui.end_row();
                    ui.label("Active:");
                    ui.checkbox(&mut state.edit_draft.is_active, "Customer is active");
                    ui.end_row();
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Save Customer").color(pal.on_accent)).fill(pal.green))
                        .clicked()
                        && !state.edit_draft.name.trim().is_empty()
                    {
                        let mut cust = state.edit_draft.clone();
                        if cust.full_name.is_empty() {
                            cust.full_name = cust.name.clone();
                        }
                        if cust.company_name.is_empty() {
                            cust.company_name = cust.name.clone();
                        }
                        cust.credit_limit = Money::from_str_dollars(&state.edit_credit_limit).unwrap_or(Money::ZERO);
                        bridge.send(RpcRequest::SaveCustomer(cust));
                        bridge.send(RpcRequest::ListCustomers(CUSTOMERS_PAGE));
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

    action
}

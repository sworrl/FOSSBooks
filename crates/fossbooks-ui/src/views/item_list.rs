use crate::client::{AppSnapshot, BackendBridge, ITEMS_PAGE};
use crate::theme::QbPalette;
use chrono::Utc;
use egui::{CornerRadius, RichText, Stroke};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::reports::ReportKind;
use fossbooks_core::{
    AccountType, BuildAssembly, InventoryAdjustment, Item, ItemKind, Money, TxnHeader, TxnKind,
};
use fossbooks_proto::RpcRequest;
use std::collections::BTreeMap;

pub struct ItemListState {
    pub filter: String,
    pub include_inactive: bool,
    pub selected_id: Option<String>,
    pub edit_modal_open: bool,
    pub edit_draft: Item,
    pub edit_cost: String,
    pub edit_price: String,
    pub edit_reorder: String,
    pub adjust_modal_open: bool,
    pub adj_qty_diff: String,
    pub adj_site: String,
    pub adj_acct_id: String,
    pub adj_memo: String,
    pub build_modal_open: bool,
    pub build_qty: String,
    pub build_site: String,
    pub build_mark_pending: bool,
}

fn blank_item() -> Item {
    Item {
        list_id: String::new(),
        edit_sequence: 0,
        name: String::new(),
        full_name: String::new(),
        sku: String::new(),
        kind: ItemKind::Inventory,
        sales_desc: String::new(),
        purchase_desc: String::new(),
        sales_price: Money(2500),
        purchase_cost: Money(1800),
        uom: "Case".into(),
        income_account_id: "acct-sales".into(),
        cogs_account_id: "acct-cogs".into(),
        asset_account_id: "acct-inventory".into(),
        preferred_vendor_id: None,
        qty_on_hand_millis: 0,
        qty_on_sales_order_millis: 0,
        qty_on_po_millis: 0,
        reorder_point_millis: 10_000,
        site_quantities_millis: BTreeMap::new(),
        bom: Vec::new(),
        lot_tracking: true,
        is_taxable: false,
        is_active: true,
    }
}

impl Default for ItemListState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            include_inactive: false,
            selected_id: None,
            edit_modal_open: false,
            edit_draft: blank_item(),
            edit_cost: "18.00".into(),
            edit_price: "25.00".into(),
            edit_reorder: "10".into(),
            adjust_modal_open: false,
            adj_qty_diff: "-1.0".into(),
            adj_site: String::new(),
            adj_acct_id: String::new(),
            adj_memo: "Cycle count / shrinkage adjustment".into(),
            build_modal_open: false,
            build_qty: "5".into(),
            build_site: String::new(),
            build_mark_pending: false,
        }
    }
}

pub enum ItemListAction {
    None,
    OpenReport(ReportKind),
}

pub fn render_item_list(
    ui: &mut egui::Ui,
    state: &mut ItemListState,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> ItemListAction {
    if state.adj_site.is_empty() {
        if let Some(s) = snap.sites.first() {
            state.adj_site = s.name.clone();
        }
    }
    if state.build_site.is_empty() {
        if let Some(s) = snap.sites.first() {
            state.build_site = s.name.clone();
        }
    }
    if state.adj_acct_id.is_empty() {
        state.adj_acct_id = snap
            .accounts
            .iter()
            .find(|a| a.account_type == AccountType::CostOfGoodsSold)
            .or_else(|| snap.accounts.iter().find(|a| a.account_type == AccountType::Expense))
            .map(|a| a.list_id.clone())
            .unwrap_or_else(|| "acct-cogs".into());
    }
    let mut act = ItemListAction::None;
    let q = state.filter.to_ascii_lowercase();
    let rows: Vec<_> = snap
        .items
        .iter()
        .filter(|i| state.include_inactive || i.is_active)
        .filter(|i| {
            q.is_empty()
                || i.name.to_ascii_lowercase().contains(&q)
                || i.sales_desc.to_ascii_lowercase().contains(&q)
                || i.sku.to_ascii_lowercase().contains(&q)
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
                        ui.strong(RichText::new("Item List (Inventory, Assemblies, Sites & Lots)").color(pal.domain_title));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let tot = snap.metrics.item_count.max(snap.items.len() as u64);
                            ui.label(
                                RichText::new(format!("Showing {} of {tot} items", rows.len()))
                                    .small()
                                    .color(pal.text_muted),
                            );
                        });
                    });
                });

            egui::Frame::NONE
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    TableBuilder::new(ui)
                        .id_salt("item_list_tbl")
                        .striped(true)
                        .min_scrolled_height(320.0)
                        .max_scroll_height(480.0)
                        .column(Column::exact(150.0))
                        .column(Column::remainder().at_least(190.0))
                        .column(Column::exact(125.0))
                        .column(Column::exact(52.0))
                        .column(Column::exact(72.0))
                        .column(Column::exact(68.0))
                        .column(Column::exact(68.0))
                        .column(Column::exact(78.0))
                        .column(Column::exact(78.0))
                        .header(22.0, |mut h| {
                            h.col(|ui| { ui.strong("Name / SKU"); });
                            h.col(|ui| { ui.strong("Description"); });
                            h.col(|ui| { ui.strong("Type"); });
                            h.col(|ui| { ui.strong("U/M"); });
                            h.col(|ui| { ui.strong("On Hand"); });
                            h.col(|ui| { ui.strong("On SO"); });
                            h.col(|ui| { ui.strong("On PO"); });
                            h.col(|ui| { ui.strong("Cost"); });
                            h.col(|ui| { ui.strong("Price"); });
                        })
                        .body(|mut body| {
                            for it in rows {
                                let sel = state.selected_id.as_deref() == Some(&it.list_id);
                                body.row(20.0, |mut row| {
                                    row.set_selected(sel);
                                    row.col(|ui| {
                                        if ui.selectable_label(sel, &it.name).clicked() {
                                            state.selected_id = Some(it.list_id.clone());
                                        }
                                    });
                                    row.col(|ui| { ui.label(&it.sales_desc); });
                                    row.col(|ui| { ui.label(it.kind.label()); });
                                    row.col(|ui| { ui.label(&it.uom); });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(format!("{:.1}", it.qty_on_hand_millis as f64 / 1000.0));
                                        });
                                    });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(format!("{:.1}", it.qty_on_sales_order_millis as f64 / 1000.0));
                                        });
                                    });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(format!("{:.1}", it.qty_on_po_millis as f64 / 1000.0));
                                        });
                                    });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(it.purchase_cost.to_string());
                                        });
                                    });
                                    row.col(|ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(it.sales_price.to_string());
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
                        ui.menu_button("Item v", |ui| {
                            if ui.button("New Item...").clicked() {
                                state.edit_draft = blank_item();
                                state.edit_cost = "18.00".into();
                                state.edit_price = "25.00".into();
                                state.edit_reorder = "10".into();
                                state.edit_modal_open = true;
                                ui.close_menu();
                            }
                            if ui.button("Edit Selected Item...").clicked() {
                                if let Some(it) = snap.items.iter().find(|i| Some(&i.list_id) == state.selected_id.as_ref()) {
                                    state.edit_draft = it.clone();
                                    state.edit_cost = it.purchase_cost.to_plain_string();
                                    state.edit_price = it.sales_price.to_plain_string();
                                    state.edit_reorder = format!("{}", it.reorder_point_millis / 1000);
                                    state.edit_modal_open = true;
                                }
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Refresh Item List").clicked() {
                                bridge.send(RpcRequest::ListItems(ITEMS_PAGE));
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("Activities v", |ui| {
                            if ui.button("Adjust Quantity/Value on Hand...").clicked() {
                                if state.selected_id.is_none() {
                                    state.selected_id = snap.items.first().map(|i| i.list_id.clone());
                                }
                                state.adjust_modal_open = true;
                                ui.close_menu();
                            }
                            if ui.button("Build Assemblies...").clicked() {
                                if let Some(asm) = snap.items.iter().find(|i| i.kind == ItemKind::InventoryAssembly || !i.bom.is_empty()) {
                                    state.selected_id = Some(asm.list_id.clone());
                                } else if state.selected_id.is_none() {
                                    state.selected_id = snap.items.first().map(|i| i.list_id.clone());
                                }
                                state.build_modal_open = true;
                                ui.close_menu();
                            }
                            if ui.button("Refresh Inventory Quantities").clicked() {
                                bridge.send(RpcRequest::ListItems(ITEMS_PAGE));
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("Reports v", |ui| {
                            if ui.button("Inventory Valuation Summary").clicked() {
                                act = ItemListAction::OpenReport(ReportKind::InventoryValuationSummary);
                                ui.close_menu();
                            }
                            if ui.button("Inventory Reorder by Vendor").clicked() {
                                act = ItemListAction::OpenReport(ReportKind::InventoryReorderByVendor);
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

    if let Some(it) = snap
        .items
        .iter()
        .find(|i| Some(&i.list_id) == state.selected_id.as_ref())
    {
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::ZERO)
            .show(ui, |ui| {
                egui::Frame::NONE
                    .fill(pal.form_bg)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(RichText::new(format!("Selected SKU Details: {}", it.name)).color(pal.domain_title));
                    });
                egui::Frame::NONE
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.columns(2, |cols| {
                            cols[0].strong("Warehouse Site Breakdown");
                            if it.site_quantities_millis.is_empty() {
                                cols[0].label(RichText::new("No site quantities tracked").color(pal.text_muted));
                            } else {
                                for (site, qty) in &it.site_quantities_millis {
                                    cols[0].label(format!("{site}: {:.2} {}", *qty as f64 / 1000.0, it.uom));
                                }
                            }

                            cols[1].strong("Bill of Materials (BOM Components)");
                            if it.bom.is_empty() {
                                cols[1].label(RichText::new("Not an assembly item").color(pal.text_muted));
                            } else {
                                for comp in &it.bom {
                                    cols[1].label(format!(
                                        "{} x {:.2} {}",
                                        comp.item_name,
                                        comp.qty_millis as f64 / 1000.0,
                                        comp.uom
                                    ));
                                }
                            }
                        });
                    });
            });
    }

    if state.edit_modal_open {
        let mut open = state.edit_modal_open;
        let title = if state.edit_draft.list_id.is_empty() { "New Item" } else { "Edit Item" };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .default_width(460.0)
            .show(ui.ctx(), |ui| {
                egui::Grid::new("item_edit_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("Item Name / SKU:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.name).desired_width(160.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.sku).desired_width(100.0));
                    });
                    ui.end_row();
                    ui.label("Item Type:");
                    egui::ComboBox::from_id_salt("item_kind_pick")
                        .selected_text(state.edit_draft.kind.label())
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for k in [
                                ItemKind::Inventory,
                                ItemKind::InventoryAssembly,
                                ItemKind::NonInventory,
                                ItemKind::Service,
                                ItemKind::OtherCharge,
                            ] {
                                ui.selectable_value(&mut state.edit_draft.kind, k, k.label());
                            }
                        });
                    ui.end_row();
                    ui.label("Sales Description:");
                    ui.text_edit_singleline(&mut state.edit_draft.sales_desc);
                    ui.end_row();
                    ui.label("Purchase Description:");
                    ui.text_edit_singleline(&mut state.edit_draft.purchase_desc);
                    ui.end_row();
                    ui.label("Cost ($) / Sales Price ($):");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_cost).desired_width(85.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_price).desired_width(85.0));
                    });
                    ui.end_row();
                    ui.label("U/M / Reorder Pt:");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.edit_draft.uom).desired_width(85.0));
                        ui.add(egui::TextEdit::singleline(&mut state.edit_reorder).desired_width(85.0));
                    });
                    ui.end_row();
                    ui.label("Flags:");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut state.edit_draft.lot_tracking, "Lot Tracking");
                        ui.checkbox(&mut state.edit_draft.is_taxable, "Taxable");
                        ui.checkbox(&mut state.edit_draft.is_active, "Active");
                    });
                    ui.end_row();
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Save Item").color(pal.on_accent)).fill(pal.green))
                        .clicked()
                        && !state.edit_draft.name.trim().is_empty()
                    {
                        let mut it = state.edit_draft.clone();
                        if it.full_name.is_empty() {
                            it.full_name = it.name.clone();
                        }
                        if it.purchase_desc.is_empty() {
                            it.purchase_desc = it.sales_desc.clone();
                        }
                        if it.list_id.is_empty() {
                            if let Some(a) = snap
                                .accounts
                                .iter()
                                .find(|a| a.account_type == AccountType::Income)
                            {
                                it.income_account_id = a.list_id.clone();
                            }
                            if let Some(a) = snap
                                .accounts
                                .iter()
                                .find(|a| a.account_type == AccountType::CostOfGoodsSold)
                            {
                                it.cogs_account_id = a.list_id.clone();
                            }
                            if let Some(a) = snap.accounts.iter().find(|a| {
                                a.account_type == AccountType::OtherCurrentAsset
                                    && a.name.to_ascii_lowercase().contains("inventory")
                            }) {
                                it.asset_account_id = a.list_id.clone();
                            }
                        }
                        it.purchase_cost = Money::from_str_dollars(&state.edit_cost).unwrap_or(Money::ZERO);
                        it.sales_price = Money::from_str_dollars(&state.edit_price).unwrap_or(Money::ZERO);
                        it.reorder_point_millis = ((state.edit_reorder.trim().parse::<f64>().unwrap_or(10.0)) * 1000.0).round() as i64;
                        bridge.send(RpcRequest::SaveItem(it));
                        bridge.send(RpcRequest::ListItems(ITEMS_PAGE));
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

    if state.adjust_modal_open {
        let mut open = state.adjust_modal_open;
        if let Some(it) = snap.items.iter().find(|i| Some(&i.list_id) == state.selected_id.as_ref()).cloned() {
            egui::Window::new("Adjust Quantity/Value on Hand")
                .open(&mut open)
                .collapsible(false)
                .show(ui.ctx(), |ui| {
                    ui.strong(format!("Item: {} (Current QOH: {:.2} {})", it.name, it.qty_on_hand_millis as f64 / 1000.0, it.uom));
                    ui.horizontal(|ui| {
                        ui.label("Qty Change (+/-):");
                        ui.add(egui::TextEdit::singleline(&mut state.adj_qty_diff).desired_width(80.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Warehouse Site:");
                        ui.text_edit_singleline(&mut state.adj_site);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Memo:");
                        ui.text_edit_singleline(&mut state.adj_memo);
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Post Inventory Adjustment").color(pal.on_accent)).fill(pal.green))
                            .clicked()
                        {
                            let diff_m = ((state.adj_qty_diff.trim().parse::<f64>().unwrap_or(0.0)) * 1000.0).round() as i64;
                            if diff_m != 0 {
                                let val_chg = it.purchase_cost.mul_qty_millis(diff_m).unwrap_or(Money::ZERO);
                                let now = Utc::now();
                                let adj = InventoryAdjustment {
                                    header: TxnHeader {
                                        txn_id: String::new(),
                                        edit_sequence: 0,
                                        kind: TxnKind::InventoryAdjustment,
                                        ref_number: format!("ADJ-{}", now.timestamp() % 10000),
                                        txn_date: now.date_naive(),
                                        due_date: None,
                                        ship_date: None,
                                        entity_id: String::new(),
                                        entity_name: it.name.clone(),
                                        account_id: state.adj_acct_id.clone(),
                                        class_name: "Wholesale".into(),
                                        po_number: String::new(),
                                        terms_name: String::new(),
                                        sales_rep: String::new(),
                                        ship_via: String::new(),
                                        fob: String::new(),
                                        memo: state.adj_memo.clone(),
                                        created_at: now,
                                        updated_at: now,
                                        is_closed: true,
                                    },
                                    adjustment_account_id: state.adj_acct_id.clone(),
                                    site_name: state.adj_site.clone(),
                                    item_id: it.list_id.clone(),
                                    item_name: it.name.clone(),
                                    qty_diff_millis: diff_m,
                                    unit_cost: it.purchase_cost,
                                    value_change: val_chg,
                                };
                                bridge.send(RpcRequest::AdjustInventory(adj));
                                bridge.send(RpcRequest::ListItems(ITEMS_PAGE));
                                bridge.send(RpcRequest::ListAccounts);
                                state.adjust_modal_open = false;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            state.adjust_modal_open = false;
                        }
                    });
                });
        }
        if !open {
            state.adjust_modal_open = false;
        }
    }

    if state.build_modal_open {
        let mut open = state.build_modal_open;
        if let Some(it) = snap.items.iter().find(|i| Some(&i.list_id) == state.selected_id.as_ref()).cloned() {
            egui::Window::new("Build Assemblies")
                .open(&mut open)
                .collapsible(false)
                .show(ui.ctx(), |ui| {
                    ui.strong(format!("Assembly: {} (On Hand: {:.2})", it.name, it.qty_on_hand_millis as f64 / 1000.0));
                    if it.bom.is_empty() {
                        ui.label(RichText::new("Selected SKU has no BOM components listed (simple inventory addition).").small().color(pal.text_muted));
                    } else {
                        for comp in &it.bom {
                            ui.label(format!("  Component: {} x {:.2} {}", comp.item_name, comp.qty_millis as f64 / 1000.0, comp.uom));
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label("Quantity to Build:");
                        ui.add(egui::TextEdit::singleline(&mut state.build_qty).desired_width(80.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Site:");
                        ui.text_edit_singleline(&mut state.build_site);
                    });
                    ui.checkbox(&mut state.build_mark_pending, "Mark Build Pending (do not deduct components yet)");
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Build & Close").color(pal.on_accent)).fill(pal.green))
                            .clicked()
                        {
                            let q_m = ((state.build_qty.trim().parse::<f64>().unwrap_or(1.0)) * 1000.0).round() as i64;
                            if q_m > 0 {
                                let now = Utc::now();
                                let build = BuildAssembly {
                                    header: TxnHeader {
                                        txn_id: String::new(),
                                        edit_sequence: 0,
                                        kind: TxnKind::BuildAssembly,
                                        ref_number: format!("BLD-{}", now.timestamp() % 10000),
                                        txn_date: now.date_naive(),
                                        due_date: None,
                                        ship_date: None,
                                        entity_id: String::new(),
                                        entity_name: it.name.clone(),
                                        account_id: it.asset_account_id.clone(),
                                        class_name: "Wholesale".into(),
                                        po_number: String::new(),
                                        terms_name: String::new(),
                                        sales_rep: String::new(),
                                        ship_via: String::new(),
                                        fob: String::new(),
                                        memo: format!("Build {} {}", q_m as f64 / 1000.0, it.name),
                                        created_at: now,
                                        updated_at: now,
                                        is_closed: true,
                                    },
                                    assembly_item_id: it.list_id.clone(),
                                    assembly_item_name: it.name.clone(),
                                    qty_to_build_millis: q_m,
                                    site_name: state.build_site.clone(),
                                    mark_pending: state.build_mark_pending,
                                };
                                bridge.send(RpcRequest::BuildAssembly(build));
                                bridge.send(RpcRequest::ListItems(ITEMS_PAGE));
                                state.build_modal_open = false;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            state.build_modal_open = false;
                        }
                    });
                });
        }
        if !open {
            state.build_modal_open = false;
        }
    }

    act
}

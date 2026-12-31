use crate::client::AppSnapshot;
use crate::print_preview::{paint_preview_page, PrintHandle};
use crate::theme::QbPalette;
use chrono::Utc;
use egui::{CornerRadius, RichText, Stroke, TextureHandle};
use fossbooks_core::{
    Address, Customer, Invoice, LineItem, Money, PurchaseOrder, SalesOrder, TxnHeader, TxnKind,
};
use fossbooks_print::{
    build_customer_statement_doc_branded, build_invoice_doc_branded, build_pick_list_doc_branded,
    build_purchase_order_doc_branded, build_sales_order_doc_branded, extract_palette_from_logo,
    FormBranding, LetterheadLayout, PrintDoc, DEFAULT_UPSTREAM_FEED_URL,
};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormPreviewKind {
    #[default]
    Invoice,
    SalesOrder,
    PurchaseOrder,
    PickList,
    Statement,
}

impl FormPreviewKind {
    pub const fn all() -> &'static [FormPreviewKind] {
        &[
            Self::Invoice,
            Self::SalesOrder,
            Self::PurchaseOrder,
            Self::PickList,
            Self::Statement,
        ]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Invoice => "Invoice",
            Self::SalesOrder => "Sales Order",
            Self::PurchaseOrder => "Purchase Order",
            Self::PickList => "Pick List",
            Self::Statement => "Statement",
        }
    }
}

#[derive(Default)]
pub struct FormDesignerState {
    pub preview_kind: FormPreviewKind,
    pub remit_text_buf: Option<String>,
    pub status_msg: String,
    pub status_ok: bool,
    pub logo_textures: HashMap<u64, TextureHandle>,
}

pub enum FormDesignerAction {
    None,
    OpenPrintPreview(PrintDoc),
    SavedBranding,
}

fn sample_line() -> LineItem {
    LineItem {
        line_id: "sample-1".into(),
        item_id: "sample-item".into(),
        item_name: "ITEM-001".into(),
        description: "Sample Line Item".into(),
        qty_millis: 10_000,
        uom: "Case".into(),
        rate: Money(2500),
        amount: Money(25_000),
        taxable: false,
        lot_number: "LOT-001".into(),
        site_name: "Main Warehouse".into(),
        invoiced_qty_millis: 10_000,
        class_name: String::new(),
    }
}

fn build_sample_doc(
    kind: FormPreviewKind,
    branding: &FormBranding,
    snap: &AppSnapshot,
) -> PrintDoc {
    let today = Utc::now().date_naive();
    let now = Utc::now();
    let sample_addr = Address {
        addr1: "100 Commerce Way".into(),
        city: "Sample City".into(),
        state: "PA".into(),
        postal_code: "15000".into(),
        ..Default::default()
    };
    match kind {
        FormPreviewKind::Invoice => {
            if let Some(inv) = snap.invoices.first() {
                build_invoice_doc_branded(branding, inv)
            } else {
                let inv = Invoice {
                    header: TxnHeader {
                        txn_id: "sample-inv".into(),
                        edit_sequence: 0,
                        kind: TxnKind::Invoice,
                        ref_number: "1001".into(),
                        txn_date: today,
                        due_date: Some(today + chrono::Duration::days(14)),
                        ship_date: Some(today),
                        entity_id: "sample-cust".into(),
                        entity_name: "Sample Customer".into(),
                        account_id: "acct-ar".into(),
                        class_name: String::new(),
                        po_number: "PO-1001".into(),
                        terms_name: "Net 14".into(),
                        sales_rep: String::new(),
                        ship_via: String::new(),
                        fob: String::new(),
                        memo: String::new(),
                        created_at: now,
                        updated_at: now,
                        is_closed: false,
                    },
                    bill_address: sample_addr.clone(),
                    ship_address: sample_addr,
                    template_name: "Invoice".into(),
                    lines: vec![sample_line()],
                    subtotal: Money(25_000),
                    tax_rate_bps: 0,
                    tax_amount: Money::ZERO,
                    total: Money(25_000),
                    applied_payments: Money::ZERO,
                    balance_remaining: Money(25_000),
                    customer_message: branding.thank_you_line.clone(),
                    source_sales_order_id: None,
                };
                build_invoice_doc_branded(branding, &inv)
            }
        }
        FormPreviewKind::SalesOrder => {
            if let Some(so) = snap.sales_orders.first() {
                build_sales_order_doc_branded(branding, so)
            } else {
                let so = SalesOrder {
                    header: TxnHeader {
                        txn_id: "sample-so".into(),
                        edit_sequence: 0,
                        kind: TxnKind::SalesOrder,
                        ref_number: "SO-1001".into(),
                        txn_date: today,
                        due_date: None,
                        ship_date: Some(today),
                        entity_id: "sample-cust".into(),
                        entity_name: "Sample Customer".into(),
                        account_id: String::new(),
                        class_name: String::new(),
                        po_number: "PO-1001".into(),
                        terms_name: "Net 14".into(),
                        sales_rep: String::new(),
                        ship_via: String::new(),
                        fob: String::new(),
                        memo: String::new(),
                        created_at: now,
                        updated_at: now,
                        is_closed: false,
                    },
                    bill_address: sample_addr.clone(),
                    ship_address: sample_addr,
                    lines: vec![sample_line()],
                    subtotal: Money(25_000),
                    tax_amount: Money::ZERO,
                    total: Money(25_000),
                    is_manually_closed: false,
                };
                build_sales_order_doc_branded(branding, &so)
            }
        }
        FormPreviewKind::PurchaseOrder => {
            if let Some(po) = snap.purchase_orders.first() {
                build_purchase_order_doc_branded(branding, po)
            } else {
                let po = PurchaseOrder {
                    header: TxnHeader {
                        txn_id: "sample-po".into(),
                        edit_sequence: 0,
                        kind: TxnKind::PurchaseOrder,
                        ref_number: "PO-1001".into(),
                        txn_date: today,
                        due_date: None,
                        ship_date: None,
                        entity_id: "sample-vend".into(),
                        entity_name: "Sample Vendor".into(),
                        account_id: String::new(),
                        class_name: String::new(),
                        po_number: "PO-1001".into(),
                        terms_name: "Net 30".into(),
                        sales_rep: String::new(),
                        ship_via: String::new(),
                        fob: String::new(),
                        memo: String::new(),
                        created_at: now,
                        updated_at: now,
                        is_closed: false,
                    },
                    vendor_address: sample_addr.clone(),
                    ship_to_address: sample_addr,
                    lines: vec![sample_line()],
                    total: Money(25_000),
                    is_received_full: false,
                };
                build_purchase_order_doc_branded(branding, &po)
            }
        }
        FormPreviewKind::PickList => {
            if let Some(so) = snap.sales_orders.first() {
                build_pick_list_doc_branded(branding, so, false)
            } else {
                let so = SalesOrder {
                    header: TxnHeader {
                        txn_id: "sample-so".into(),
                        edit_sequence: 0,
                        kind: TxnKind::SalesOrder,
                        ref_number: "SO-1001".into(),
                        txn_date: today,
                        due_date: None,
                        ship_date: Some(today),
                        entity_id: "sample-cust".into(),
                        entity_name: "Sample Customer".into(),
                        account_id: String::new(),
                        class_name: String::new(),
                        po_number: "PO-1001".into(),
                        terms_name: "Net 14".into(),
                        sales_rep: String::new(),
                        ship_via: String::new(),
                        fob: String::new(),
                        memo: String::new(),
                        created_at: now,
                        updated_at: now,
                        is_closed: false,
                    },
                    bill_address: sample_addr.clone(),
                    ship_address: sample_addr,
                    lines: vec![sample_line()],
                    subtotal: Money(25_000),
                    tax_amount: Money::ZERO,
                    total: Money(25_000),
                    is_manually_closed: false,
                };
                build_pick_list_doc_branded(branding, &so, false)
            }
        }
        FormPreviewKind::Statement => {
            if let Some(c) = snap.customers.first() {
                build_customer_statement_doc_branded(branding, c, &snap.selected_customer_txns)
            } else {
                let c = Customer {
                    list_id: "sample-cust".into(),
                    edit_sequence: 0,
                    name: "Sample Customer".into(),
                    full_name: "Sample Customer".into(),
                    company_name: "Sample Customer".into(),
                    phone: String::new(),
                    alt_phone: String::new(),
                    email: String::new(),
                    contact: String::new(),
                    bill_address: sample_addr.clone(),
                    ship_address: sample_addr,
                    terms_id: None,
                    terms_name: "Net 14".into(),
                    price_level_id: None,
                    price_level_name: String::new(),
                    sales_rep: String::new(),
                    resale_number: String::new(),
                    credit_limit: Money::ZERO,
                    balance: Money(25_000),
                    customer_type: String::new(),
                    is_active: true,
                    notes: String::new(),
                };
                build_customer_statement_doc_branded(branding, &c, &[])
            }
        }
    }
}

pub fn render_form_designer(
    ui: &mut egui::Ui,
    state: &mut FormDesignerState,
    branding: &mut FormBranding,
    snap: &AppSnapshot,
    printer: &dyn PrintHandle,
    pal: &QbPalette,
) -> FormDesignerAction {
    let mut action = FormDesignerAction::None;

    if state.remit_text_buf.is_none() {
        state.remit_text_buf = Some(branding.remit_to_lines.join("\n"));
    }

    // Header Bar
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(RichText::new("FORMS & LETTERHEAD DESIGNER").color(pal.domain_title));
                ui.separator();
                ui.label(
                    RichText::new(
                        "Customize company letterhead, logo, brand palette, columns, and remittance stubs across all forms and PDFs.",
                    )
                    .small()
                    .color(pal.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Save Branding").strong().color(pal.on_accent))
                                .fill(pal.green),
                        )
                        .clicked()
                    {
                        match printer.save_branding(branding) {
                            Ok(msg) => {
                                state.status_msg = msg;
                                state.status_ok = true;
                                action = FormDesignerAction::SavedBranding;
                            }
                            Err(e) => {
                                state.status_msg = e;
                                state.status_ok = false;
                            }
                        }
                    }
                    if ui.button("Print Preview").clicked() {
                        let doc = build_sample_doc(state.preview_kind, branding, snap);
                        action = FormDesignerAction::OpenPrintPreview(doc);
                    }
                    if ui.button("Open Test PDF").clicked() {
                        let doc = build_sample_doc(state.preview_kind, branding, snap);
                        match printer.open_pdf(&doc) {
                            Ok(msg) => {
                                state.status_msg = msg;
                                state.status_ok = true;
                            }
                            Err(e) => {
                                state.status_msg = e;
                                state.status_ok = false;
                            }
                        }
                    }
                    if ui.button("Reset Defaults").clicked() {
                        *branding = FormBranding::default_for_company(&snap.metrics.company_name);
                        state.remit_text_buf = Some(branding.remit_to_lines.join("\n"));
                        state.status_msg = "Reset to generic zero-PII letterhead defaults".into();
                        state.status_ok = true;
                    }
                });
            });
            if !state.status_msg.is_empty() {
                let col = if state.status_ok { pal.green_dark } else { pal.danger_red };
                ui.add_space(2.0);
                ui.label(RichText::new(&state.status_msg).small().color(col));
            }
        });

    ui.add_space(6.0);

    let avail = ui.available_size();
    let left_w = (avail.x * 0.45).clamp(390.0, 520.0);
    let col_h = (avail.y - 12.0).max(320.0);
    let right_w = (avail.x - left_w - 16.0).max(320.0);

    ui.horizontal_top(|ui| {
        // Left Column: Customization Controls (explicit top-down layout inside horizontal_top)
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, col_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::NONE
                    .fill(pal.card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width((left_w - 20.0).max(200.0));
                        ui.set_min_height((col_h - 20.0).max(280.0));
                        egui::ScrollArea::vertical()
                            .id_salt("fb_form_designer_scroll")
                            .max_height((col_h - 28.0).max(260.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.strong(RichText::new("1. Layout & Brand Palette").color(pal.domain_title));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Header Style:");
                            egui::ComboBox::from_id_salt("fb_letterhead_layout")
                                .selected_text(branding.layout.label())
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for &lay in LetterheadLayout::all() {
                                        ui.selectable_value(&mut branding.layout, lay, lay.label());
                                    }
                                });
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Presets:");
                            for (name, pri, acc, band, bdr) in [
                                ("Classic Navy", [30, 58, 95], [44, 112, 22], [232, 239, 247], [184, 196, 210]),
                                ("Emerald", [20, 72, 42], [202, 138, 4], [233, 244, 237], [164, 200, 176]),
                                ("Harvest Gold", [54, 42, 20], [180, 120, 10], [252, 246, 228], [216, 196, 148]),
                                ("Crimson", [112, 28, 36], [42, 64, 92], [248, 236, 238], [212, 182, 188]),
                                ("Graphite", [34, 40, 49], [37, 99, 235], [236, 240, 245], [186, 194, 204]),
                            ] {
                                if ui.small_button(name).clicked() {
                                    branding.primary_rgb = pri;
                                    branding.accent_rgb = acc;
                                    branding.band_fill_rgb = band;
                                    branding.border_rgb = bdr;
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Primary:");
                            ui.color_edit_button_srgb(&mut branding.primary_rgb);
                            ui.label("Accent:");
                            ui.color_edit_button_srgb(&mut branding.accent_rgb);
                            ui.label("Band:");
                            ui.color_edit_button_srgb(&mut branding.band_fill_rgb);
                            ui.label("Border:");
                            ui.color_edit_button_srgb(&mut branding.border_rgb);
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.strong(RichText::new("2. Logo Image (PNG / JPEG)").color(pal.domain_title));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut branding.show_logo, "Show Logo");
                            ui.label("Height (pt):");
                            ui.add(egui::Slider::new(&mut branding.logo_max_height_pt, 22.0..=64.0).fixed_decimals(0));
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut branding.logo_path)
                                    .hint_text("C:\\path\\to\\logo.png")
                                    .desired_width((left_w - 245.0).max(120.0)),
                            );
                            if ui.button("Load").clicked() {
                                match printer.load_logo(&branding.logo_path) {
                                    Ok(img) => {
                                        branding.show_logo = true;
                                        branding.logo_image = Some(img);
                                        state.status_msg = "Loaded letterhead logo image".into();
                                        state.status_ok = true;
                                    }
                                    Err(e) => {
                                        state.status_msg = e;
                                        state.status_ok = false;
                                    }
                                }
                            }
                            if ui.button("Sample Colors").clicked() {
                                if branding.logo_image.is_none() && !branding.logo_path.trim().is_empty() {
                                    if let Ok(img) = printer.load_logo(&branding.logo_path) {
                                        branding.logo_image = Some(img);
                                    }
                                }
                                if let Some(img) = branding.logo_image.as_ref() {
                                    let sampled = extract_palette_from_logo(img);
                                    branding.apply_sampled_palette(sampled);
                                    branding.apply_ui_theme = true;
                                    state.status_msg = "Sampled brand palette from logo artwork".into();
                                    state.status_ok = true;
                                } else {
                                    state.status_msg = "Load a PNG or JPEG logo first to sample colors".into();
                                    state.status_ok = false;
                                }
                            }
                            if ui.button("Clear").clicked() {
                                branding.logo_path.clear();
                                branding.logo_image = None;
                            }
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.strong(RichText::new("3. Company Letterhead & Contact").color(pal.domain_title));
                        ui.add_space(4.0);
                        egui::Grid::new("fb_letterhead_grid")
                            .num_columns(2)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                let fw = (left_w - 135.0).max(180.0);
                                for (lbl, val) in [
                                    ("Company Name:", &mut branding.company_name),
                                    ("Tagline:", &mut branding.tagline),
                                    ("Address Line 1:", &mut branding.address_line1),
                                    ("Address Line 2:", &mut branding.address_line2),
                                    ("City, State ZIP:", &mut branding.city_state_zip),
                                    ("Phone:", &mut branding.phone),
                                    ("Fax:", &mut branding.fax),
                                    ("Email:", &mut branding.email),
                                    ("Website:", &mut branding.website),
                                    ("Tax / Reg ID:", &mut branding.tax_id),
                                ] {
                                    ui.label(lbl);
                                    ui.add(egui::TextEdit::singleline(val).desired_width(fw));
                                    ui.end_row();
                                }
                            });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.strong(RichText::new("4. Form Titles, Watermark & Columns").color(pal.domain_title));
                        ui.add_space(4.0);
                        egui::Grid::new("fb_titles_grid")
                            .num_columns(2)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                let fw = (left_w - 135.0).max(180.0);
                                for (lbl, val) in [
                                    ("Invoice Title:", &mut branding.invoice_title),
                                    ("Sales Order Title:", &mut branding.sales_order_title),
                                    ("PO Title:", &mut branding.purchase_order_title),
                                    ("Pick List Title:", &mut branding.pick_list_title),
                                    ("Statement Title:", &mut branding.statement_title),
                                    ("Watermark Text:", &mut branding.watermark_text),
                                ] {
                                    ui.label(lbl);
                                    ui.add(egui::TextEdit::singleline(val).desired_width(fw));
                                    ui.end_row();
                                }
                            });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut branding.show_ship_to, "Show Ship-To Box");
                            ui.checkbox(&mut branding.show_lot_column, "Lot Column");
                            ui.checkbox(&mut branding.show_uom_column, "U/M Column");
                            ui.checkbox(&mut branding.show_remit_stub, "Remit Stub");
                            ui.checkbox(&mut branding.show_signature_line, "Signature Line");
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.strong(RichText::new("5. Remittance Stub & Footer").color(pal.domain_title));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Remit Heading:");
                            ui.add(
                                egui::TextEdit::singleline(&mut branding.remit_to_title)
                                    .desired_width((left_w - 135.0).max(180.0)),
                            );
                        });
                        ui.label(RichText::new("Remit-To Address Lines:").small());
                        if let Some(buf) = state.remit_text_buf.as_mut() {
                            if ui
                                .add(
                                    egui::TextEdit::multiline(buf)
                                        .desired_rows(3)
                                        .desired_width(left_w - 28.0),
                                )
                                .changed()
                            {
                                branding.remit_to_lines = buf
                                    .lines()
                                    .map(|l| l.trim().to_string())
                                    .filter(|l| !l.is_empty())
                                    .collect();
                            }
                        }
                        ui.horizontal(|ui| {
                            ui.label("Payment Terms Note:");
                            ui.add(
                                egui::TextEdit::singleline(&mut branding.payment_instructions)
                                    .desired_width((left_w - 155.0).max(160.0)),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Thank-You Line:");
                            ui.add(
                                egui::TextEdit::singleline(&mut branding.thank_you_line)
                                    .desired_width((left_w - 135.0).max(180.0)),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Page Footer Note:");
                            ui.add(
                                egui::TextEdit::singleline(&mut branding.footer_note)
                                    .desired_width((left_w - 145.0).max(180.0)),
                            );
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.strong(RichText::new("6. App UI Branding & Upstream Feed").color(pal.domain_title));
                        ui.add_space(4.0);
                        ui.checkbox(
                            &mut branding.apply_ui_theme,
                            "Apply Brand Colors & Display Name to App UI",
                        );
                        ui.horizontal(|ui| {
                            ui.label("App Name:");
                            ui.add(
                                egui::TextEdit::singleline(&mut branding.app_display_name)
                                    .hint_text("FOSSBooks 27")
                                    .desired_width((left_w - 145.0).max(180.0)),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("UI Primary:");
                            ui.color_edit_button_srgb(&mut branding.ui_primary_rgb);
                            ui.label("Accent:");
                            ui.color_edit_button_srgb(&mut branding.ui_accent_rgb);
                            ui.label("Sidebar:");
                            ui.color_edit_button_srgb(&mut branding.ui_sidebar_rgb);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Upstream Feed:");
                            ui.add(
                                egui::TextEdit::singleline(&mut branding.upstream_feed_url)
                                    .hint_text(DEFAULT_UPSTREAM_FEED_URL)
                                    .desired_width((left_w - 155.0).max(160.0)),
                            );
                        });
                        ui.label(
                            RichText::new(
                                "Internal customer branding saves to local FOSSBooks settings; use FOSSBooks Brand Studio for standalone rebranded installers.",
                            )
                            .small()
                            .color(pal.text_muted),
                        );
                                });
                            });
                    });
            },
        );

        // Right Column: Live Form Preview (explicit top-down layout)
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, col_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::NONE
                    .fill(pal.workspace_bg)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width((right_w - 20.0).max(200.0));
                        ui.set_min_height((col_h - 20.0).max(280.0));
                        ui.horizontal(|ui| {
                            ui.strong(RichText::new("Live Preview:").color(pal.domain_title));
                            for &kind in FormPreviewKind::all() {
                                ui.selectable_value(&mut state.preview_kind, kind, kind.label());
                            }
                        });
                        ui.add_space(6.0);
                        let doc = build_sample_doc(state.preview_kind, branding, snap);
                        let pv_avail = ui.available_size();
                        let fit_w = (pv_avail.x - 16.0).max(200.0) / doc.page_width_pt.max(1.0);
                        let fit_h = (pv_avail.y - 16.0).max(200.0) / doc.page_height_pt.max(1.0);
                        let scale = fit_w.min(fit_h).clamp(0.35, 1.20);
                        ui.vertical_centered(|ui| {
                            paint_preview_page(ui, &doc, 0, scale, pal, &mut state.logo_textures);
                        });
                    });
            },
        );
    });

    action
}

pub mod branding;
pub mod ir;
pub mod pdf;
pub mod win_gdi;

pub use branding::{
    encode_multi_ico, extract_palette_from_logo, load_logo_from_path, FormBranding,
    LetterheadLayout, LogoImage, SampledPalette, DEFAULT_UPSTREAM_FEED_URL,
};
pub use ir::{
    build_check_doc, build_check_doc_branded, build_customer_statement_doc,
    build_customer_statement_doc_branded, build_invoice_doc, build_invoice_doc_branded,
    build_pick_list_doc, build_pick_list_doc_branded, build_purchase_order_doc,
    build_purchase_order_doc_branded, build_report_doc, build_report_doc_branded,
    build_sales_order_doc, build_sales_order_doc_branded, DrawOp, PrintDoc, PrintPage, TextAlign,
};
pub use pdf::render_pdf;
pub use win_gdi::{list_windows_printers, print_doc_win32, save_and_open_pdf, PrinterInfo};

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use fossbooks_core::{Address, Invoice, LineItem, Money, TxnHeader, TxnKind};

    #[test]
    fn invoice_43_lines_paginates_and_renders_valid_pdf() {
        let mut lines = Vec::new();
        for i in 1..=43 {
            lines.push(LineItem {
                line_id: format!("l-{i}"),
                item_id: format!("it-{i}"),
                item_name: format!("Produce Item #{i:02}"),
                description: format!("Fresh Wholesale Pack #{i}"),
                qty_millis: 2000,
                uom: "Case".into(),
                rate: Money(1550),
                amount: Money(3100),
                taxable: false,
                lot_number: format!("LOT-{i:03}"),
                site_name: "Cooler 1".into(),
                invoiced_qty_millis: 2000,
                class_name: "Wholesale".into(),
            });
        }
        let inv = Invoice {
            header: TxnHeader {
                txn_id: "txn-test-43".into(),
                edit_sequence: 1,
                kind: TxnKind::Invoice,
                ref_number: "XPAUM4".into(),
                txn_date: Utc::now().date_naive(),
                due_date: None,
                ship_date: None,
                entity_id: "cust-1".into(),
                entity_name: "Steel Center Vo-Tech".into(),
                account_id: "acct-ar".into(),
                class_name: "Wholesale".into(),
                po_number: "PO-889".into(),
                terms_name: "30 DAYS".into(),
                sales_rep: "AM".into(),
                ship_via: "Company Fleet".into(),
                fob: "Pittsburgh".into(),
                memo: String::new(),
                created_at: Utc::now(),
                updated_at: Utc::now(),
                is_closed: false,
            },
            bill_address: Address {
                addr1: "565 Lewis Run Road".into(),
                city: "Jefferson Hills".into(),
                state: "PA".into(),
                postal_code: "15025".into(),
                ..Default::default()
            },
            ship_address: Address::default(),
            template_name: "WHOLESALE INVOICE".into(),
            lines,
            subtotal: Money(43 * 3100),
            tax_rate_bps: 0,
            tax_amount: Money::ZERO,
            total: Money(43 * 3100),
            applied_payments: Money::ZERO,
            balance_remaining: Money(43 * 3100),
            customer_message: "Thank you for your business.".into(),
            source_sales_order_id: None,
        };

        let doc = build_invoice_doc("Northwind Wholesale Supply", &inv);
        assert!(doc.pages.len() >= 2, "43 lines must span at least 2 pages");
        let pdf_bytes = render_pdf(&doc);
        let text = String::from_utf8_lossy(&pdf_bytes);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("Steel Center Vo-Tech"));
        assert!(text.contains("Page 2 of"));
        assert!(text.trim_end().ends_with("%%EOF"));
    }

    #[test]
    fn report_picklist_and_check_emit_valid_pdfs() {
        use fossbooks_core::reports::{generate_report, ReportInput, ReportKind};
        use fossbooks_core::starter::demo_dataset;
        use fossbooks_core::{CheckTxn, ExpenseLine};
        let ds = demo_dataset();
        let inp = ReportInput {
            company_name: &ds.company_name,
            as_of: Utc::now().date_naive(),
            accounts: &ds.accounts,
            customers: &ds.customers,
            vendors: &ds.vendors,
            items: &ds.items,
            invoices: &ds.invoices,
            sales_orders: &ds.sales_orders,
            purchase_orders: &ds.purchase_orders,
            bills: &[],
        };
        let rep = generate_report(ReportKind::TrialBalance, &inp);
        let r_pdf = render_pdf(&build_report_doc(&ds.company_name, &rep));
        assert!(r_pdf.starts_with(b"%PDF-1.4"));

        let pl_pdf = render_pdf(&build_pick_list_doc(&ds.company_name, &ds.sales_orders[0], false));
        assert!(pl_pdf.starts_with(b"%PDF-1.4"));

        let chk = CheckTxn {
            header: TxnHeader {
                txn_id: "c-1".into(),
                edit_sequence: 1,
                kind: TxnKind::Check,
                ref_number: "1055".into(),
                txn_date: Utc::now().date_naive(),
                due_date: None,
                ship_date: None,
                entity_id: "v-1".into(),
                entity_name: "Power Co".into(),
                account_id: "acct-checking".into(),
                class_name: String::new(),
                po_number: String::new(),
                terms_name: String::new(),
                sales_rep: String::new(),
                ship_via: String::new(),
                fob: String::new(),
                memo: "Electric".into(),
                created_at: Utc::now(),
                updated_at: Utc::now(),
                is_closed: false,
            },
            bank_account_id: "acct-checking".into(),
            payee_name: "Power Co".into(),
            expense_lines: vec![ExpenseLine {
                account_id: "acct-utilities".into(),
                account_name: "Utilities".into(),
                amount: Money(14250),
                memo: "November power".into(),
                class_name: String::new(),
            }],
            item_lines: Vec::new(),
            total: Money(14250),
            to_be_printed: true,
        };
        let c_pdf = render_pdf(&build_check_doc(&ds.company_name, &chk));
        assert!(c_pdf.starts_with(b"%PDF-1.4"));
    }

    #[test]
    fn branded_letterhead_layouts_and_logo_xobject_render_cleanly() {
        use fossbooks_core::starter::demo_dataset;
        let ds = demo_dataset();
        let mut b = FormBranding::default_for_company("Acme Produce Wholesale");
        b.tagline = "Cold Chain Wholesale Since 1995".into();
        b.address_line1 = "100 Market Dock".into();
        b.city_state_zip = "Pittsburgh, PA 15222".into();
        b.phone = "(412) 555-0140".into();
        b.website = "acme-produce.example".into();
        b.show_lot_column = true;
        b.show_remit_stub = true;
        b.show_signature_line = true;
        b.remit_to_lines = vec![
            "Acme Produce Wholesale".into(),
            "PO Box 9001, Pittsburgh, PA 15222".into(),
        ];
        b.payment_instructions = "ACH routing available upon request".into();
        b.watermark_text = "SAMPLE".into();
        // 4x4 RGBA test logo
        let rgba = vec![20u8, 120u8, 60u8, 255u8].repeat(16);
        b.logo_image = Some(LogoImage::from_rgba(4, 4, rgba).unwrap());

        let json = serde_json::to_string(&b).unwrap();
        let rt: FormBranding = serde_json::from_str(&json).unwrap();
        assert_eq!(rt.company_name, "Acme Produce Wholesale");
        assert!(rt.show_remit_stub);

        for &layout in LetterheadLayout::all() {
            b.layout = layout;
            let inv_doc = build_invoice_doc_branded(&b, &ds.invoices[0]);
            let pdf = render_pdf(&inv_doc);
            let s = String::from_utf8_lossy(&pdf);
            assert!(s.starts_with("%PDF-1.4"));
            assert!(s.contains("/Subtype /Image"), "layout {:?} missing image XObject", layout);
            assert!(s.contains("100 Market Dock"), "layout {:?} missing address", layout);
            assert!(s.contains("555-0140"), "layout {:?} missing phone", layout);
            assert!(s.contains("PO Box 9001"), "layout {:?} missing remit stub", layout);
        }

        let po_pdf = render_pdf(&build_purchase_order_doc_branded(&b, &ds.purchase_orders[0]));
        assert!(String::from_utf8_lossy(&po_pdf).contains("Buyer Approval Signature"));
        let st_pdf = render_pdf(&build_customer_statement_doc_branded(&b, &ds.customers[0], &[]));
        assert!(String::from_utf8_lossy(&st_pdf).contains("/Subtype /Image"));
    }

    #[test]
    fn palette_extractor_and_ico_encoder_work_on_chromatic_and_mono_art() {
        // Chromatic artwork: 60% emerald [20, 110, 48], 40% gold [220, 165, 20]
        let mut pixels = Vec::with_capacity(16 * 16 * 4);
        for i in 0..(16 * 16) {
            if i < 154 {
                pixels.extend_from_slice(&[20, 110, 48, 255]);
            } else {
                pixels.extend_from_slice(&[220, 165, 20, 255]);
            }
        }
        let img = LogoImage::from_rgba(16, 16, pixels).unwrap();
        let pal = extract_palette_from_logo(&img);
        assert!(pal.primary_rgb[1] > pal.primary_rgb[0], "expected green primary: {:?}", pal);
        assert!(pal.accent_rgb[0] > 150, "expected gold accent: {:?}", pal);

        let ico = encode_multi_ico(&img).unwrap();
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 6, 0]);
        assert!(ico.len() > 200);

        // Monochrome artwork fallback
        let mono_px = [68u8, 72u8, 80u8, 255u8].repeat(16);
        let mono = LogoImage::from_rgba(4, 4, mono_px).unwrap();
        let mono_pal = extract_palette_from_logo(&mono);
        assert_eq!(mono_pal.primary_rgb, [68, 72, 80]);
    }
}

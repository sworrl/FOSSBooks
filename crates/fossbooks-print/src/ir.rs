use fossbooks_core::{
    CheckTxn, Customer, Invoice, Money, PurchaseOrder, ReportTable, SalesOrder, TxnSummary,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone)]
pub enum DrawOp {
    FillRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgb: [u8; 3],
    },
    StrokeRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgb: [u8; 3],
        width_pt: f32,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        rgb: [u8; 3],
        width_pt: f32,
    },
    Text {
        x: f32,
        y: f32,
        size_pt: f32,
        bold: bool,
        align: TextAlign,
        rgb: [u8; 3],
        text: String,
    },
}

#[derive(Debug, Clone)]
pub struct PrintPage {
    pub ops: Vec<DrawOp>,
}

#[derive(Debug, Clone)]
pub struct PrintDoc {
    pub title: String,
    /// Standard US Letter width in 72pt units (612 pt = 8.5 in).
    pub page_width_pt: f32,
    /// Standard US Letter height in 72pt units (792 pt = 11.0 in).
    pub page_height_pt: f32,
    pub pages: Vec<PrintPage>,
}

impl PrintDoc {
    fn new_letter(title: String) -> Self {
        Self {
            title,
            page_width_pt: 612.0,
            page_height_pt: 792.0,
            pages: Vec::new(),
        }
    }
}

const DARK_INK: [u8; 3] = [28, 36, 48];
const MUTED_INK: [u8; 3] = [96, 110, 128];
const ACCENT_NAVY: [u8; 3] = [30, 58, 95];
const BORDER_GRAY: [u8; 3] = [184, 196, 210];
const BAND_FILL: [u8; 3] = [232, 239, 247];
const ALT_ROW_FILL: [u8; 3] = [247, 250, 253];
const ACCENT_GREEN: [u8; 3] = [44, 112, 22];

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

fn push_common_header(
    ops: &mut Vec<DrawOp>,
    company_name: &str,
    doc_kind: &str,
    ref_num: &str,
    date_str: &str,
    page_num: usize,
    total_pages: usize,
) {
    ops.push(DrawOp::Text {
        x: 36.0,
        y: 36.0,
        size_pt: 15.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: company_name.to_string(),
    });
    ops.push(DrawOp::Text {
        x: 36.0,
        y: 54.0,
        size_pt: 8.5,
        bold: false,
        align: TextAlign::Left,
        rgb: MUTED_INK,
        text: "FOSSBooks 27 Enterprise Manufacturing & Wholesale".into(),
    });

    ops.push(DrawOp::Text {
        x: 576.0,
        y: 34.0,
        size_pt: 18.0,
        bold: true,
        align: TextAlign::Right,
        rgb: ACCENT_NAVY,
        text: doc_kind.to_string(),
    });

    // Date / Doc # mini box
    ops.push(DrawOp::FillRect {
        x: 420.0,
        y: 62.0,
        w: 156.0,
        h: 16.0,
        rgb: BAND_FILL,
    });
    ops.push(DrawOp::StrokeRect {
        x: 420.0,
        y: 62.0,
        w: 156.0,
        h: 34.0,
        rgb: BORDER_GRAY,
        width_pt: 0.75,
    });
    ops.push(DrawOp::Line {
        x1: 498.0,
        y1: 62.0,
        x2: 498.0,
        y2: 96.0,
        rgb: BORDER_GRAY,
        width_pt: 0.75,
    });
    ops.push(DrawOp::Text {
        x: 459.0,
        y: 66.0,
        size_pt: 7.5,
        bold: true,
        align: TextAlign::Center,
        rgb: ACCENT_NAVY,
        text: "DATE".into(),
    });
    ops.push(DrawOp::Text {
        x: 537.0,
        y: 66.0,
        size_pt: 7.5,
        bold: true,
        align: TextAlign::Center,
        rgb: ACCENT_NAVY,
        text: "DOC #".into(),
    });
    ops.push(DrawOp::Text {
        x: 459.0,
        y: 82.0,
        size_pt: 9.0,
        bold: false,
        align: TextAlign::Center,
        rgb: DARK_INK,
        text: date_str.to_string(),
    });
    ops.push(DrawOp::Text {
        x: 537.0,
        y: 82.0,
        size_pt: 9.0,
        bold: true,
        align: TextAlign::Center,
        rgb: DARK_INK,
        text: ref_num.to_string(),
    });

    ops.push(DrawOp::Text {
        x: 576.0,
        y: 756.0,
        size_pt: 8.0,
        bold: false,
        align: TextAlign::Right,
        rgb: MUTED_INK,
        text: format!("Page {page_num} of {total_pages}"),
    });
}

fn push_line_table_header(ops: &mut Vec<DrawOp>, y: f32) {
    ops.push(DrawOp::FillRect {
        x: 36.0,
        y,
        w: 540.0,
        h: 18.0,
        rgb: BAND_FILL,
    });
    ops.push(DrawOp::StrokeRect {
        x: 36.0,
        y,
        w: 540.0,
        h: 18.0,
        rgb: BORDER_GRAY,
        width_pt: 0.75,
    });
    ops.push(DrawOp::Text {
        x: 42.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: "QTY".into(),
    });
    ops.push(DrawOp::Text {
        x: 82.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: "ITEM".into(),
    });
    ops.push(DrawOp::Text {
        x: 204.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: "DESCRIPTION".into(),
    });
    ops.push(DrawOp::Text {
        x: 416.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: "U/M".into(),
    });
    ops.push(DrawOp::Text {
        x: 500.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Right,
        rgb: ACCENT_NAVY,
        text: "RATE".into(),
    });
    ops.push(DrawOp::Text {
        x: 570.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Right,
        rgb: ACCENT_NAVY,
        text: "AMOUNT".into(),
    });
}

/// Builds a multi-page vector PrintDoc for an Invoice.
pub fn build_invoice_doc(company_name: &str, inv: &Invoice) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(format!("Invoice #{}", inv.header.ref_number));
    let lines = &inv.lines;
    let first_page_cap = 22usize;
    let cont_page_cap = 32usize;

    let mut chunks: Vec<&[fossbooks_core::LineItem]> = Vec::new();
    if lines.is_empty() {
        chunks.push(&[]);
    } else if lines.len() <= first_page_cap {
        chunks.push(lines);
    } else {
        chunks.push(&lines[..first_page_cap]);
        let mut pos = first_page_cap;
        while pos < lines.len() {
            let end = (pos + cont_page_cap).min(lines.len());
            chunks.push(&lines[pos..end]);
            pos = end;
        }
    }

    let total_pages = chunks.len();
    for (p_idx, chunk) in chunks.iter().enumerate() {
        let mut ops = Vec::new();
        push_common_header(
            &mut ops,
            company_name,
            "INVOICE",
            &inv.header.ref_number,
            &inv.header.txn_date.to_string(),
            p_idx + 1,
            total_pages,
        );

        let table_top = if p_idx == 0 {
            // Bill To & Ship To boxes
            for (bx, label, addr) in [
                (36.0, "BILL TO", &inv.bill_address),
                (312.0, "SHIP TO", &inv.ship_address),
            ] {
                ops.push(DrawOp::FillRect {
                    x: bx,
                    y: 108.0,
                    w: 264.0,
                    h: 16.0,
                    rgb: BAND_FILL,
                });
                ops.push(DrawOp::StrokeRect {
                    x: bx,
                    y: 108.0,
                    w: 264.0,
                    h: 72.0,
                    rgb: BORDER_GRAY,
                    width_pt: 0.75,
                });
                ops.push(DrawOp::Text {
                    x: bx + 8.0,
                    y: 112.0,
                    size_pt: 7.5,
                    bold: true,
                    align: TextAlign::Left,
                    rgb: ACCENT_NAVY,
                    text: label.into(),
                });
                let mut ml = inv.header.entity_name.clone();
                let addr_str = addr.to_multiline();
                if !addr_str.trim().is_empty() {
                    ml = format!("{}\n{}", inv.header.entity_name, addr_str);
                }
                for (li, line_txt) in ml.lines().take(4).enumerate() {
                    ops.push(DrawOp::Text {
                        x: bx + 8.0,
                        y: 129.0 + (li as f32) * 11.5,
                        size_pt: 8.5,
                        bold: li == 0,
                        align: TextAlign::Left,
                        rgb: DARK_INK,
                        text: truncate_chars(line_txt, 46),
                    });
                }
            }

            // Terms / Rep / PO / Via / FOB bar
            ops.push(DrawOp::FillRect {
                x: 36.0,
                y: 190.0,
                w: 540.0,
                h: 15.0,
                rgb: BAND_FILL,
            });
            ops.push(DrawOp::StrokeRect {
                x: 36.0,
                y: 190.0,
                w: 540.0,
                h: 32.0,
                rgb: BORDER_GRAY,
                width_pt: 0.75,
            });
            let meta_cols = [
                (42.0, "P.O. #", inv.header.po_number.as_str()),
                (140.0, "TERMS", inv.header.terms_name.as_str()),
                (250.0, "REP", inv.header.sales_rep.as_str()),
                (320.0, "VIA", inv.header.ship_via.as_str()),
                (450.0, "F.O.B.", inv.header.fob.as_str()),
            ];
            for (mx, mlabel, mval) in meta_cols {
                ops.push(DrawOp::Text {
                    x: mx,
                    y: 194.0,
                    size_pt: 7.5,
                    bold: true,
                    align: TextAlign::Left,
                    rgb: ACCENT_NAVY,
                    text: mlabel.into(),
                });
                ops.push(DrawOp::Text {
                    x: mx,
                    y: 209.0,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: DARK_INK,
                    text: truncate_chars(mval, 18),
                });
            }
            234.0
        } else {
            ops.push(DrawOp::Text {
                x: 36.0,
                y: 96.0,
                size_pt: 9.0,
                bold: true,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: format!("Customer: {} (Continued)", inv.header.entity_name),
            });
            116.0
        };

        push_line_table_header(&mut ops, table_top);
        let row_h = 18.0_f32;
        let mut y = table_top + 18.0;
        for (idx, line) in chunk.iter().enumerate() {
            if idx % 2 == 1 {
                ops.push(DrawOp::FillRect {
                    x: 36.0,
                    y,
                    w: 540.0,
                    h: row_h,
                    rgb: ALT_ROW_FILL,
                });
            }
            let qty_str = format!("{}", (line.qty_millis as f64) / 1000.0);
            ops.push(DrawOp::Text {
                x: 42.0,
                y: y + 5.0,
                size_pt: 8.5,
                bold: false,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: qty_str,
            });
            ops.push(DrawOp::Text {
                x: 82.0,
                y: y + 5.0,
                size_pt: 8.5,
                bold: true,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: truncate_chars(&line.item_name, 22),
            });
            ops.push(DrawOp::Text {
                x: 204.0,
                y: y + 5.0,
                size_pt: 8.5,
                bold: false,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: truncate_chars(&line.description, 38),
            });
            ops.push(DrawOp::Text {
                x: 416.0,
                y: y + 5.0,
                size_pt: 8.0,
                bold: false,
                align: TextAlign::Left,
                rgb: MUTED_INK,
                text: truncate_chars(&line.uom, 9),
            });
            ops.push(DrawOp::Text {
                x: 500.0,
                y: y + 5.0,
                size_pt: 8.5,
                bold: false,
                align: TextAlign::Right,
                rgb: DARK_INK,
                text: line.rate.to_string(),
            });
            ops.push(DrawOp::Text {
                x: 570.0,
                y: y + 5.0,
                size_pt: 8.5,
                bold: true,
                align: TextAlign::Right,
                rgb: DARK_INK,
                text: line.amount.to_string(),
            });
            ops.push(DrawOp::Line {
                x1: 36.0,
                y1: y + row_h,
                x2: 576.0,
                y2: y + row_h,
                rgb: [228, 234, 240],
                width_pt: 0.4,
            });
            y += row_h;
        }

        if p_idx + 1 == total_pages {
            let box_y = (y + 14.0).min(688.0);
            if !inv.customer_message.is_empty() {
                ops.push(DrawOp::Text {
                    x: 36.0,
                    y: box_y + 10.0,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: truncate_chars(&inv.customer_message, 58),
                });
            }
            ops.push(DrawOp::FillRect {
                x: 376.0,
                y: box_y,
                w: 200.0,
                h: 54.0,
                rgb: BAND_FILL,
            });
            ops.push(DrawOp::StrokeRect {
                x: 376.0,
                y: box_y,
                w: 200.0,
                h: 54.0,
                rgb: BORDER_GRAY,
                width_pt: 0.9,
            });
            ops.push(DrawOp::Text {
                x: 386.0,
                y: box_y + 9.0,
                size_pt: 9.0,
                bold: true,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: "TOTAL".into(),
            });
            ops.push(DrawOp::Text {
                x: 566.0,
                y: box_y + 9.0,
                size_pt: 11.5,
                bold: true,
                align: TextAlign::Right,
                rgb: ACCENT_GREEN,
                text: inv.total.to_string(),
            });
            ops.push(DrawOp::Text {
                x: 386.0,
                y: box_y + 30.0,
                size_pt: 8.5,
                bold: false,
                align: TextAlign::Left,
                rgb: MUTED_INK,
                text: "BALANCE DUE".into(),
            });
            ops.push(DrawOp::Text {
                x: 566.0,
                y: box_y + 30.0,
                size_pt: 9.5,
                bold: true,
                align: TextAlign::Right,
                rgb: DARK_INK,
                text: inv.balance_remaining.to_string(),
            });
        }

        ops.push(DrawOp::Text {
            x: 36.0,
            y: 756.0,
            size_pt: 8.0,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: format!("Printed with FOSSBooks 27 Vector Print Engine | Template: {}", inv.template_name),
        });

        doc.pages.push(PrintPage { ops });
    }
    doc
}

pub fn build_sales_order_doc(company_name: &str, so: &SalesOrder) -> PrintDoc {
    let fake_inv = Invoice {
        header: so.header.clone(),
        bill_address: so.bill_address.clone(),
        ship_address: so.ship_address.clone(),
        template_name: "Wholesale Sales Order".into(),
        lines: so.lines.clone(),
        subtotal: so.subtotal,
        tax_rate_bps: 0,
        tax_amount: Money::ZERO,
        total: so.total,
        applied_payments: Money::ZERO,
        balance_remaining: so.total,
        customer_message: so.header.memo.clone(),
        source_sales_order_id: None,
    };
    let mut doc = build_invoice_doc(company_name, &fake_inv);
    doc.title = format!("Sales Order #{}", so.header.ref_number);
    for page in &mut doc.pages {
        for op in &mut page.ops {
            if let DrawOp::Text { text, .. } = op {
                if text == "INVOICE" {
                    *text = "SALES ORDER".into();
                }
            }
        }
    }
    doc
}

pub fn build_purchase_order_doc(company_name: &str, po: &PurchaseOrder) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(format!("Purchase Order #{}", po.header.ref_number));
    let mut ops = Vec::new();
    push_common_header(
        &mut ops,
        company_name,
        "PURCHASE ORDER",
        &po.header.ref_number,
        &po.header.txn_date.to_string(),
        1,
        1,
    );
    ops.push(DrawOp::Text {
        x: 36.0,
        y: 112.0,
        size_pt: 10.0,
        bold: true,
        align: TextAlign::Left,
        rgb: DARK_INK,
        text: format!("Vendor: {}", po.header.entity_name),
    });
    push_line_table_header(&mut ops, 140.0);
    let mut y = 158.0;
    for line in po.lines.iter().take(28) {
        ops.push(DrawOp::Text {
            x: 42.0,
            y: y + 5.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: format!("{}", (line.qty_millis as f64) / 1000.0),
        });
        ops.push(DrawOp::Text {
            x: 82.0,
            y: y + 5.0,
            size_pt: 8.5,
            bold: true,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: truncate_chars(&line.item_name, 22),
        });
        ops.push(DrawOp::Text {
            x: 204.0,
            y: y + 5.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: truncate_chars(&line.description, 38),
        });
        ops.push(DrawOp::Text {
            x: 500.0,
            y: y + 5.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Right,
            rgb: DARK_INK,
            text: line.rate.to_string(),
        });
        ops.push(DrawOp::Text {
            x: 570.0,
            y: y + 5.0,
            size_pt: 8.5,
            bold: true,
            align: TextAlign::Right,
            rgb: DARK_INK,
            text: line.amount.to_string(),
        });
        y += 18.0;
    }
    ops.push(DrawOp::Text {
        x: 566.0,
        y: (y + 18.0).min(710.0),
        size_pt: 11.5,
        bold: true,
        align: TextAlign::Right,
        rgb: ACCENT_GREEN,
        text: format!("TOTAL: {}", po.total),
    });
    doc.pages.push(PrintPage { ops });
    doc
}

pub fn build_customer_statement_doc(
    company_name: &str,
    cust: &Customer,
    txns: &[TxnSummary],
) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(format!("Statement - {}", cust.name));
    let mut ops = Vec::new();
    push_common_header(
        &mut ops,
        company_name,
        "STATEMENT",
        &cust.name,
        &chrono::Utc::now().date_naive().to_string(),
        1,
        1,
    );
    ops.push(DrawOp::Text {
        x: 36.0,
        y: 110.0,
        size_pt: 10.5,
        bold: true,
        align: TextAlign::Left,
        rgb: DARK_INK,
        text: cust.name.clone(),
    });
    ops.push(DrawOp::Text {
        x: 576.0,
        y: 110.0,
        size_pt: 11.0,
        bold: true,
        align: TextAlign::Right,
        rgb: ACCENT_GREEN,
        text: format!("Open Balance: {}", cust.balance),
    });
    let mut y = 148.0;
    ops.push(DrawOp::FillRect {
        x: 36.0,
        y,
        w: 540.0,
        h: 18.0,
        rgb: BAND_FILL,
    });
    ops.push(DrawOp::Text {
        x: 44.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: "DATE".into(),
    });
    ops.push(DrawOp::Text {
        x: 130.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: "TRANSACTION #".into(),
    });
    ops.push(DrawOp::Text {
        x: 270.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: ACCENT_NAVY,
        text: "TERMS".into(),
    });
    ops.push(DrawOp::Text {
        x: 470.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Right,
        rgb: ACCENT_NAVY,
        text: "AMOUNT".into(),
    });
    ops.push(DrawOp::Text {
        x: 570.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Right,
        rgb: ACCENT_NAVY,
        text: "OPEN BAL".into(),
    });
    y += 20.0;
    for t in txns.iter().take(28) {
        ops.push(DrawOp::Text {
            x: 44.0,
            y: y + 4.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: t.txn_date.to_string(),
        });
        ops.push(DrawOp::Text {
            x: 130.0,
            y: y + 4.0,
            size_pt: 8.5,
            bold: true,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: t.ref_number.clone(),
        });
        ops.push(DrawOp::Text {
            x: 270.0,
            y: y + 4.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: t.terms_name.clone(),
        });
        ops.push(DrawOp::Text {
            x: 470.0,
            y: y + 4.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Right,
            rgb: DARK_INK,
            text: t.amount.to_string(),
        });
        ops.push(DrawOp::Text {
            x: 570.0,
            y: y + 4.0,
            size_pt: 8.5,
            bold: true,
            align: TextAlign::Right,
            rgb: DARK_INK,
            text: t.open_balance.to_string(),
        });
        y += 17.0;
    }
    doc.pages.push(PrintPage { ops });
    doc
}

/// Builds a multi-page vector PrintDoc for any QuickBooks ReportTable.
pub fn build_report_doc(company_name: &str, report: &ReportTable) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(report.title.clone());
    let rows_per_page = 34usize;
    let total_pages = report.rows.len().max(1).div_ceil(rows_per_page);
    let col_count = report.columns.len().max(1);
    let total_weight: f32 = report.columns.iter().map(|c| c.width_weight.max(0.2)).sum::<f32>().max(1.0);
    let usable_w = 540.0_f32;

    let mut col_x = Vec::with_capacity(col_count);
    let mut col_w = Vec::with_capacity(col_count);
    let mut cur_x = 36.0_f32;
    for c in &report.columns {
        let w = usable_w * (c.width_weight.max(0.2) / total_weight);
        col_x.push(cur_x);
        col_w.push(w);
        cur_x += w;
    }

    for p_idx in 0..total_pages {
        let start = p_idx * rows_per_page;
        let end = (start + rows_per_page).min(report.rows.len());
        let mut ops = Vec::new();
        push_common_header(
            &mut ops,
            company_name,
            "REPORT",
            &report.qb_id,
            &report.subtitle,
            p_idx + 1,
            total_pages,
        );
        ops.push(DrawOp::Text {
            x: 36.0,
            y: 78.0,
            size_pt: 12.0,
            bold: true,
            align: TextAlign::Left,
            rgb: ACCENT_NAVY,
            text: truncate_chars(&report.title, 58),
        });
        ops.push(DrawOp::Text {
            x: 36.0,
            y: 95.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: truncate_chars(&report.subtitle, 82),
        });

        let hdr_y = 114.0_f32;
        ops.push(DrawOp::FillRect {
            x: 36.0,
            y: hdr_y,
            w: usable_w,
            h: 18.0,
            rgb: BAND_FILL,
        });
        for (i, c) in report.columns.iter().enumerate() {
            let max_ch = ((col_w[i] / 5.0) as usize).max(6);
            let tx = if c.align_right { col_x[i] + col_w[i] - 4.0 } else { col_x[i] + 4.0 };
            ops.push(DrawOp::Text {
                x: tx,
                y: hdr_y + 5.0,
                size_pt: 8.0,
                bold: true,
                align: if c.align_right { TextAlign::Right } else { TextAlign::Left },
                rgb: ACCENT_NAVY,
                text: truncate_chars(&c.title, max_ch),
            });
        }

        let mut y = hdr_y + 21.0;
        for (r_idx, row) in report.rows[start..end].iter().enumerate() {
            if row.is_total {
                ops.push(DrawOp::Line {
                    x1: 36.0,
                    y1: y - 1.0,
                    x2: 576.0,
                    y2: y - 1.0,
                    rgb: ACCENT_NAVY,
                    width_pt: 0.7,
                });
                ops.push(DrawOp::FillRect {
                    x: 36.0,
                    y,
                    w: usable_w,
                    h: 16.0,
                    rgb: BAND_FILL,
                });
            } else if r_idx % 2 == 1 {
                ops.push(DrawOp::FillRect {
                    x: 36.0,
                    y,
                    w: usable_w,
                    h: 16.0,
                    rgb: ALT_ROW_FILL,
                });
            }

            for (i, c) in report.columns.iter().enumerate() {
                let raw = row.cells.get(i).map(|s| s.as_str()).unwrap_or("");
                if raw.is_empty() {
                    continue;
                }
                let max_ch = ((col_w[i] / 4.8) as usize).max(8);
                let tx = if c.align_right { col_x[i] + col_w[i] - 4.0 } else { col_x[i] + 4.0 };
                ops.push(DrawOp::Text {
                    x: tx,
                    y: y + 4.0,
                    size_pt: 8.0,
                    bold: row.is_section || row.is_total,
                    align: if c.align_right { TextAlign::Right } else { TextAlign::Left },
                    rgb: if row.is_section || row.is_total { ACCENT_NAVY } else { DARK_INK },
                    text: truncate_chars(raw, max_ch),
                });
            }
            y += 16.5;
        }

        ops.push(DrawOp::Text {
            x: 36.0,
            y: 752.0,
            size_pt: 8.0,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: truncate_chars(&report.footer_note, 90),
        });
        doc.pages.push(PrintPage { ops });
    }
    doc
}

/// Builds a Wholesale Pick List / Packing Slip PrintDoc from a Sales Order.
pub fn build_pick_list_doc(company_name: &str, so: &SalesOrder, hide_prices: bool) -> PrintDoc {
    let title = if hide_prices {
        format!("Packing Slip SO #{}", so.header.ref_number)
    } else {
        format!("Pick List SO #{}", so.header.ref_number)
    };
    let mut doc = PrintDoc::new_letter(title);
    let mut ops = Vec::new();
    push_common_header(
        &mut ops,
        company_name,
        if hide_prices { "PACKING SLIP" } else { "WAREHOUSE PICK LIST" },
        &so.header.ref_number,
        &so.header.txn_date.to_string(),
        1,
        1,
    );
    ops.push(DrawOp::Text {
        x: 36.0,
        y: 86.0,
        size_pt: 10.0,
        bold: true,
        align: TextAlign::Left,
        rgb: DARK_INK,
        text: format!("Ship To: {}  |  Ship Via: {}  |  PO #: {}", so.header.entity_name, so.header.ship_via, so.header.po_number),
    });

    let mut y = 112.0;
    ops.push(DrawOp::FillRect { x: 36.0, y, w: 540.0, h: 19.0, rgb: BAND_FILL });
    ops.push(DrawOp::Text { x: 42.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: "PICKED".into() });
    ops.push(DrawOp::Text { x: 88.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: "ORD QTY".into() });
    ops.push(DrawOp::Text { x: 145.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: "U/M".into() });
    ops.push(DrawOp::Text { x: 185.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: "ITEM / DESCRIPTION".into() });
    ops.push(DrawOp::Text { x: 440.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: "SITE / LOT".into() });
    if !hide_prices {
        ops.push(DrawOp::Text { x: 570.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Right, rgb: ACCENT_NAVY, text: "AMOUNT".into() });
    }
    y += 22.0;

    for (idx, ln) in so.lines.iter().take(28).enumerate() {
        if idx % 2 == 1 {
            ops.push(DrawOp::FillRect { x: 36.0, y, w: 540.0, h: 17.0, rgb: ALT_ROW_FILL });
        }
        ops.push(DrawOp::StrokeRect { x: 46.0, y: y + 3.0, w: 10.0, h: 10.0, rgb: DARK_INK, width_pt: 0.8 });
        ops.push(DrawOp::Text { x: 88.0, y: y + 4.0, size_pt: 8.5, bold: true, align: TextAlign::Left, rgb: DARK_INK, text: format!("{:.2}", ln.qty_millis as f64 / 1000.0) });
        ops.push(DrawOp::Text { x: 145.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: DARK_INK, text: ln.uom.clone() });
        ops.push(DrawOp::Text { x: 185.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: DARK_INK, text: truncate_chars(&format!("{} - {}", ln.item_name, ln.description), 40) });
        let site_lot = if ln.lot_number.is_empty() { ln.site_name.clone() } else { format!("{} ({})", ln.site_name, ln.lot_number) };
        ops.push(DrawOp::Text { x: 440.0, y: y + 4.0, size_pt: 8.0, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: truncate_chars(&site_lot, 18) });
        if !hide_prices {
            ops.push(DrawOp::Text { x: 570.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Right, rgb: DARK_INK, text: ln.amount.to_string() });
        }
        y += 17.5;
    }
    doc.pages.push(PrintPage { ops });
    doc
}

/// Builds a printable Voucher Check PrintDoc (check face + remittance stub).
pub fn build_check_doc(company_name: &str, chk: &CheckTxn) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(format!("Check #{}", chk.header.ref_number));
    let mut ops = Vec::new();
    // Top Check Face (standard 3.5" high = 252pt)
    ops.push(DrawOp::StrokeRect { x: 36.0, y: 36.0, w: 540.0, h: 240.0, rgb: BORDER_GRAY, width_pt: 1.0 });
    ops.push(DrawOp::Text { x: 52.0, y: 50.0, size_pt: 13.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: company_name.into() });
    ops.push(DrawOp::Text { x: 560.0, y: 50.0, size_pt: 12.0, bold: true, align: TextAlign::Right, rgb: DARK_INK, text: format!("CHECK NO. {}", chk.header.ref_number) });
    ops.push(DrawOp::Text { x: 560.0, y: 74.0, size_pt: 9.5, bold: false, align: TextAlign::Right, rgb: DARK_INK, text: format!("DATE: {}", chk.header.txn_date) });

    ops.push(DrawOp::Text { x: 52.0, y: 112.0, size_pt: 9.0, bold: true, align: TextAlign::Left, rgb: MUTED_INK, text: "PAY TO THE ORDER OF:".into() });
    ops.push(DrawOp::Text { x: 175.0, y: 110.0, size_pt: 11.5, bold: true, align: TextAlign::Left, rgb: DARK_INK, text: chk.payee_name.clone() });
    ops.push(DrawOp::StrokeRect { x: 448.0, y: 102.0, w: 112.0, h: 24.0, rgb: ACCENT_NAVY, width_pt: 1.0 });
    ops.push(DrawOp::Text { x: 554.0, y: 108.0, size_pt: 11.5, bold: true, align: TextAlign::Right, rgb: ACCENT_NAVY, text: chk.total.to_string() });

    let words = format!("*** EXACTLY {} DOLLARS AND {:02}/100 ***", chk.total.cents().abs() / 100, chk.total.cents().abs() % 100);
    ops.push(DrawOp::Text { x: 52.0, y: 146.0, size_pt: 9.5, bold: true, align: TextAlign::Left, rgb: DARK_INK, text: words });
    ops.push(DrawOp::Line { x1: 52.0, y1: 162.0, x2: 520.0, y2: 162.0, rgb: BORDER_GRAY, width_pt: 0.8 });
    ops.push(DrawOp::Text { x: 52.0, y: 220.0, size_pt: 9.0, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: format!("MEMO: {}", chk.header.memo) });
    ops.push(DrawOp::Line { x1: 350.0, y1: 235.0, x2: 558.0, y2: 235.0, rgb: DARK_INK, width_pt: 0.9 });
    ops.push(DrawOp::Text { x: 454.0, y: 240.0, size_pt: 7.5, bold: false, align: TextAlign::Center, rgb: MUTED_INK, text: "AUTHORIZED SIGNATURE".into() });

    // Lower Voucher Stub
    ops.push(DrawOp::Text { x: 36.0, y: 310.0, size_pt: 10.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: format!("REMITTANCE VOUCHER | Check #{} | {}", chk.header.ref_number, chk.payee_name) });
    let mut y = 334.0;
    ops.push(DrawOp::FillRect { x: 36.0, y, w: 540.0, h: 18.0, rgb: BAND_FILL });
    ops.push(DrawOp::Text { x: 44.0, y: y + 4.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: "ACCOUNT / ITEM".into() });
    ops.push(DrawOp::Text { x: 220.0, y: y + 4.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: ACCENT_NAVY, text: "MEMO".into() });
    ops.push(DrawOp::Text { x: 568.0, y: y + 4.0, size_pt: 8.0, bold: true, align: TextAlign::Right, rgb: ACCENT_NAVY, text: "AMOUNT".into() });
    y += 20.0;
    for ex in &chk.expense_lines {
        ops.push(DrawOp::Text { x: 44.0, y: y + 3.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: DARK_INK, text: ex.account_name.clone() });
        ops.push(DrawOp::Text { x: 220.0, y: y + 3.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: ex.memo.clone() });
        ops.push(DrawOp::Text { x: 568.0, y: y + 3.0, size_pt: 8.5, bold: false, align: TextAlign::Right, rgb: DARK_INK, text: ex.amount.to_string() });
        y += 17.0;
    }
    doc.pages.push(PrintPage { ops });
    doc
}

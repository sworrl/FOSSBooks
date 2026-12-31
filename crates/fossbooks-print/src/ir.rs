use crate::branding::{FormBranding, LetterheadLayout};
use fossbooks_core::{
    CheckTxn, Customer, Invoice, Money, PurchaseOrder, ReportTable, SalesOrder, TxnSummary,
};
use std::sync::Arc;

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
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        width_px: u32,
        height_px: u32,
        rgba: Arc<Vec<u8>>,
        cache_key: u64,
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
const ALT_ROW_FILL: [u8; 3] = [247, 250, 253];
const WHITE: [u8; 3] = [255, 255, 255];

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

fn logo_box_size(branding: &FormBranding, max_w: f32) -> Option<(f32, f32, &crate::branding::LogoImage)> {
    if !branding.show_logo {
        return None;
    }
    let img = branding.logo_image.as_ref()?;
    let max_h = branding.logo_max_height_pt.clamp(22.0, 68.0);
    let aspect = (img.width_px as f32 / img.height_px.max(1) as f32).clamp(0.3, 4.5);
    let mut w = max_h * aspect;
    let mut h = max_h;
    if w > max_w {
        w = max_w;
        h = (w / aspect).max(16.0);
    }
    Some((w, h, img))
}

fn push_date_doc_box(
    ops: &mut Vec<DrawOp>,
    branding: &FormBranding,
    x: f32,
    y: f32,
    date_str: &str,
    ref_num: &str,
) {
    ops.push(DrawOp::FillRect {
        x,
        y,
        w: 156.0,
        h: 16.0,
        rgb: branding.band_fill_rgb,
    });
    ops.push(DrawOp::StrokeRect {
        x,
        y,
        w: 156.0,
        h: 34.0,
        rgb: branding.border_rgb,
        width_pt: 0.75,
    });
    ops.push(DrawOp::Line {
        x1: x + 78.0,
        y1: y,
        x2: x + 78.0,
        y2: y + 34.0,
        rgb: branding.border_rgb,
        width_pt: 0.75,
    });
    ops.push(DrawOp::Text {
        x: x + 39.0,
        y: y + 4.0,
        size_pt: 7.5,
        bold: true,
        align: TextAlign::Center,
        rgb: branding.primary_rgb,
        text: "DATE".into(),
    });
    ops.push(DrawOp::Text {
        x: x + 117.0,
        y: y + 4.0,
        size_pt: 7.5,
        bold: true,
        align: TextAlign::Center,
        rgb: branding.primary_rgb,
        text: "DOC #".into(),
    });
    ops.push(DrawOp::Text {
        x: x + 39.0,
        y: y + 20.0,
        size_pt: 8.8,
        bold: false,
        align: TextAlign::Center,
        rgb: DARK_INK,
        text: truncate_chars(date_str, 13),
    });
    ops.push(DrawOp::Text {
        x: x + 117.0,
        y: y + 20.0,
        size_pt: 9.0,
        bold: true,
        align: TextAlign::Center,
        rgb: DARK_INK,
        text: truncate_chars(ref_num, 13),
    });
}

fn push_watermark(ops: &mut Vec<DrawOp>, branding: &FormBranding) {
    let wm = branding.watermark_text.trim();
    if wm.is_empty() {
        return;
    }
    ops.push(DrawOp::Text {
        x: 306.0,
        y: 380.0,
        size_pt: 44.0,
        bold: true,
        align: TextAlign::Center,
        rgb: [236, 240, 246],
        text: truncate_chars(wm, 22),
    });
}

/// Renders the letterhead + title + Date/Doc# block and returns the next clean content Y coordinate.
fn push_branded_header(
    ops: &mut Vec<DrawOp>,
    branding: &FormBranding,
    doc_kind: &str,
    ref_num: &str,
    date_str: &str,
    page_num: usize,
    total_pages: usize,
) -> f32 {
    push_watermark(ops, branding);

    let addr_lines = branding.formatted_address_lines();
    let cname = if branding.company_name.trim().is_empty() {
        "My Company LLC"
    } else {
        branding.company_name.trim()
    };

    let bottom_y = match branding.layout {
        LetterheadLayout::ClassicLeftLogo => {
            let mut text_x = 36.0_f32;
            let mut logo_bottom = 0.0_f32;
            if let Some((lw, lh, img)) = logo_box_size(branding, 118.0) {
                ops.push(DrawOp::Image {
                    x: 36.0,
                    y: 28.0,
                    w: lw,
                    h: lh,
                    width_px: img.width_px,
                    height_px: img.height_px,
                    rgba: img.rgba.clone(),
                    cache_key: img.cache_key,
                });
                text_x = 36.0 + lw + 12.0;
                logo_bottom = 28.0 + lh;
            }
            ops.push(DrawOp::Text {
                x: text_x,
                y: 28.0,
                size_pt: 15.0,
                bold: true,
                align: TextAlign::Left,
                rgb: branding.primary_rgb,
                text: truncate_chars(cname, 40),
            });
            let mut cy = 46.0_f32;
            if !branding.tagline.trim().is_empty() {
                ops.push(DrawOp::Text {
                    x: text_x,
                    y: cy,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: branding.accent_rgb,
                    text: truncate_chars(branding.tagline.trim(), 54),
                });
                cy += 11.0;
            }
            for line in addr_lines.iter().take(4) {
                ops.push(DrawOp::Text {
                    x: text_x,
                    y: cy,
                    size_pt: 8.0,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: truncate_chars(line, 58),
                });
                cy += 10.0;
            }

            ops.push(DrawOp::Text {
                x: 576.0,
                y: 26.0,
                size_pt: 18.0,
                bold: true,
                align: TextAlign::Right,
                rgb: branding.primary_rgb,
                text: doc_kind.to_string(),
            });
            push_date_doc_box(ops, branding, 420.0, 52.0, date_str, ref_num);

            let line_y = (cy + 4.0).max(logo_bottom + 8.0).max(98.0);
            ops.push(DrawOp::Line {
                x1: 36.0,
                y1: line_y,
                x2: 576.0,
                y2: line_y,
                rgb: branding.accent_rgb,
                width_pt: 1.2,
            });
            line_y + 10.0
        }
        LetterheadLayout::ModernBanner => {
            ops.push(DrawOp::FillRect {
                x: 36.0,
                y: 24.0,
                w: 540.0,
                h: 62.0,
                rgb: branding.primary_rgb,
            });
            ops.push(DrawOp::FillRect {
                x: 36.0,
                y: 86.0,
                w: 540.0,
                h: 3.0,
                rgb: branding.accent_rgb,
            });
            let mut text_x = 48.0_f32;
            if let Some((lw, lh, img)) = logo_box_size(branding, 98.0) {
                let lh_fit = lh.min(46.0);
                let lw_fit = lw * (lh_fit / lh.max(1.0));
                ops.push(DrawOp::FillRect {
                    x: 46.0,
                    y: 31.0,
                    w: lw_fit + 6.0,
                    h: lh_fit + 6.0,
                    rgb: WHITE,
                });
                ops.push(DrawOp::Image {
                    x: 49.0,
                    y: 34.0,
                    w: lw_fit,
                    h: lh_fit,
                    width_px: img.width_px,
                    height_px: img.height_px,
                    rgba: img.rgba.clone(),
                    cache_key: img.cache_key,
                });
                text_x = 46.0 + lw_fit + 14.0;
            }
            ops.push(DrawOp::Text {
                x: text_x,
                y: 34.0,
                size_pt: 15.0,
                bold: true,
                align: TextAlign::Left,
                rgb: WHITE,
                text: truncate_chars(cname, 36),
            });
            if !branding.tagline.trim().is_empty() {
                ops.push(DrawOp::Text {
                    x: text_x,
                    y: 54.0,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: [224, 234, 246],
                    text: truncate_chars(branding.tagline.trim(), 50),
                });
            }
            ops.push(DrawOp::Text {
                x: 564.0,
                y: 36.0,
                size_pt: 17.5,
                bold: true,
                align: TextAlign::Right,
                rgb: WHITE,
                text: doc_kind.to_string(),
            });
            let mut cy = 95.0_f32;
            for line in addr_lines.iter().take(3) {
                ops.push(DrawOp::Text {
                    x: 36.0,
                    y: cy,
                    size_pt: 8.0,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: truncate_chars(line, 64),
                });
                cy += 10.5;
            }
            push_date_doc_box(ops, branding, 420.0, 94.0, date_str, ref_num);
            cy.max(132.0) + 6.0
        }
        LetterheadLayout::CenteredFormal => {
            let mut cy = 24.0_f32;
            if let Some((lw, lh, img)) = logo_box_size(branding, 120.0) {
                let lh_fit = lh.min(38.0);
                let lw_fit = lw * (lh_fit / lh.max(1.0));
                ops.push(DrawOp::Image {
                    x: 306.0 - lw_fit * 0.5,
                    y: cy,
                    w: lw_fit,
                    h: lh_fit,
                    width_px: img.width_px,
                    height_px: img.height_px,
                    rgba: img.rgba.clone(),
                    cache_key: img.cache_key,
                });
                cy += lh_fit + 4.0;
            }
            ops.push(DrawOp::Text {
                x: 306.0,
                y: cy,
                size_pt: 15.5,
                bold: true,
                align: TextAlign::Center,
                rgb: branding.primary_rgb,
                text: truncate_chars(cname, 46),
            });
            cy += 17.0;
            if !branding.tagline.trim().is_empty() {
                ops.push(DrawOp::Text {
                    x: 306.0,
                    y: cy,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Center,
                    rgb: branding.accent_rgb,
                    text: truncate_chars(branding.tagline.trim(), 66),
                });
                cy += 10.5;
            }
            if !addr_lines.is_empty() {
                ops.push(DrawOp::Text {
                    x: 306.0,
                    y: cy,
                    size_pt: 8.0,
                    bold: false,
                    align: TextAlign::Center,
                    rgb: MUTED_INK,
                    text: truncate_chars(&addr_lines.join("  |  "), 92),
                });
                cy += 11.0;
            }
            ops.push(DrawOp::Line {
                x1: 36.0,
                y1: cy + 2.0,
                x2: 576.0,
                y2: cy + 2.0,
                rgb: branding.primary_rgb,
                width_pt: 1.0,
            });
            cy += 8.0;
            ops.push(DrawOp::Text {
                x: 36.0,
                y: cy + 6.0,
                size_pt: 15.0,
                bold: true,
                align: TextAlign::Left,
                rgb: branding.primary_rgb,
                text: doc_kind.to_string(),
            });
            push_date_doc_box(ops, branding, 420.0, cy, date_str, ref_num);
            cy + 40.0
        }
        LetterheadLayout::CompactWholesale => {
            let mut text_x = 36.0_f32;
            if let Some((lw, lh, img)) = logo_box_size(branding, 76.0) {
                let lh_fit = lh.min(28.0);
                let lw_fit = lw * (lh_fit / lh.max(1.0));
                ops.push(DrawOp::Image {
                    x: 36.0,
                    y: 26.0,
                    w: lw_fit,
                    h: lh_fit,
                    width_px: img.width_px,
                    height_px: img.height_px,
                    rgba: img.rgba.clone(),
                    cache_key: img.cache_key,
                });
                text_x = 36.0 + lw_fit + 8.0;
            }
            ops.push(DrawOp::Text {
                x: text_x,
                y: 26.0,
                size_pt: 13.5,
                bold: true,
                align: TextAlign::Left,
                rgb: branding.primary_rgb,
                text: truncate_chars(cname, 42),
            });
            if !addr_lines.is_empty() {
                ops.push(DrawOp::Text {
                    x: text_x,
                    y: 42.0,
                    size_pt: 7.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: truncate_chars(&addr_lines.join("  |  "), 68),
                });
            }
            ops.push(DrawOp::Text {
                x: 576.0,
                y: 24.0,
                size_pt: 15.0,
                bold: true,
                align: TextAlign::Right,
                rgb: branding.primary_rgb,
                text: format!("{doc_kind} #{ref_num}"),
            });
            ops.push(DrawOp::Text {
                x: 576.0,
                y: 43.0,
                size_pt: 8.5,
                bold: false,
                align: TextAlign::Right,
                rgb: DARK_INK,
                text: format!("Date: {date_str}"),
            });
            ops.push(DrawOp::Line {
                x1: 36.0,
                y1: 58.0,
                x2: 576.0,
                y2: 58.0,
                rgb: branding.border_rgb,
                width_pt: 0.9,
            });
            66.0
        }
    };

    ops.push(DrawOp::Text {
        x: 576.0,
        y: 760.0,
        size_pt: 8.0,
        bold: false,
        align: TextAlign::Right,
        rgb: MUTED_INK,
        text: format!("Page {page_num} of {total_pages}"),
    });

    bottom_y
}

fn push_branded_footer(ops: &mut Vec<DrawOp>, branding: &FormBranding, note_override: Option<&str>) {
    let footer = note_override
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(branding.footer_note.as_str());
    ops.push(DrawOp::Text {
        x: 36.0,
        y: 760.0,
        size_pt: 8.0,
        bold: false,
        align: TextAlign::Left,
        rgb: MUTED_INK,
        text: truncate_chars(footer.trim(), 78),
    });
}

fn push_line_table_header(ops: &mut Vec<DrawOp>, branding: &FormBranding, y: f32) {
    ops.push(DrawOp::FillRect {
        x: 36.0,
        y,
        w: 540.0,
        h: 18.0,
        rgb: branding.band_fill_rgb,
    });
    ops.push(DrawOp::StrokeRect {
        x: 36.0,
        y,
        w: 540.0,
        h: 18.0,
        rgb: branding.border_rgb,
        width_pt: 0.75,
    });
    ops.push(DrawOp::Text {
        x: 42.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: branding.primary_rgb,
        text: "QTY".into(),
    });
    ops.push(DrawOp::Text {
        x: 82.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: branding.primary_rgb,
        text: "ITEM".into(),
    });
    ops.push(DrawOp::Text {
        x: 196.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Left,
        rgb: branding.primary_rgb,
        text: "DESCRIPTION".into(),
    });
    if branding.show_lot_column {
        ops.push(DrawOp::Text {
            x: 364.0,
            y: y + 5.0,
            size_pt: 8.0,
            bold: true,
            align: TextAlign::Left,
            rgb: branding.primary_rgb,
            text: "LOT".into(),
        });
    }
    if branding.show_uom_column {
        ops.push(DrawOp::Text {
            x: 424.0,
            y: y + 5.0,
            size_pt: 8.0,
            bold: true,
            align: TextAlign::Left,
            rgb: branding.primary_rgb,
            text: "U/M".into(),
        });
    }
    ops.push(DrawOp::Text {
        x: 500.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Right,
        rgb: branding.primary_rgb,
        text: "RATE".into(),
    });
    ops.push(DrawOp::Text {
        x: 570.0,
        y: y + 5.0,
        size_pt: 8.0,
        bold: true,
        align: TextAlign::Right,
        rgb: branding.primary_rgb,
        text: "AMOUNT".into(),
    });
}

fn push_line_row(ops: &mut Vec<DrawOp>, branding: &FormBranding, idx: usize, line: &fossbooks_core::LineItem, y: f32, row_h: f32) {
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
        text: truncate_chars(&line.item_name, 20),
    });
    let desc_max = match (branding.show_lot_column, branding.show_uom_column) {
        (true, true) => 28,
        (true, false) => 36,
        (false, true) => 38,
        (false, false) => 46,
    };
    ops.push(DrawOp::Text {
        x: 196.0,
        y: y + 5.0,
        size_pt: 8.5,
        bold: false,
        align: TextAlign::Left,
        rgb: DARK_INK,
        text: truncate_chars(&line.description, desc_max),
    });
    if branding.show_lot_column && !line.lot_number.is_empty() {
        ops.push(DrawOp::Text {
            x: 364.0,
            y: y + 5.0,
            size_pt: 8.0,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: truncate_chars(&line.lot_number, 10),
        });
    }
    if branding.show_uom_column {
        ops.push(DrawOp::Text {
            x: 424.0,
            y: y + 5.0,
            size_pt: 8.0,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: truncate_chars(&line.uom, 9),
        });
    }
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
}

fn push_remit_and_signature(
    ops: &mut Vec<DrawOp>,
    branding: &FormBranding,
    start_y: f32,
    doc_ref: &str,
    entity_name: &str,
    balance: Money,
) {
    let mut y = start_y;
    if branding.show_signature_line && y + 26.0 <= 748.0 {
        ops.push(DrawOp::Line {
            x1: 36.0,
            y1: y + 14.0,
            x2: 246.0,
            y2: y + 14.0,
            rgb: DARK_INK,
            width_pt: 0.8,
        });
        ops.push(DrawOp::Text {
            x: 36.0,
            y: y + 18.0,
            size_pt: 7.5,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: "Received / Authorized Signature & Date".into(),
        });
        y += 30.0;
    }

    if branding.show_remit_stub && y + 86.0 <= 752.0 {
        let stub_y = y.max(636.0).min(662.0);
        ops.push(DrawOp::Line {
            x1: 36.0,
            y1: stub_y,
            x2: 576.0,
            y2: stub_y,
            rgb: branding.border_rgb,
            width_pt: 0.8,
        });
        ops.push(DrawOp::Text {
            x: 306.0,
            y: stub_y - 9.0,
            size_pt: 7.0,
            bold: true,
            align: TextAlign::Center,
            rgb: MUTED_INK,
            text: "DETACH AND RETURN THIS PORTION WITH REMITTANCE".into(),
        });
        let box_y = stub_y + 6.0;
        ops.push(DrawOp::FillRect {
            x: 36.0,
            y: box_y,
            w: 540.0,
            h: 72.0,
            rgb: ALT_ROW_FILL,
        });
        ops.push(DrawOp::StrokeRect {
            x: 36.0,
            y: box_y,
            w: 540.0,
            h: 72.0,
            rgb: branding.border_rgb,
            width_pt: 0.75,
        });
        let rtitle = if branding.remit_to_title.trim().is_empty() {
            "REMIT PAYMENT TO"
        } else {
            branding.remit_to_title.trim()
        };
        ops.push(DrawOp::Text {
            x: 46.0,
            y: box_y + 7.0,
            size_pt: 8.0,
            bold: true,
            align: TextAlign::Left,
            rgb: branding.primary_rgb,
            text: truncate_chars(rtitle, 40),
        });
        let remit_lines: Vec<String> = if branding.remit_to_lines.is_empty() {
            let mut v = vec![branding.company_name.clone()];
            v.extend(branding.formatted_address_lines().into_iter().take(3));
            v
        } else {
            branding.remit_to_lines.clone()
        };
        for (idx, line) in remit_lines.iter().take(4).enumerate() {
            ops.push(DrawOp::Text {
                x: 46.0,
                y: box_y + 19.0 + (idx as f32) * 11.0,
                size_pt: 8.2,
                bold: idx == 0,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: truncate_chars(line, 48),
            });
        }

        ops.push(DrawOp::Text {
            x: 340.0,
            y: box_y + 9.0,
            size_pt: 8.0,
            bold: true,
            align: TextAlign::Left,
            rgb: branding.primary_rgb,
            text: truncate_chars(&format!("CUSTOMER: {entity_name}"), 34),
        });
        ops.push(DrawOp::Text {
            x: 340.0,
            y: box_y + 22.0,
            size_pt: 8.2,
            bold: false,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: format!("DOC #: {doc_ref}"),
        });
        ops.push(DrawOp::Text {
            x: 566.0,
            y: box_y + 22.0,
            size_pt: 9.5,
            bold: true,
            align: TextAlign::Right,
            rgb: branding.accent_rgb,
            text: format!("DUE: {balance}"),
        });
        if !branding.payment_instructions.trim().is_empty() {
            ops.push(DrawOp::Text {
                x: 340.0,
                y: box_y + 39.0,
                size_pt: 7.8,
                bold: false,
                align: TextAlign::Left,
                rgb: MUTED_INK,
                text: truncate_chars(branding.payment_instructions.trim(), 42),
            });
        }
    }
}

/// Builds a branded multi-page vector PrintDoc for an Invoice.
pub fn build_invoice_doc_branded(branding: &FormBranding, inv: &Invoice) -> PrintDoc {
    build_invoice_like_doc(
        branding,
        inv,
        &format!("Invoice #{}", inv.header.ref_number),
        &branding.invoice_title,
        false,
    )
}

pub fn build_invoice_doc(company_name: &str, inv: &Invoice) -> PrintDoc {
    let branding = FormBranding::default_for_company(company_name);
    build_invoice_doc_branded(&branding, inv)
}

fn build_invoice_like_doc(
    branding: &FormBranding,
    inv: &Invoice,
    doc_title: &str,
    header_kind: &str,
    hide_balance_due: bool,
) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(doc_title.to_string());
    let lines = &inv.lines;
    let first_page_cap = if branding.show_remit_stub { 19usize } else { 22usize };
    let cont_page_cap = 31usize;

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
        let hdr_kind = if header_kind.trim().is_empty() {
            "INVOICE"
        } else {
            header_kind.trim()
        };
        let hdr_bottom = push_branded_header(
            &mut ops,
            branding,
            hdr_kind,
            &inv.header.ref_number,
            &inv.header.txn_date.to_string(),
            p_idx + 1,
            total_pages,
        );

        let table_top = if p_idx == 0 {
            let addr_y = hdr_bottom.max(106.0);
            if branding.show_ship_to {
                for (bx, label, addr) in [
                    (36.0, "BILL TO", &inv.bill_address),
                    (312.0, "SHIP TO", &inv.ship_address),
                ] {
                    ops.push(DrawOp::FillRect {
                        x: bx,
                        y: addr_y,
                        w: 264.0,
                        h: 16.0,
                        rgb: branding.band_fill_rgb,
                    });
                    ops.push(DrawOp::StrokeRect {
                        x: bx,
                        y: addr_y,
                        w: 264.0,
                        h: 70.0,
                        rgb: branding.border_rgb,
                        width_pt: 0.75,
                    });
                    ops.push(DrawOp::Text {
                        x: bx + 8.0,
                        y: addr_y + 4.0,
                        size_pt: 7.5,
                        bold: true,
                        align: TextAlign::Left,
                        rgb: branding.primary_rgb,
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
                            y: addr_y + 20.0 + (li as f32) * 11.5,
                            size_pt: 8.5,
                            bold: li == 0,
                            align: TextAlign::Left,
                            rgb: DARK_INK,
                            text: truncate_chars(line_txt, 46),
                        });
                    }
                }
            } else {
                ops.push(DrawOp::FillRect {
                    x: 36.0,
                    y: addr_y,
                    w: 540.0,
                    h: 16.0,
                    rgb: branding.band_fill_rgb,
                });
                ops.push(DrawOp::StrokeRect {
                    x: 36.0,
                    y: addr_y,
                    w: 540.0,
                    h: 70.0,
                    rgb: branding.border_rgb,
                    width_pt: 0.75,
                });
                ops.push(DrawOp::Text {
                    x: 44.0,
                    y: addr_y + 4.0,
                    size_pt: 7.5,
                    bold: true,
                    align: TextAlign::Left,
                    rgb: branding.primary_rgb,
                    text: "BILL TO".into(),
                });
                let mut ml = inv.header.entity_name.clone();
                let addr_str = inv.bill_address.to_multiline();
                if !addr_str.trim().is_empty() {
                    ml = format!("{}\n{}", inv.header.entity_name, addr_str);
                }
                for (li, line_txt) in ml.lines().take(4).enumerate() {
                    ops.push(DrawOp::Text {
                        x: 44.0,
                        y: addr_y + 20.0 + (li as f32) * 11.5,
                        size_pt: 8.5,
                        bold: li == 0,
                        align: TextAlign::Left,
                        rgb: DARK_INK,
                        text: truncate_chars(line_txt, 80),
                    });
                }
            }

            let meta_y = addr_y + 78.0;
            ops.push(DrawOp::FillRect {
                x: 36.0,
                y: meta_y,
                w: 540.0,
                h: 15.0,
                rgb: branding.band_fill_rgb,
            });
            ops.push(DrawOp::StrokeRect {
                x: 36.0,
                y: meta_y,
                w: 540.0,
                h: 32.0,
                rgb: branding.border_rgb,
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
                    y: meta_y + 4.0,
                    size_pt: 7.5,
                    bold: true,
                    align: TextAlign::Left,
                    rgb: branding.primary_rgb,
                    text: mlabel.into(),
                });
                ops.push(DrawOp::Text {
                    x: mx,
                    y: meta_y + 19.0,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: DARK_INK,
                    text: truncate_chars(mval, 18),
                });
            }
            meta_y + 40.0
        } else {
            ops.push(DrawOp::Text {
                x: 36.0,
                y: hdr_bottom.max(100.0),
                size_pt: 9.0,
                bold: true,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: format!("Customer: {} (Continued)", inv.header.entity_name),
            });
            hdr_bottom.max(100.0) + 18.0
        };

        push_line_table_header(&mut ops, branding, table_top);
        let row_h = 18.0_f32;
        let mut y = table_top + 18.0;
        for (idx, line) in chunk.iter().enumerate() {
            push_line_row(&mut ops, branding, idx, line, y, row_h);
            y += row_h;
        }

        if p_idx + 1 == total_pages {
            let max_box_y = if branding.show_remit_stub { 588.0 } else { 670.0 };
            let box_y = (y + 12.0).min(max_box_y);
            let msg = if !inv.customer_message.trim().is_empty() {
                inv.customer_message.trim()
            } else {
                branding.thank_you_line.trim()
            };
            if !msg.is_empty() {
                ops.push(DrawOp::Text {
                    x: 36.0,
                    y: box_y + 8.0,
                    size_pt: 8.5,
                    bold: true,
                    align: TextAlign::Left,
                    rgb: branding.accent_rgb,
                    text: truncate_chars(msg, 56),
                });
            }
            if !branding.payment_instructions.trim().is_empty() && !branding.show_remit_stub {
                ops.push(DrawOp::Text {
                    x: 36.0,
                    y: box_y + 24.0,
                    size_pt: 8.0,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: truncate_chars(branding.payment_instructions.trim(), 58),
                });
            }

            let box_h = if inv.tax_amount.cents() != 0 { 72.0 } else { 54.0 };
            ops.push(DrawOp::FillRect {
                x: 376.0,
                y: box_y,
                w: 200.0,
                h: box_h,
                rgb: branding.band_fill_rgb,
            });
            ops.push(DrawOp::StrokeRect {
                x: 376.0,
                y: box_y,
                w: 200.0,
                h: box_h,
                rgb: branding.border_rgb,
                width_pt: 0.9,
            });
            let mut ty = box_y + 8.0;
            if inv.tax_amount.cents() != 0 {
                ops.push(DrawOp::Text {
                    x: 386.0,
                    y: ty,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: "SUBTOTAL".into(),
                });
                ops.push(DrawOp::Text {
                    x: 566.0,
                    y: ty,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Right,
                    rgb: DARK_INK,
                    text: inv.subtotal.to_string(),
                });
                ty += 14.0;
                ops.push(DrawOp::Text {
                    x: 386.0,
                    y: ty,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: "TAX".into(),
                });
                ops.push(DrawOp::Text {
                    x: 566.0,
                    y: ty,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Right,
                    rgb: DARK_INK,
                    text: inv.tax_amount.to_string(),
                });
                ty += 15.0;
            }
            ops.push(DrawOp::Text {
                x: 386.0,
                y: ty,
                size_pt: 9.0,
                bold: true,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: "TOTAL".into(),
            });
            ops.push(DrawOp::Text {
                x: 566.0,
                y: ty,
                size_pt: 11.5,
                bold: true,
                align: TextAlign::Right,
                rgb: branding.accent_rgb,
                text: inv.total.to_string(),
            });
            if !hide_balance_due {
                ops.push(DrawOp::Text {
                    x: 386.0,
                    y: ty + 20.0,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: "BALANCE DUE".into(),
                });
                ops.push(DrawOp::Text {
                    x: 566.0,
                    y: ty + 20.0,
                    size_pt: 9.5,
                    bold: true,
                    align: TextAlign::Right,
                    rgb: DARK_INK,
                    text: inv.balance_remaining.to_string(),
                });
            }

            push_remit_and_signature(
                &mut ops,
                branding,
                box_y + box_h + 12.0,
                &inv.header.ref_number,
                &inv.header.entity_name,
                inv.balance_remaining,
            );
        }

        let footer_override = if !inv.template_name.trim().is_empty() && branding.footer_note.trim().is_empty() {
            Some(inv.template_name.as_str())
        } else {
            None
        };
        push_branded_footer(&mut ops, branding, footer_override);

        doc.pages.push(PrintPage { ops });
    }
    doc
}

/// Builds a branded multi-page vector PrintDoc for a Sales Order.
pub fn build_sales_order_doc_branded(branding: &FormBranding, so: &SalesOrder) -> PrintDoc {
    let fake_inv = Invoice {
        header: so.header.clone(),
        bill_address: so.bill_address.clone(),
        ship_address: so.ship_address.clone(),
        template_name: "Wholesale Sales Order".into(),
        lines: so.lines.clone(),
        subtotal: so.subtotal,
        tax_rate_bps: 0,
        tax_amount: so.tax_amount,
        total: so.total,
        applied_payments: Money::ZERO,
        balance_remaining: so.total,
        customer_message: so.header.memo.clone(),
        source_sales_order_id: None,
    };
    let kind = if branding.sales_order_title.trim().is_empty() {
        "SALES ORDER"
    } else {
        branding.sales_order_title.trim()
    };
    build_invoice_like_doc(
        branding,
        &fake_inv,
        &format!("Sales Order #{}", so.header.ref_number),
        kind,
        true,
    )
}

pub fn build_sales_order_doc(company_name: &str, so: &SalesOrder) -> PrintDoc {
    let branding = FormBranding::default_for_company(company_name);
    build_sales_order_doc_branded(&branding, so)
}

/// Builds a branded multi-page Purchase Order PrintDoc (paginates all lines without truncation).
pub fn build_purchase_order_doc_branded(branding: &FormBranding, po: &PurchaseOrder) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(format!("Purchase Order #{}", po.header.ref_number));
    let kind = if branding.purchase_order_title.trim().is_empty() {
        "PURCHASE ORDER"
    } else {
        branding.purchase_order_title.trim()
    };
    let first_cap = 22usize;
    let cont_cap = 30usize;
    let mut chunks: Vec<(usize, usize)> = Vec::new();
    if po.lines.is_empty() {
        chunks.push((0, 0));
    } else {
        let mut s = 0usize;
        while s < po.lines.len() {
            let cap = if chunks.is_empty() { first_cap } else { cont_cap };
            let e = (s + cap).min(po.lines.len());
            chunks.push((s, e));
            s = e;
        }
    }
    let total_pages = chunks.len();
    for (p_idx, (start, end)) in chunks.into_iter().enumerate() {
        let is_first = p_idx == 0;
        let is_last = p_idx + 1 == total_pages;
        let mut ops = Vec::new();
        let hdr_bottom = push_branded_header(
            &mut ops,
            branding,
            kind,
            &po.header.ref_number,
            &po.header.txn_date.to_string(),
            p_idx + 1,
            total_pages,
        );
        let table_y = if is_first {
            let vendor_y = hdr_bottom.max(106.0);
            ops.push(DrawOp::FillRect {
                x: 36.0,
                y: vendor_y,
                w: 540.0,
                h: 16.0,
                rgb: branding.band_fill_rgb,
            });
            ops.push(DrawOp::StrokeRect {
                x: 36.0,
                y: vendor_y,
                w: 540.0,
                h: 44.0,
                rgb: branding.border_rgb,
                width_pt: 0.75,
            });
            ops.push(DrawOp::Text {
                x: 44.0,
                y: vendor_y + 4.0,
                size_pt: 7.5,
                bold: true,
                align: TextAlign::Left,
                rgb: branding.primary_rgb,
                text: "VENDOR".into(),
            });
            ops.push(DrawOp::Text {
                x: 44.0,
                y: vendor_y + 22.0,
                size_pt: 10.0,
                bold: true,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: truncate_chars(&po.header.entity_name, 42),
            });
            if !po.header.terms_name.trim().is_empty() || !po.header.ship_via.trim().is_empty() {
                ops.push(DrawOp::Text {
                    x: 566.0,
                    y: vendor_y + 23.0,
                    size_pt: 8.5,
                    bold: false,
                    align: TextAlign::Right,
                    rgb: MUTED_INK,
                    text: truncate_chars(
                        &format!("Terms: {}  |  Ship Via: {}", po.header.terms_name, po.header.ship_via),
                        40,
                    ),
                });
            }
            vendor_y + 54.0
        } else {
            hdr_bottom.max(106.0)
        };

        push_line_table_header(&mut ops, branding, table_y);
        let mut y = table_y + 18.0;
        for (idx, line) in po.lines[start..end].iter().enumerate() {
            push_line_row(&mut ops, branding, start + idx, line, y, 18.0);
            y += 18.0;
        }
        if is_last {
            let tot_y = (y + 12.0).min(690.0);
            ops.push(DrawOp::FillRect {
                x: 376.0,
                y: tot_y,
                w: 200.0,
                h: 28.0,
                rgb: branding.band_fill_rgb,
            });
            ops.push(DrawOp::StrokeRect {
                x: 376.0,
                y: tot_y,
                w: 200.0,
                h: 28.0,
                rgb: branding.border_rgb,
                width_pt: 0.8,
            });
            ops.push(DrawOp::Text {
                x: 386.0,
                y: tot_y + 8.0,
                size_pt: 9.5,
                bold: true,
                align: TextAlign::Left,
                rgb: DARK_INK,
                text: "TOTAL".into(),
            });
            ops.push(DrawOp::Text {
                x: 566.0,
                y: tot_y + 7.0,
                size_pt: 11.5,
                bold: true,
                align: TextAlign::Right,
                rgb: branding.accent_rgb,
                text: po.total.to_string(),
            });
            if branding.show_signature_line {
                let sig_y = (tot_y + 24.0).min(716.0);
                ops.push(DrawOp::Line {
                    x1: 36.0,
                    y1: sig_y + 12.0,
                    x2: 246.0,
                    y2: sig_y + 12.0,
                    rgb: DARK_INK,
                    width_pt: 0.8,
                });
                ops.push(DrawOp::Text {
                    x: 36.0,
                    y: sig_y + 16.0,
                    size_pt: 7.5,
                    bold: false,
                    align: TextAlign::Left,
                    rgb: MUTED_INK,
                    text: "Buyer Approval Signature & Date".into(),
                });
            }
        }
        push_branded_footer(&mut ops, branding, None);
        doc.pages.push(PrintPage { ops });
    }
    doc
}

pub fn build_purchase_order_doc(company_name: &str, po: &PurchaseOrder) -> PrintDoc {
    let branding = FormBranding::default_for_company(company_name);
    build_purchase_order_doc_branded(&branding, po)
}

/// Builds a branded multi-page Customer Statement PrintDoc.
pub fn build_customer_statement_doc_branded(
    branding: &FormBranding,
    cust: &Customer,
    txns: &[TxnSummary],
) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(format!("Statement - {}", cust.name));
    let kind = if branding.statement_title.trim().is_empty() {
        "STATEMENT"
    } else {
        branding.statement_title.trim()
    };
    let today_str = chrono::Local::now().date_naive().to_string();
    let stmt_ref = if !cust.list_id.trim().is_empty() {
        format!("STMT-{}", truncate_chars(&cust.list_id, 12))
    } else {
        format!("STMT-{today_str}")
    };
    let per_page = 24usize;
    let total_pages = txns.len().max(1).div_ceil(per_page);

    for p_idx in 0..total_pages {
        let start = p_idx * per_page;
        let end = (start + per_page).min(txns.len());
        let is_last = p_idx + 1 == total_pages;
        let mut ops = Vec::new();
        let hdr_bottom = push_branded_header(
            &mut ops,
            branding,
            kind,
            &stmt_ref,
            &today_str,
            p_idx + 1,
            total_pages,
        );
        let info_y = hdr_bottom.max(106.0);
        ops.push(DrawOp::Text {
            x: 36.0,
            y: info_y,
            size_pt: 10.5,
            bold: true,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: truncate_chars(&cust.name, 42),
        });
        ops.push(DrawOp::Text {
            x: 576.0,
            y: info_y,
            size_pt: 11.0,
            bold: true,
            align: TextAlign::Right,
            rgb: branding.accent_rgb,
            text: format!("Open Balance: {}", cust.balance),
        });
        let mut y = info_y + 30.0;
        ops.push(DrawOp::FillRect {
            x: 36.0,
            y,
            w: 540.0,
            h: 18.0,
            rgb: branding.band_fill_rgb,
        });
        ops.push(DrawOp::Text { x: 44.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "DATE".into() });
        ops.push(DrawOp::Text { x: 130.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "TRANSACTION #".into() });
        ops.push(DrawOp::Text { x: 270.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "TERMS".into() });
        ops.push(DrawOp::Text { x: 470.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Right, rgb: branding.primary_rgb, text: "AMOUNT".into() });
        ops.push(DrawOp::Text { x: 570.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Right, rgb: branding.primary_rgb, text: "OPEN BAL".into() });
        y += 20.0;
        for (idx, t) in txns[start..end].iter().enumerate() {
            if idx % 2 == 1 {
                ops.push(DrawOp::FillRect { x: 36.0, y, w: 540.0, h: 17.0, rgb: ALT_ROW_FILL });
            }
            ops.push(DrawOp::Text { x: 44.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: DARK_INK, text: t.txn_date.to_string() });
            ops.push(DrawOp::Text { x: 130.0, y: y + 4.0, size_pt: 8.5, bold: true, align: TextAlign::Left, rgb: DARK_INK, text: truncate_chars(&t.ref_number, 22) });
            ops.push(DrawOp::Text { x: 270.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: truncate_chars(&t.terms_name, 18) });
            ops.push(DrawOp::Text { x: 470.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Right, rgb: DARK_INK, text: t.amount.to_string() });
            ops.push(DrawOp::Text { x: 570.0, y: y + 4.0, size_pt: 8.5, bold: true, align: TextAlign::Right, rgb: DARK_INK, text: t.open_balance.to_string() });
            y += 17.0;
        }
        if is_last {
            push_remit_and_signature(&mut ops, branding, (y + 16.0).min(620.0), "STATEMENT", &cust.name, cust.balance);
        }
        push_branded_footer(&mut ops, branding, None);
        doc.pages.push(PrintPage { ops });
    }
    doc
}

pub fn build_customer_statement_doc(
    company_name: &str,
    cust: &Customer,
    txns: &[TxnSummary],
) -> PrintDoc {
    let branding = FormBranding::default_for_company(company_name);
    build_customer_statement_doc_branded(&branding, cust, txns)
}

/// Builds a branded multi-page vector PrintDoc for any QuickBooks ReportTable.
pub fn build_report_doc_branded(branding: &FormBranding, report: &ReportTable) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(report.title.clone());
    // Reserve conservative vertical budget so every row fits above footer y=736 even with tall logos
    let rows_per_page = 30usize;
    let total_pages = report.rows.len().max(1).div_ceil(rows_per_page);
    let col_count = report.columns.len().max(1);
    let total_weight: f32 = report.columns.iter().map(|c| c.width_weight.max(0.2)).sum::<f32>().max(1.0);
    let usable_w = 540.0_f32;
    let report_date = chrono::Local::now().date_naive().to_string();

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
        let hdr_bottom = push_branded_header(
            &mut ops,
            branding,
            "REPORT",
            &format!("P{}/{}", p_idx + 1, total_pages),
            &report_date,
            p_idx + 1,
            total_pages,
        );
        let title_y = hdr_bottom.max(102.0);
        ops.push(DrawOp::Text {
            x: 36.0,
            y: title_y,
            size_pt: 12.0,
            bold: true,
            align: TextAlign::Left,
            rgb: branding.primary_rgb,
            text: truncate_chars(&report.title, 58),
        });
        ops.push(DrawOp::Text {
            x: 36.0,
            y: title_y + 16.0,
            size_pt: 8.5,
            bold: false,
            align: TextAlign::Left,
            rgb: MUTED_INK,
            text: truncate_chars(&report.subtitle, 82),
        });

        let hdr_y = title_y + 32.0;
        ops.push(DrawOp::FillRect {
            x: 36.0,
            y: hdr_y,
            w: usable_w,
            h: 18.0,
            rgb: branding.band_fill_rgb,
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
                rgb: branding.primary_rgb,
                text: truncate_chars(&c.title, max_ch),
            });
        }

        let mut y = hdr_y + 21.0;
        for (r_idx, row) in report.rows[start..end].iter().enumerate() {
            if y > 736.0 {
                break;
            }
            if row.is_total {
                ops.push(DrawOp::Line {
                    x1: 36.0,
                    y1: y - 1.0,
                    x2: 576.0,
                    y2: y - 1.0,
                    rgb: branding.primary_rgb,
                    width_pt: 0.7,
                });
                ops.push(DrawOp::FillRect {
                    x: 36.0,
                    y,
                    w: usable_w,
                    h: 16.0,
                    rgb: branding.band_fill_rgb,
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
                    rgb: if row.is_section || row.is_total { branding.primary_rgb } else { DARK_INK },
                    text: truncate_chars(raw, max_ch),
                });
            }
            y += 16.5;
        }

        push_branded_footer(&mut ops, branding, Some(&report.footer_note));
        doc.pages.push(PrintPage { ops });
    }
    doc
}

pub fn build_report_doc(company_name: &str, report: &ReportTable) -> PrintDoc {
    let branding = FormBranding::default_for_company(company_name);
    build_report_doc_branded(&branding, report)
}

/// Builds a branded multi-page Wholesale Pick List / Packing Slip PrintDoc from a Sales Order.
pub fn build_pick_list_doc_branded(
    branding: &FormBranding,
    so: &SalesOrder,
    hide_prices: bool,
) -> PrintDoc {
    let title = if hide_prices {
        format!("Packing Slip SO #{}", so.header.ref_number)
    } else {
        format!("Pick List SO #{}", so.header.ref_number)
    };
    let mut doc = PrintDoc::new_letter(title);
    let kind = if hide_prices {
        "PACKING SLIP"
    } else if branding.pick_list_title.trim().is_empty() {
        "WAREHOUSE PICK LIST"
    } else {
        branding.pick_list_title.trim()
    };
    let per_page = 30usize;
    let total_pages = so.lines.len().max(1).div_ceil(per_page);

    for p_idx in 0..total_pages {
        let start = p_idx * per_page;
        let end = (start + per_page).min(so.lines.len());
        let mut ops = Vec::new();
        let hdr_bottom = push_branded_header(
            &mut ops,
            branding,
            kind,
            &so.header.ref_number,
            &so.header.txn_date.to_string(),
            p_idx + 1,
            total_pages,
        );
        let ship_y = hdr_bottom.max(102.0);
        ops.push(DrawOp::Text {
            x: 36.0,
            y: ship_y,
            size_pt: 10.0,
            bold: true,
            align: TextAlign::Left,
            rgb: DARK_INK,
            text: truncate_chars(
                &format!(
                    "Ship To: {}  |  Ship Via: {}  |  PO #: {}",
                    so.header.entity_name, so.header.ship_via, so.header.po_number
                ),
                82,
            ),
        });

        let mut y = ship_y + 22.0;
        ops.push(DrawOp::FillRect { x: 36.0, y, w: 540.0, h: 19.0, rgb: branding.band_fill_rgb });
        ops.push(DrawOp::Text { x: 42.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "PICKED".into() });
        ops.push(DrawOp::Text { x: 88.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "ORD QTY".into() });
        ops.push(DrawOp::Text { x: 145.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "U/M".into() });
        ops.push(DrawOp::Text { x: 185.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "ITEM / DESCRIPTION".into() });
        ops.push(DrawOp::Text { x: 440.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "SITE / LOT".into() });
        if !hide_prices {
            ops.push(DrawOp::Text { x: 570.0, y: y + 5.0, size_pt: 8.0, bold: true, align: TextAlign::Right, rgb: branding.primary_rgb, text: "AMOUNT".into() });
        }
        y += 22.0;

        for (idx, ln) in so.lines[start..end].iter().enumerate() {
            if idx % 2 == 1 {
                ops.push(DrawOp::FillRect { x: 36.0, y, w: 540.0, h: 17.0, rgb: ALT_ROW_FILL });
            }
            ops.push(DrawOp::StrokeRect { x: 46.0, y: y + 3.0, w: 10.0, h: 10.0, rgb: DARK_INK, width_pt: 0.8 });
            ops.push(DrawOp::Text { x: 88.0, y: y + 4.0, size_pt: 8.5, bold: true, align: TextAlign::Left, rgb: DARK_INK, text: format!("{:.2}", ln.qty_millis as f64 / 1000.0) });
            ops.push(DrawOp::Text { x: 145.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: DARK_INK, text: truncate_chars(&ln.uom, 8) });
            ops.push(DrawOp::Text { x: 185.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: DARK_INK, text: truncate_chars(&format!("{} - {}", ln.item_name, ln.description), 40) });
            let site_lot = if ln.lot_number.is_empty() { ln.site_name.clone() } else { format!("{} ({})", ln.site_name, ln.lot_number) };
            ops.push(DrawOp::Text { x: 440.0, y: y + 4.0, size_pt: 8.0, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: truncate_chars(&site_lot, 18) });
            if !hide_prices {
                ops.push(DrawOp::Text { x: 570.0, y: y + 4.0, size_pt: 8.5, bold: false, align: TextAlign::Right, rgb: DARK_INK, text: ln.amount.to_string() });
            }
            y += 17.5;
        }
        push_branded_footer(&mut ops, branding, None);
        doc.pages.push(PrintPage { ops });
    }
    doc
}

pub fn build_pick_list_doc(company_name: &str, so: &SalesOrder, hide_prices: bool) -> PrintDoc {
    let branding = FormBranding::default_for_company(company_name);
    build_pick_list_doc_branded(&branding, so, hide_prices)
}

fn number_to_check_words(mut n: u64) -> String {
    if n == 0 {
        return "ZERO".into();
    }
    const ONES: &[&str] = &[
        "", "ONE", "TWO", "THREE", "FOUR", "FIVE", "SIX", "SEVEN", "EIGHT", "NINE",
        "TEN", "ELEVEN", "TWELVE", "THIRTEEN", "FOURTEEN", "FIFTEEN", "SIXTEEN",
        "SEVENTEEN", "EIGHTEEN", "NINETEEN",
    ];
    const TENS: &[&str] = &[
        "", "", "TWENTY", "THIRTY", "FORTY", "FIFTY", "SIXTY", "SEVENTY", "EIGHTY", "NINETY",
    ];
    const SCALES: &[&str] = &["", "THOUSAND", "MILLION", "BILLION", "TRILLION"];

    fn chunk_words(v: u64) -> String {
        let mut parts = Vec::new();
        let h = (v / 100) as usize;
        let rem = (v % 100) as usize;
        if h > 0 {
            parts.push(format!("{} HUNDRED", ONES[h]));
        }
        if rem >= 20 {
            let t = rem / 10;
            let o = rem % 10;
            if o > 0 {
                parts.push(format!("{}-{}", TENS[t], ONES[o]));
            } else {
                parts.push(TENS[t].to_string());
            }
        } else if rem > 0 {
            parts.push(ONES[rem].to_string());
        }
        parts.join(" ")
    }

    let mut groups = Vec::new();
    let mut scale_idx = 0usize;
    while n > 0 {
        let c = n % 1000;
        if c > 0 {
            let mut w = chunk_words(c);
            if scale_idx < SCALES.len() && !SCALES[scale_idx].is_empty() {
                w.push(' ');
                w.push_str(SCALES[scale_idx]);
            }
            groups.push(w);
        }
        n /= 1000;
        scale_idx += 1;
    }
    groups.reverse();
    groups.join(" ")
}

/// Builds a branded printable Voucher Check PrintDoc (check face + paginated remittance stub covering both expense and item lines).
pub fn build_check_doc_branded(branding: &FormBranding, chk: &CheckTxn) -> PrintDoc {
    let mut doc = PrintDoc::new_letter(format!("Check #{}", chk.header.ref_number));
    let cname = if branding.company_name.trim().is_empty() {
        "My Company LLC"
    } else {
        branding.company_name.trim()
    };

    let mut voucher_rows: Vec<(String, String, Money)> = Vec::new();
    for ex in &chk.expense_lines {
        voucher_rows.push((ex.account_name.clone(), ex.memo.clone(), ex.amount));
    }
    for ln in &chk.item_lines {
        voucher_rows.push((
            ln.item_name.clone(),
            if ln.description.is_empty() {
                format!("{:.2} {}", ln.qty_millis as f64 / 1000.0, ln.uom)
            } else {
                ln.description.clone()
            },
            ln.amount,
        ));
    }

    let first_page_rows = 22usize;
    let cont_page_rows = 34usize;
    let mut page_slices: Vec<(usize, usize)> = Vec::new();
    if voucher_rows.is_empty() {
        page_slices.push((0, 0));
    } else {
        let mut s = 0usize;
        while s < voucher_rows.len() {
            let cap = if page_slices.is_empty() { first_page_rows } else { cont_page_rows };
            let e = (s + cap).min(voucher_rows.len());
            page_slices.push((s, e));
            s = e;
        }
    }

    let total_abs = chk.total.cents().unsigned_abs();
    let dollars = total_abs / 100;
    let cents = total_abs % 100;
    let words = truncate_chars(
        &format!("*** {} DOLLARS AND {:02}/100 ***", number_to_check_words(dollars), cents),
        74,
    );

    for (p_idx, (start, end)) in page_slices.into_iter().enumerate() {
        let mut ops = Vec::new();
        let mut y = if p_idx == 0 {
            // Top Check Face (standard 3.5" high = 252pt)
            ops.push(DrawOp::StrokeRect { x: 36.0, y: 36.0, w: 540.0, h: 240.0, rgb: branding.border_rgb, width_pt: 1.0 });
            let mut text_x = 52.0_f32;
            if let Some((lw, lh, img)) = logo_box_size(branding, 64.0) {
                let lh_fit = lh.min(28.0);
                let lw_fit = lw * (lh_fit / lh.max(1.0));
                ops.push(DrawOp::Image {
                    x: 48.0,
                    y: 44.0,
                    w: lw_fit,
                    h: lh_fit,
                    width_px: img.width_px,
                    height_px: img.height_px,
                    rgba: img.rgba.clone(),
                    cache_key: img.cache_key,
                });
                text_x = 48.0 + lw_fit + 8.0;
            }
            ops.push(DrawOp::Text { x: text_x, y: 46.0, size_pt: 13.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: truncate_chars(cname, 38) });
            if let Some(addr1) = branding.formatted_address_lines().first() {
                ops.push(DrawOp::Text { x: text_x, y: 63.0, size_pt: 8.0, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: truncate_chars(addr1, 44) });
            }
            ops.push(DrawOp::Text { x: 560.0, y: 50.0, size_pt: 12.0, bold: true, align: TextAlign::Right, rgb: DARK_INK, text: format!("CHECK NO. {}", chk.header.ref_number) });
            ops.push(DrawOp::Text { x: 560.0, y: 74.0, size_pt: 9.5, bold: false, align: TextAlign::Right, rgb: DARK_INK, text: format!("DATE: {}", chk.header.txn_date) });

            ops.push(DrawOp::Text { x: 52.0, y: 112.0, size_pt: 9.0, bold: true, align: TextAlign::Left, rgb: MUTED_INK, text: "PAY TO THE ORDER OF:".into() });
            ops.push(DrawOp::Text { x: 175.0, y: 110.0, size_pt: 11.5, bold: true, align: TextAlign::Left, rgb: DARK_INK, text: truncate_chars(&chk.payee_name, 34) });
            ops.push(DrawOp::StrokeRect { x: 444.0, y: 102.0, w: 118.0, h: 24.0, rgb: branding.primary_rgb, width_pt: 1.0 });
            ops.push(DrawOp::Text { x: 556.0, y: 108.0, size_pt: 11.0, bold: true, align: TextAlign::Right, rgb: branding.primary_rgb, text: chk.total.to_string() });

            ops.push(DrawOp::Text { x: 52.0, y: 146.0, size_pt: 9.0, bold: true, align: TextAlign::Left, rgb: DARK_INK, text: words.clone() });
            ops.push(DrawOp::Line { x1: 52.0, y1: 162.0, x2: 520.0, y2: 162.0, rgb: branding.border_rgb, width_pt: 0.8 });
            ops.push(DrawOp::Text { x: 52.0, y: 220.0, size_pt: 9.0, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: truncate_chars(&format!("MEMO: {}", chk.header.memo), 44) });
            ops.push(DrawOp::Line { x1: 350.0, y1: 235.0, x2: 558.0, y2: 235.0, rgb: DARK_INK, width_pt: 0.9 });
            ops.push(DrawOp::Text { x: 454.0, y: 240.0, size_pt: 7.5, bold: false, align: TextAlign::Center, rgb: MUTED_INK, text: "AUTHORIZED SIGNATURE".into() });

            ops.push(DrawOp::Text { x: 36.0, y: 310.0, size_pt: 10.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: truncate_chars(&format!("REMITTANCE VOUCHER | Check #{} | {}", chk.header.ref_number, chk.payee_name), 78) });
            334.0
        } else {
            ops.push(DrawOp::Text { x: 36.0, y: 42.0, size_pt: 10.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: truncate_chars(&format!("REMITTANCE VOUCHER (Cont.) | Check #{} | {}", chk.header.ref_number, chk.payee_name), 78) });
            64.0
        };

        ops.push(DrawOp::FillRect { x: 36.0, y, w: 540.0, h: 18.0, rgb: branding.band_fill_rgb });
        ops.push(DrawOp::Text { x: 44.0, y: y + 4.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "ACCOUNT / ITEM".into() });
        ops.push(DrawOp::Text { x: 220.0, y: y + 4.0, size_pt: 8.0, bold: true, align: TextAlign::Left, rgb: branding.primary_rgb, text: "MEMO / DESCRIPTION".into() });
        ops.push(DrawOp::Text { x: 568.0, y: y + 4.0, size_pt: 8.0, bold: true, align: TextAlign::Right, rgb: branding.primary_rgb, text: "AMOUNT".into() });
        y += 20.0;
        for (acct, memo, amt) in &voucher_rows[start..end] {
            ops.push(DrawOp::Text { x: 44.0, y: y + 3.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: DARK_INK, text: truncate_chars(acct, 28) });
            ops.push(DrawOp::Text { x: 220.0, y: y + 3.0, size_pt: 8.5, bold: false, align: TextAlign::Left, rgb: MUTED_INK, text: truncate_chars(memo, 42) });
            ops.push(DrawOp::Text { x: 568.0, y: y + 3.0, size_pt: 8.5, bold: false, align: TextAlign::Right, rgb: DARK_INK, text: amt.to_string() });
            y += 17.0;
        }
        push_branded_footer(&mut ops, branding, None);
        doc.pages.push(PrintPage { ops });
    }
    doc
}

pub fn build_check_doc(company_name: &str, chk: &CheckTxn) -> PrintDoc {
    let branding = FormBranding::default_for_company(company_name);
    build_check_doc_branded(&branding, chk)
}

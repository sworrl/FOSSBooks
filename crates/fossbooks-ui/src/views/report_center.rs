use crate::client::{refresh_all, AppSnapshot, BackendBridge};
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use chrono::Utc;
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use fossbooks_core::reports::{generate_report, ReportInput, ReportKind};
use fossbooks_print::{build_report_doc_branded, FormBranding, PrintDoc};

pub struct ReportCenterState {
    pub selected: ReportKind,
    pub search: String,
    pub hide_zero_rows: bool,
}

impl Default for ReportCenterState {
    fn default() -> Self {
        Self {
            selected: ReportKind::ProfitAndLoss,
            search: String::new(),
            hide_zero_rows: false,
        }
    }
}

pub enum ReportAction {
    None,
    OpenInvoice(String),
    PrintPreview(PrintDoc),
    ExportCsv { filename: String, csv: String },
}

pub fn render_report_center(
    ui: &mut egui::Ui,
    state: &mut ReportCenterState,
    branding: &FormBranding,
    snap: &AppSnapshot,
    bridge: &mut dyn BackendBridge,
    pal: &QbPalette,
) -> ReportAction {
    let mut act = ReportAction::None;

    let input = ReportInput {
        company_name: &snap.metrics.company_name,
        as_of: Utc::now().date_naive(),
        accounts: &snap.accounts,
        customers: &snap.customers,
        vendors: &snap.vendors,
        items: &snap.items,
        invoices: &snap.invoices,
        sales_orders: &snap.sales_orders,
        purchase_orders: &snap.purchase_orders,
        bills: &snap.bills,
    };
    let report = generate_report(state.selected, &input);
    let build_filtered_report =
        |rep: &fossbooks_core::reports::ReportTable,
         search: &str,
         hide_zero: bool|
         -> fossbooks_core::reports::ReportTable {
            let q = search.trim().to_ascii_lowercase();
            let right_cols: Vec<usize> = rep
                .columns
                .iter()
                .enumerate()
                .filter(|(_, c)| c.align_right)
                .map(|(i, _)| i)
                .collect();
            let rows = rep
                .rows
                .iter()
                .filter(|r| {
                    if r.is_section || r.is_total {
                        return true;
                    }
                    if hide_zero && !right_cols.is_empty() {
                        let all_zero = right_cols.iter().all(|&ci| {
                            let cell = r.cells.get(ci).map(String::as_str).unwrap_or("").trim();
                            cell.is_empty()
                                || cell == "$0.00"
                                || cell == "0.00"
                                || cell == "0.0"
                                || cell == "0"
                        });
                        if all_zero {
                            return false;
                        }
                    }
                    q.is_empty() || r.cells.iter().any(|c| c.to_ascii_lowercase().contains(&q))
                })
                .cloned()
                .collect();
            let mut out = rep.clone();
            out.rows = rows;
            out
        };

    // Top Report Ribbon
    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), ir, QbIcon::Reports, pal.is_dark);
                ui.strong(RichText::new("REPORT CENTER").color(pal.domain_title));
                ui.separator();
                egui::Frame::NONE
                    .fill(pal.band_header)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.monospace(RichText::new(&report.qb_id).small().color(pal.blue_accent));
                    });

                ui.add_space(8.0);
                if ui.button("Print / PDF Preview...").clicked() {
                    let filtered = build_filtered_report(&report, &state.search, state.hide_zero_rows);
                    let doc = build_report_doc_branded(branding, &filtered);
                    act = ReportAction::PrintPreview(doc);
                }
                if ui
                    .add(egui::Button::new(RichText::new("Export CSV").color(pal.on_accent)).fill(pal.green))
                    .clicked()
                {
                    let filtered = build_filtered_report(&report, &state.search, state.hide_zero_rows);
                    let fname = format!("{}.csv", report.qb_id.to_ascii_lowercase());
                    act = ReportAction::ExportCsv {
                        filename: fname,
                        csv: filtered.to_csv(),
                    };
                }
                if ui.button("Refresh Data").clicked() {
                    refresh_all(bridge);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.search).desired_width(170.0));
                    ui.label("Filter Rows:");
                    ui.checkbox(&mut state.hide_zero_rows, "Hide $0.00");
                });
            });
        });

    ui.add_space(6.0);

    let total_w = ui.available_width();
    let total_h = ui.available_height().max(520.0);
    let left_w = (total_w * 0.25).clamp(220.0, 290.0);
    let right_w = (total_w - left_w - 8.0).max(520.0);

    ui.horizontal_top(|ui| {
        // Left: Standard Reports Directory grouped by QB category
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
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.set_width(left_w - 20.0);
                            ui.strong(RichText::new("MEMORIZED & STANDARD REPORTS").small().color(pal.domain_title));
                        });
                    egui::ScrollArea::vertical()
                        .id_salt("rep_cat_scroll")
                        .max_height((total_h - 40.0).max(320.0))
                        .show(ui, |ui| {
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    for cat in [
                                        "Company & Financial",
                                        "Customers & Receivables",
                                        "Vendors & Payables",
                                        "Inventory & Wholesale",
                                    ] {
                                        ui.add_space(4.0);
                                        ui.label(RichText::new(cat).small().strong().color(pal.domain_title));
                                        ui.separator();
                                        for &k in ReportKind::all() {
                                            if k.category() != cat {
                                                continue;
                                            }
                                            let is_sel = state.selected == k;
                                            if ui.selectable_label(is_sel, k.title()).clicked() {
                                                state.selected = k;
                                            }
                                        }
                                    }
                                });
                        });
                });
            });

        // Right: Live Formatted Report Table
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0_f32, pal.domain_border))
            .inner_margin(egui::Margin::ZERO)
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.set_min_height(total_h - 6.0);

                    egui::Frame::NONE
                        .fill(pal.form_bg)
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 24.0);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.heading(RichText::new(&report.title).color(pal.domain_title));
                                    ui.label(RichText::new(&report.subtitle).small().color(pal.text_muted));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new(&report.footer_note).small().color(pal.text_muted));
                                });
                            });
                        });

                    let filtered_table = build_filtered_report(&report, &state.search, state.hide_zero_rows);
                    let filtered_rows: Vec<_> = filtered_table.rows.iter().collect();

                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(right_w - 16.0);
                            let total_weight: f32 = report
                                .columns
                                .iter()
                                .map(|c| c.width_weight.max(0.2))
                                .sum::<f32>()
                                .max(1.0);
                            let tbl_w = (right_w - 32.0).max(400.0);
                            let mut tb = TableBuilder::new(ui)
                                .id_salt(("rep_tbl", report.qb_id.as_str()))
                                .striped(true)
                                .min_scrolled_height(360.0)
                                .max_scroll_height((total_h - 96.0).max(360.0));
                            for col in &report.columns {
                                let w = (tbl_w * (col.width_weight / total_weight)).max(55.0);
                                tb = tb.column(Column::exact(w));
                            }
                            tb.header(22.0, |mut h| {
                                for col in &report.columns {
                                    h.col(|ui| {
                                        if col.align_right {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.strong(RichText::new(&col.title).small().color(pal.domain_title));
                                            });
                                        } else {
                                            ui.strong(RichText::new(&col.title).small().color(pal.domain_title));
                                        }
                                    });
                                }
                            })
                            .body(|mut body| {
                                for row in filtered_rows {
                                    body.row(20.0, |mut tr| {
                                        for (idx, col) in report.columns.iter().enumerate() {
                                            let val = row.cells.get(idx).map(|s| s.as_str()).unwrap_or("");
                                            tr.col(|ui| {
                                                if let Some(ref_no) = (idx == 2).then_some(row.drill_ref.as_ref()).flatten() {
                                                    if ui.link(val).clicked() {
                                                        act = ReportAction::OpenInvoice(ref_no.clone());
                                                    }
                                                } else if col.align_right {
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        let rt = if row.is_total {
                                                            RichText::new(val).monospace().strong().color(pal.green_dark)
                                                        } else {
                                                            RichText::new(val).monospace()
                                                        };
                                                        ui.label(rt);
                                                    });
                                                } else {
                                                    let rt = if row.is_section {
                                                        RichText::new(val).strong().color(pal.blue_accent)
                                                    } else if row.is_total {
                                                        RichText::new(val).strong().color(pal.domain_title)
                                                    } else {
                                                        RichText::new(val)
                                                    };
                                                    ui.label(rt);
                                                }
                                            });
                                        }
                                    });
                                }
                            });
                        });
                });
            });
    });

    act
}

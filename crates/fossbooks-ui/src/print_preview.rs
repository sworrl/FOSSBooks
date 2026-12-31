use crate::theme::QbPalette;
use egui::{
    Align2, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, RichText, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use fossbooks_print::{
    load_logo_from_path, render_pdf, DrawOp, FormBranding, LogoImage, PrintDoc, PrinterInfo,
    TextAlign,
};
use std::collections::HashMap;

pub trait PrintHandle {
    fn list_printers(&self) -> Vec<PrinterInfo>;
    fn print_direct(&self, doc: &PrintDoc, printer_name: &str, copies: u16) -> Result<String, String>;
    fn save_pdf(&self, doc: &PrintDoc) -> Result<String, String>;
    fn open_pdf(&self, doc: &PrintDoc) -> Result<String, String>;
    fn email_pdf_draft(&self, doc: &PrintDoc, to_email: &str) -> Result<String, String>;
    fn save_csv_report(&self, filename: &str, csv: &str) -> Result<String, String>;
    fn save_branding(&self, _branding: &FormBranding) -> Result<String, String> {
        Ok("Letterhead branding active for current session".into())
    }
    fn load_logo(&self, path: &str) -> Result<LogoImage, String> {
        load_logo_from_path(std::path::Path::new(path.trim()))
    }
}

#[derive(Default)]
pub struct NoopPrintHandle;

impl PrintHandle for NoopPrintHandle {
    fn list_printers(&self) -> Vec<PrinterInfo> {
        vec![PrinterInfo {
            name: "Browser / Vector PDF Export".into(),
            is_default: true,
            port: "PDF".into(),
            status: "Ready".into(),
        }]
    }

    fn print_direct(&self, doc: &PrintDoc, _printer: &str, _copies: u16) -> Result<String, String> {
        let bytes = render_pdf(doc);
        Ok(format!("Generated {} bytes PDF (direct Win32 GDI requires Windows desktop client)", bytes.len()))
    }

    fn save_pdf(&self, doc: &PrintDoc) -> Result<String, String> {
        let bytes = render_pdf(doc);
        Ok(format!("Generated {} bytes Vector PDF for '{}'", bytes.len(), doc.title))
    }

    fn open_pdf(&self, doc: &PrintDoc) -> Result<String, String> {
        self.save_pdf(doc)
    }

    fn email_pdf_draft(&self, doc: &PrintDoc, to_email: &str) -> Result<String, String> {
        let bytes = render_pdf(doc);
        Ok(format!("Prepared {} byte PDF draft for {to_email}", bytes.len()))
    }

    fn save_csv_report(&self, filename: &str, csv: &str) -> Result<String, String> {
        Ok(format!("Prepared {} bytes CSV ({filename})", csv.len()))
    }
}

#[derive(Default)]
pub struct PrintPreviewState {
    pub open: bool,
    pub doc: Option<PrintDoc>,
    pub default_to_email: String,
    pub page_idx: usize,
    pub printers: Vec<PrinterInfo>,
    pub selected_printer: String,
    pub copies: u16,
    pub zoom: f32,
    pub fit_to_page: bool,
    pub status_msg: String,
    pub status_ok: bool,
    pub open_designer_requested: bool,
    pub logo_textures: HashMap<u64, TextureHandle>,
}

impl PrintPreviewState {
    pub fn open_doc(&mut self, doc: PrintDoc, printer: &dyn PrintHandle, to_email: String) {
        if self.printers.is_empty() {
            self.printers = printer.list_printers();
        }
        if self.selected_printer.is_empty() {
            self.selected_printer = self
                .printers
                .iter()
                .find(|p| p.is_default)
                .or_else(|| self.printers.first())
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Microsoft Print to PDF".into());
        }
        if self.copies == 0 {
            self.copies = 1;
        }
        self.fit_to_page = true;
        if self.zoom <= 0.1 {
            self.zoom = 0.92;
        }
        self.status_msg = format!(
            "{} page(s) ready | Vector 72pt IR -> Direct Win32 GDI & PDF 1.4",
            doc.pages.len()
        );
        self.status_ok = true;
        self.page_idx = 0;
        self.default_to_email = to_email;
        self.doc = Some(doc);
        self.open = true;
    }
}

pub fn render_print_preview_modal(
    ctx: &egui::Context,
    state: &mut PrintPreviewState,
    printer: &dyn PrintHandle,
    pal: &QbPalette,
) {
    if !state.open {
        return;
    }
    let Some(doc) = state.doc.clone() else {
        state.open = false;
        return;
    };

    let mut is_open = state.open;
    let total_pages = doc.pages.len().max(1);
    if state.page_idx >= total_pages {
        state.page_idx = total_pages - 1;
    }

    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 32.0).max(680.0);
    let max_h = (screen.height() - 32.0).max(460.0);
    let chrome_h = 136.0;
    let pad_w = 40.0;

    let fit_h = (max_h - chrome_h).max(200.0) / doc.page_height_pt.max(1.0);
    let fit_w = (max_w - pad_w).max(260.0) / doc.page_width_pt.max(1.0);
    let fit_scale = fit_h.min(fit_w).clamp(0.40, 1.50);

    if state.fit_to_page {
        state.zoom = fit_scale;
    }
    let scale = if state.fit_to_page {
        fit_scale
    } else {
        state.zoom.clamp(0.40, 1.50)
    };

    let pw = doc.page_width_pt * scale;
    let ph = doc.page_height_pt * scale;
    let modal_w = (pw + pad_w).max(880.0).min(max_w);
    let modal_h = (ph + chrome_h).min(max_h);

    egui::Window::new(format!("Print Preview - {}", doc.title))
        .open(&mut is_open)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size([modal_w, modal_h])
        .resizable(false)
        .collapsible(false)
        .show(ctx, |ui| {
            // Controls Toolbar (2 compact rows)
            egui::Frame::NONE
                .fill(pal.form_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Printer:").strong());
                        egui::ComboBox::from_id_salt("fb_printer_combo")
                            .width(210.0)
                            .selected_text(&state.selected_printer)
                            .show_ui(ui, |ui| {
                                for p in &state.printers {
                                    let lbl = if p.is_default {
                                        format!("{} (Default)", p.name)
                                    } else {
                                        p.name.clone()
                                    };
                                    ui.selectable_value(&mut state.selected_printer, p.name.clone(), lbl);
                                }
                            });
                        if ui.button("Refresh").clicked() {
                            state.printers = printer.list_printers();
                            state.status_msg = format!("Found {} printer(s)", state.printers.len());
                            state.status_ok = true;
                        }
                        ui.label("Copies:");
                        ui.add(egui::DragValue::new(&mut state.copies).range(1..=25));
                        ui.separator();
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Print Now").strong().color(pal.on_accent))
                                    .fill(pal.green),
                            )
                            .clicked()
                        {
                            match printer.print_direct(&doc, &state.selected_printer, state.copies) {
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
                        if ui.button("Open PDF").clicked() {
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
                        if ui.button("Save PDF").clicked() {
                            match printer.save_pdf(&doc) {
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
                        if ui.button("Outlook PDF Draft").clicked() {
                            match printer.email_pdf_draft(&doc, &state.default_to_email) {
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
                        if ui.button("Customize Letterhead...").clicked() {
                            state.open_designer_requested = true;
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(state.page_idx > 0, egui::Button::new("< Prev")).clicked() {
                            state.page_idx -= 1;
                        }
                        ui.label(RichText::new(format!("Page {} of {}", state.page_idx + 1, total_pages)).strong());
                        if ui
                            .add_enabled(state.page_idx + 1 < total_pages, egui::Button::new("Next >"))
                            .clicked()
                        {
                            state.page_idx += 1;
                        }
                        ui.separator();
                        let fit_btn = egui::Button::new(
                            RichText::new("Fit Page")
                                .small()
                                .color(if state.fit_to_page { pal.on_accent } else { pal.text }),
                        )
                        .fill(if state.fit_to_page { pal.blue_accent } else { pal.card_bg });
                        if ui.add(fit_btn).clicked() {
                            state.fit_to_page = true;
                            state.zoom = fit_scale;
                        }
                        ui.label("Zoom:");
                        if ui
                            .add(egui::Slider::new(&mut state.zoom, 0.40..=1.50).fixed_decimals(2))
                            .changed()
                        {
                            state.fit_to_page = false;
                        }
                        ui.separator();
                        let col = if state.status_ok { pal.green_dark } else { pal.danger_red };
                        ui.add(
                            egui::Label::new(RichText::new(&state.status_msg).small().color(col))
                                .truncate(),
                        )
                        .on_hover_text(&state.status_msg);
                    });
                });

            ui.add_space(6.0);
            let avail = ui.available_size();
            let fits_without_scroll =
                state.fit_to_page || (ph <= avail.y - 8.0 && pw <= avail.x - 8.0);

            egui::Frame::NONE
                .fill(pal.workspace_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    if fits_without_scroll {
                        ui.vertical_centered(|ui| {
                            paint_preview_page(
                                ui,
                                &doc,
                                state.page_idx,
                                scale,
                                pal,
                                &mut state.logo_textures,
                            );
                        });
                    } else {
                        egui::ScrollArea::both()
                            .max_height((avail.y - 8.0).max(120.0))
                            .show(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    paint_preview_page(
                                        ui,
                                        &doc,
                                        state.page_idx,
                                        scale,
                                        pal,
                                        &mut state.logo_textures,
                                    );
                                });
                            });
                    }
                });
        });

    if !is_open || state.open_designer_requested {
        state.open = false;
    }
}

pub fn paint_preview_page(
    ui: &mut egui::Ui,
    doc: &PrintDoc,
    page_idx: usize,
    scale: f32,
    pal: &QbPalette,
    logo_textures: &mut HashMap<u64, TextureHandle>,
) {
    let pw = doc.page_width_pt * scale;
    let ph = doc.page_height_pt * scale;
    let (paper_rect, _) = ui.allocate_exact_size(Vec2::new(pw, ph), egui::Sense::hover());
    let painter = ui.painter_at(paper_rect);
    painter.rect_filled(paper_rect, CornerRadius::same(2), Color32::WHITE);
    painter.rect_stroke(
        paper_rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, pal.domain_border),
        egui::StrokeKind::Inside,
    );

    if let Some(page) = doc.pages.get(page_idx) {
        let origin = paper_rect.min;
        for op in &page.ops {
            match op {
                DrawOp::FillRect { x, y, w, h, rgb } => {
                    let r = Rect::from_min_size(
                        Pos2::new(origin.x + *x * scale, origin.y + *y * scale),
                        Vec2::new(*w * scale, *h * scale),
                    );
                    painter.rect_filled(
                        r,
                        CornerRadius::ZERO,
                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    );
                }
                DrawOp::StrokeRect {
                    x,
                    y,
                    w,
                    h,
                    rgb,
                    width_pt,
                } => {
                    let r = Rect::from_min_size(
                        Pos2::new(origin.x + *x * scale, origin.y + *y * scale),
                        Vec2::new(*w * scale, *h * scale),
                    );
                    painter.rect_stroke(
                        r,
                        CornerRadius::ZERO,
                        Stroke::new(
                            (*width_pt * scale).max(0.6),
                            Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                        ),
                        egui::StrokeKind::Inside,
                    );
                }
                DrawOp::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    rgb,
                    width_pt,
                } => {
                    painter.line_segment(
                        [
                            Pos2::new(origin.x + *x1 * scale, origin.y + *y1 * scale),
                            Pos2::new(origin.x + *x2 * scale, origin.y + *y2 * scale),
                        ],
                        Stroke::new(
                            (*width_pt * scale).max(0.6),
                            Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                        ),
                    );
                }
                DrawOp::Text {
                    x,
                    y,
                    size_pt,
                    bold: _,
                    align,
                    rgb,
                    text,
                } => {
                    let anchor = match align {
                        TextAlign::Left => Align2::LEFT_TOP,
                        TextAlign::Center => Align2::CENTER_TOP,
                        TextAlign::Right => Align2::RIGHT_TOP,
                    };
                    painter.text(
                        Pos2::new(origin.x + *x * scale, origin.y + *y * scale),
                        anchor,
                        text,
                        FontId::proportional((*size_pt * scale).max(6.0)),
                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    );
                }
                DrawOp::Image {
                    x,
                    y,
                    w,
                    h,
                    width_px,
                    height_px,
                    rgba,
                    cache_key,
                } => {
                    let expected_len = (*width_px as usize)
                        .saturating_mul(*height_px as usize)
                        .saturating_mul(4);
                    if *width_px > 0 && *height_px > 0 && rgba.len() == expected_len {
                        let tex = logo_textures.entry(*cache_key).or_insert_with(|| {
                            let img = ColorImage::from_rgba_unmultiplied(
                                [*width_px as usize, *height_px as usize],
                                rgba,
                            );
                            ui.ctx().load_texture(
                                format!("fb-logo-{cache_key}"),
                                img,
                                TextureOptions::LINEAR,
                            )
                        });
                        let rect = Rect::from_min_size(
                            Pos2::new(origin.x + *x * scale, origin.y + *y * scale),
                            Vec2::new(*w * scale, *h * scale),
                        );
                        painter.image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                }
            }
        }
    }
}

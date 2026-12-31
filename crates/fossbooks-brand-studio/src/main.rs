#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod packager;

use egui::{
    Align, Color32, ColorImage, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use fossbooks_core::starter::demo_dataset;
use fossbooks_core::FOSSBOOKS_VERSION;
use fossbooks_print::{
    build_invoice_doc_branded, extract_palette_from_logo, load_logo_from_path, FormBranding,
    LetterheadLayout, DEFAULT_UPSTREAM_FEED_URL,
};
use fossbooks_ui::print_preview::paint_preview_page;
use fossbooks_ui::theme::QbPalette;
use packager::{build_branded_distribution, PackageRequest};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const STUDIO_ICON_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-logo-64.png");

const BG_OBSIDIAN: Color32 = Color32::from_rgb(13, 14, 17);
const BG_PANEL: Color32 = Color32::from_rgb(19, 22, 28);
const BG_CARD: Color32 = Color32::from_rgb(24, 28, 36);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(42, 49, 62);
const TEXT_MAIN: Color32 = Color32::from_rgb(235, 240, 248);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);
const ACCENT_GREEN: Color32 = Color32::from_rgb(46, 160, 67);
const ACCENT_BLUE: Color32 = Color32::from_rgb(59, 130, 246);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum StudioPreviewTab {
    #[default]
    AppUiDark,
    AppUiLight,
    InvoiceForm,
    PackageLog,
}

impl StudioPreviewTab {
    const fn all() -> &'static [StudioPreviewTab] {
        &[
            Self::AppUiDark,
            Self::AppUiLight,
            Self::InvoiceForm,
            Self::PackageLog,
        ]
    }

    const fn label(self) -> &'static str {
        match self {
            Self::AppUiDark => "App UI (Dark)",
            Self::AppUiLight => "App UI (Light)",
            Self::InvoiceForm => "Invoice Letterhead",
            Self::PackageLog => "Package Output",
        }
    }
}

fn default_source_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("fossbooks.exe").exists() {
                return dir.to_path_buf();
            }
        }
    }
    let dist = PathBuf::from("dist");
    if dist.join("fossbooks.exe").exists() {
        return dist;
    }
    std::env::var("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("Programs").join("FOSSBooks"))
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn default_out_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Documents").join("FOSSBooks Branded Builds"))
        .unwrap_or_else(|_| std::env::temp_dir().join("FOSSBooks-Branded"))
}

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(STUDIO_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

struct BrandStudioApp {
    branding: FormBranding,
    brand_load_dir: String,
    source_dir: String,
    out_dir: String,
    remit_buf: String,
    preview_tab: StudioPreviewTab,
    logo_textures: HashMap<u64, TextureHandle>,
    status_msg: String,
    status_ok: bool,
    build_logs: Vec<String>,
    screenshot_out: Option<PathBuf>,
    frames: usize,
    shot_requested: bool,
}

impl BrandStudioApp {
    fn new(initial_branding: FormBranding, screenshot_out: Option<PathBuf>) -> Self {
        let remit_buf = initial_branding.remit_to_lines.join("\n");
        let status_msg = if initial_branding.logo_image.is_some() {
            format!(
                "Loaded branding profile '{}' (logo ready)",
                initial_branding.effective_app_name()
            )
        } else {
            "Configure company name, logo, colors, and letterhead, then Build Branded Package.".into()
        };
        Self {
            branding: initial_branding,
            brand_load_dir: String::new(),
            source_dir: default_source_dir().to_string_lossy().into_owned(),
            out_dir: default_out_dir().to_string_lossy().into_owned(),
            remit_buf,
            preview_tab: StudioPreviewTab::AppUiDark,
            logo_textures: HashMap::new(),
            status_msg,
            status_ok: true,
            build_logs: Vec::new(),
            screenshot_out,
            frames: 0,
            shot_requested: false,
        }
    }

    fn ensure_logo_tex(&mut self, ctx: &egui::Context) -> Option<TextureHandle> {
        let img = self.branding.logo_image.as_ref()?;
        if let Some(tex) = self.logo_textures.get(&img.cache_key) {
            return Some(tex.clone());
        }
        let ci = ColorImage::from_rgba_unmultiplied(
            [img.width_px as usize, img.height_px as usize],
            &img.rgba,
        );
        let tex = ctx.load_texture(
            format!("studio-logo-{}", img.cache_key),
            ci,
            TextureOptions::LINEAR,
        );
        self.logo_textures.insert(img.cache_key, tex.clone());
        Some(tex)
    }

    fn sample_colors_from_logo(&mut self) {
        if self.branding.logo_image.is_none() && !self.branding.logo_path.trim().is_empty() {
            if let Ok(img) = load_logo_from_path(Path::new(self.branding.logo_path.trim())) {
                self.branding.logo_image = Some(img);
            }
        }
        if let Some(img) = self.branding.logo_image.as_ref() {
            let pal = extract_palette_from_logo(img);
            self.branding.apply_sampled_palette(pal);
            self.branding.apply_ui_theme = true;
            self.status_msg = format!(
                "Sampled palette from logo: primary {:?}, accent {:?}",
                pal.primary_rgb, pal.accent_rgb
            );
            self.status_ok = true;
        } else {
            self.status_msg = "Load a PNG or JPEG logo image first to sample colors.".into();
            self.status_ok = false;
        }
    }

    fn trigger_build(&mut self) {
        let req = PackageRequest {
            branding: self.branding.clone(),
            source_dir: PathBuf::from(self.source_dir.trim()),
            out_dir: PathBuf::from(self.out_dir.trim()),
        };
        match build_branded_distribution(&req) {
            Ok(res) => {
                self.build_logs.clear();
                self.build_logs
                    .push(format!("Package Directory: {}", res.package_dir.display()));
                self.build_logs
                    .push(format!("Installer Script:  {}", res.installer_script.display()));
                if let Some(ico) = &res.icon_path {
                    self.build_logs.push(format!("Generated Icon:    {}", ico.display()));
                }
                if let Some(zip) = &res.zip_path {
                    self.build_logs.push(format!("Distributable ZIP: {}", zip.display()));
                }
                for f in &res.files_written {
                    self.build_logs.push(format!("  + {f}"));
                }
                self.status_msg = format!(
                    "Built branded package in {}",
                    res.package_dir.display()
                );
                self.status_ok = true;
                self.preview_tab = StudioPreviewTab::PackageLog;
            }
            Err(e) => {
                self.status_msg = e;
                self.status_ok = false;
            }
        }
    }

    fn apply_to_local_fossbooks(&mut self) {
        let dir = FormBranding::default_user_branding_dir();
        let mut to_save = self.branding.clone();
        if let Some(img) = &to_save.logo_image {
            let _ = fs::create_dir_all(&dir);
            let logo_dst = dir.join("logo.png");
            let mut png = Vec::new();
            let enc = image::codecs::png::PngEncoder::new(&mut png);
            if enc
                .write_image(&img.rgba, img.width_px, img.height_px, image::ExtendedColorType::Rgba8)
                .is_ok()
                && fs::write(&logo_dst, &png).is_ok()
            {
                to_save.logo_path = "logo.png".into();
            }
        }
        match to_save.save_to_dir(&dir) {
            Ok(p) => {
                self.status_msg = format!("Applied branding to local FOSSBooks at {}", p.display());
                self.status_ok = true;
            }
            Err(e) => {
                self.status_msg = e;
                self.status_ok = false;
            }
        }
    }
}

use image::ImageEncoder as _;

impl eframe::App for BrandStudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(out_path) = self.screenshot_out.clone() {
            let events = ctx.input(|i| i.events.clone());
            for ev in events {
                if let egui::Event::Screenshot { image, .. } = ev {
                    if let Some(parent) = out_path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let [w, h] = image.size;
                    let raw: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                    let _ = image::save_buffer(
                        &out_path,
                        &raw,
                        w as u32,
                        h as u32,
                        image::ColorType::Rgba8,
                    );
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
            self.frames += 1;
            if !self.shot_requested && self.frames >= 8 {
                self.shot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            ctx.request_repaint();
        }

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG_OBSIDIAN;
        visuals.window_fill = BG_PANEL;
        ctx.set_visuals(visuals);

        let logo_tex = self.ensure_logo_tex(ctx);

        // Top Studio Header
        egui::TopBottomPanel::top("studio_top")
            .exact_height(50.0)
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.strong(RichText::new("MERKIR\u{2122} BRAND STUDIO").size(15.0).color(TEXT_MAIN));
                    ui.separator();
                    ui.label(
                        RichText::new(format!("v{FOSSBOOKS_VERSION}  |  Falcon Technix\u{2122} White-Label SDK & Packager"))
                            .small()
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Build Branded Package").strong().color(Color32::WHITE),
                                )
                                .fill(ACCENT_GREEN),
                            )
                            .clicked()
                        {
                            self.trigger_build();
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Apply to Local FOSSBooks").color(Color32::WHITE),
                                )
                                .fill(ACCENT_BLUE),
                            )
                            .clicked()
                        {
                            self.apply_to_local_fossbooks();
                        }
                        if ui.button("Reset Defaults").clicked() {
                            self.branding = FormBranding::default_for_company("My Company LLC");
                            self.branding.app_display_name = "CustomBooks 27".into();
                            self.branding.brand_slug = "custombooks".into();
                            self.remit_buf.clear();
                            self.status_msg = "Reset to clean generic template defaults.".into();
                            self.status_ok = true;
                        }
                    });
                });
            });

        // Bottom Status Bar
        egui::TopBottomPanel::bottom("studio_bottom")
            .exact_height(28.0)
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                let col = if self.status_ok {
                    Color32::from_rgb(134, 239, 172)
                } else {
                    Color32::from_rgb(248, 113, 113)
                };
                ui.label(RichText::new(&self.status_msg).small().color(col));
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG_OBSIDIAN).inner_margin(egui::Margin::same(12)))
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let left_w = (avail.x * 0.44).clamp(430.0, 560.0);
                let col_h = (avail.y - 6.0).max(360.0);
                let right_w = (avail.x - left_w - 14.0).max(360.0);

                ui.horizontal_top(|ui| {
                    // Left Configurator Column
                    ui.allocate_ui_with_layout(
                        egui::vec2(left_w, col_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            egui::Frame::NONE
                                .fill(BG_CARD)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width((left_w - 20.0).max(200.0));
                                    ui.set_min_height((col_h - 20.0).max(300.0));
                                    egui::ScrollArea::vertical()
                                        .id_salt("brand_studio_left_scroll")
                                        .max_height((col_h - 28.0).max(280.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                let fw = (left_w - 165.0).max(160.0);

                                                ui.strong(RichText::new("1. White-Label Identity & App Theme").color(Color32::from_rgb(147, 197, 253)));
                                                ui.add_space(4.0);
                                                egui::Grid::new("bs_id_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                                                    ui.label("App Display Name:");
                                                    ui.add(egui::TextEdit::singleline(&mut self.branding.app_display_name).hint_text("e.g. KestrelBooks 27").desired_width(fw));
                                                    ui.end_row();
                                                    ui.label("App Subtitle:");
                                                    ui.add(egui::TextEdit::singleline(&mut self.branding.app_subtitle).hint_text("Optional launcher header subtitle").desired_width(fw));
                                                    ui.end_row();
                                                    ui.label("Brand Slug:");
                                                    ui.add(egui::TextEdit::singleline(&mut self.branding.brand_slug).hint_text("e.g. kestrelbooks").desired_width(fw));
                                                    ui.end_row();
                                                });
                                                ui.checkbox(&mut self.branding.apply_ui_theme, "Apply Brand Colors & Name to App Chrome");

                                                ui.add_space(8.0);
                                                ui.separator();
                                                ui.strong(RichText::new("2. Logo Artwork & Color Extraction").color(Color32::from_rgb(147, 197, 253)));
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.add(egui::TextEdit::singleline(&mut self.branding.logo_path).hint_text("Path to PNG/JPEG logo").desired_width((left_w - 245.0).max(120.0)));
                                                    if ui.button("Load").clicked() {
                                                        match load_logo_from_path(Path::new(self.branding.logo_path.trim())) {
                                                            Ok(img) => {
                                                                self.branding.show_logo = true;
                                                                self.branding.logo_image = Some(img);
                                                                self.status_msg = "Loaded logo image cleanly.".into();
                                                                self.status_ok = true;
                                                            }
                                                            Err(e) => {
                                                                self.status_msg = e;
                                                                self.status_ok = false;
                                                            }
                                                        }
                                                    }
                                                    if ui.button("Sample Colors").clicked() {
                                                        self.sample_colors_from_logo();
                                                    }
                                                    if ui.button("Clear").clicked() {
                                                        self.branding.logo_path.clear();
                                                        self.branding.logo_image = None;
                                                    }
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label("Presets:");
                                                    for (name, pri, acc, side, band, bdr) in [
                                                        ("Emerald", [20, 72, 42], [196, 140, 12], [16, 42, 28], [233, 244, 237], [164, 200, 176]),
                                                        ("Navy", [30, 58, 95], [44, 112, 22], [22, 31, 46], [232, 239, 247], [184, 196, 210]),
                                                        ("Cobalt", [29, 78, 216], [14, 165, 233], [18, 28, 56], [235, 242, 255], [176, 196, 236]),
                                                        ("Crimson", [122, 28, 38], [217, 119, 6], [42, 18, 24], [249, 236, 238], [214, 180, 186]),
                                                        ("Graphite", [38, 44, 54], [37, 99, 235], [20, 24, 30], [238, 241, 246], [188, 196, 208]),
                                                    ] {
                                                        if ui.small_button(name).clicked() {
                                                            self.branding.primary_rgb = pri;
                                                            self.branding.accent_rgb = acc;
                                                            self.branding.band_fill_rgb = band;
                                                            self.branding.border_rgb = bdr;
                                                            self.branding.ui_primary_rgb = pri;
                                                            self.branding.ui_accent_rgb = acc;
                                                            self.branding.ui_sidebar_rgb = side;
                                                            self.branding.apply_ui_theme = true;
                                                        }
                                                    }
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.label("Primary:");
                                                    ui.color_edit_button_srgb(&mut self.branding.ui_primary_rgb);
                                                    ui.label("Accent:");
                                                    ui.color_edit_button_srgb(&mut self.branding.ui_accent_rgb);
                                                    ui.label("Sidebar:");
                                                    ui.color_edit_button_srgb(&mut self.branding.ui_sidebar_rgb);
                                                    ui.label("Band:");
                                                    ui.color_edit_button_srgb(&mut self.branding.band_fill_rgb);
                                                });
                                                ui.horizontal(|ui| {
                                                    if ui.small_button("Sync Form Colors <- UI Colors").clicked() {
                                                        self.branding.primary_rgb = self.branding.ui_primary_rgb;
                                                        self.branding.accent_rgb = self.branding.ui_accent_rgb;
                                                    }
                                                });

                                                ui.add_space(8.0);
                                                ui.separator();
                                                ui.strong(RichText::new("3. Company Letterhead & Form Layout").color(Color32::from_rgb(147, 197, 253)));
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.label("Header Style:");
                                                    egui::ComboBox::from_id_salt("bs_layout_cb")
                                                        .selected_text(self.branding.layout.label())
                                                        .width(210.0)
                                                        .show_ui(ui, |ui| {
                                                            for &l in LetterheadLayout::all() {
                                                                ui.selectable_value(&mut self.branding.layout, l, l.label());
                                                            }
                                                        });
                                                });
                                                egui::Grid::new("bs_lh_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                                                    for (lbl, val) in [
                                                        ("Company Name:", &mut self.branding.company_name),
                                                        ("Tagline:", &mut self.branding.tagline),
                                                        ("Address 1:", &mut self.branding.address_line1),
                                                        ("City/State/ZIP:", &mut self.branding.city_state_zip),
                                                        ("Phone:", &mut self.branding.phone),
                                                        ("Email:", &mut self.branding.email),
                                                        ("Website:", &mut self.branding.website),
                                                        ("Invoice Title:", &mut self.branding.invoice_title),
                                                        ("Watermark:", &mut self.branding.watermark_text),
                                                    ] {
                                                        ui.label(lbl);
                                                        ui.add(egui::TextEdit::singleline(val).desired_width(fw));
                                                        ui.end_row();
                                                    }
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.checkbox(&mut self.branding.show_ship_to, "Ship-To");
                                                    ui.checkbox(&mut self.branding.show_lot_column, "Lot Col");
                                                    ui.checkbox(&mut self.branding.show_uom_column, "U/M Col");
                                                    ui.checkbox(&mut self.branding.show_remit_stub, "Remit Stub");
                                                    ui.checkbox(&mut self.branding.show_signature_line, "Signature");
                                                });
                                                ui.label(RichText::new("Remit-To Lines:").small());
                                                if ui.add(egui::TextEdit::multiline(&mut self.remit_buf).desired_rows(2).desired_width(left_w - 32.0)).changed() {
                                                    self.branding.remit_to_lines = self.remit_buf.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                                                }
                                                ui.horizontal(|ui| {
                                                    ui.label("Footer Note:");
                                                    ui.add(egui::TextEdit::singleline(&mut self.branding.footer_note).desired_width(fw));
                                                });

                                                ui.add_space(8.0);
                                                ui.separator();
                                                ui.strong(RichText::new("4. Build Source, Output & Upstream Sync").color(Color32::from_rgb(147, 197, 253)));
                                                ui.add_space(4.0);
                                                egui::Grid::new("bs_pkg_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                                                    ui.label("Source EXEs Dir:");
                                                    ui.add(egui::TextEdit::singleline(&mut self.source_dir).desired_width(fw));
                                                    ui.end_row();
                                                    ui.label("Output Dir:");
                                                    ui.add(egui::TextEdit::singleline(&mut self.out_dir).desired_width(fw));
                                                    ui.end_row();
                                                    ui.label("Upstream Feed:");
                                                    ui.add(egui::TextEdit::singleline(&mut self.branding.upstream_feed_url).hint_text(DEFAULT_UPSTREAM_FEED_URL).desired_width(fw));
                                                    ui.end_row();
                                                });
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.add(egui::TextEdit::singleline(&mut self.brand_load_dir).hint_text("Load existing branding dir...").desired_width((left_w - 135.0).max(140.0)));
                                                    if ui.button("Load Folder").clicked() {
                                                        match FormBranding::load_from_dir(Path::new(self.brand_load_dir.trim())) {
                                                            Ok(b) => {
                                                                self.remit_buf = b.remit_to_lines.join("\n");
                                                                self.branding = b;
                                                                self.status_msg = "Loaded branding folder.".into();
                                                                self.status_ok = true;
                                                            }
                                                            Err(e) => {
                                                                self.status_msg = e;
                                                                self.status_ok = false;
                                                            }
                                                        }
                                                    }
                                                });
                                            });
                                        });
                                });
                        },
                    );

                    // Right Live Preview Column
                    ui.allocate_ui_with_layout(
                        egui::vec2(right_w, col_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            egui::Frame::NONE
                                .fill(BG_CARD)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width((right_w - 20.0).max(200.0));
                                    ui.set_min_height((col_h - 20.0).max(300.0));
                                    ui.horizontal(|ui| {
                                        ui.strong(RichText::new("Live White-Label Preview:").color(TEXT_MAIN));
                                        for &t in StudioPreviewTab::all() {
                                            ui.selectable_value(&mut self.preview_tab, t, t.label());
                                        }
                                    });
                                    ui.add_space(8.0);

                                    match self.preview_tab {
                                        StudioPreviewTab::AppUiDark | StudioPreviewTab::AppUiLight => {
                                            let is_dark = self.preview_tab == StudioPreviewTab::AppUiDark;
                                            let pal = QbPalette::for_dark_branded(is_dark, &self.branding);
                                            render_live_app_mockup(ui, &pal, &self.branding, logo_tex.as_ref());
                                        }
                                        StudioPreviewTab::InvoiceForm => {
                                            let ds = demo_dataset();
                                            let doc = build_invoice_doc_branded(&self.branding, &ds.invoices[0]);
                                            let pv = ui.available_size();
                                            let fit_w = (pv.x - 16.0).max(200.0) / doc.page_width_pt.max(1.0);
                                            let fit_h = (pv.y - 16.0).max(200.0) / doc.page_height_pt.max(1.0);
                                            let scale = fit_w.min(fit_h).clamp(0.35, 1.15);
                                            let mut dummy_pal = QbPalette::dark();
                                            dummy_pal.domain_border = BORDER_SUBTLE;
                                            ui.vertical_centered(|ui| {
                                                paint_preview_page(ui, &doc, 0, scale, &dummy_pal, &mut self.logo_textures);
                                            });
                                        }
                                        StudioPreviewTab::PackageLog => {
                                            if self.build_logs.is_empty() {
                                                ui.label(RichText::new("Click 'Build Branded Package' in the top bar to generate a distributable folder, Windows installer script, multi-res .ico, and .zip archive.").color(TEXT_MUTED));
                                            } else {
                                                for line in &self.build_logs {
                                                    ui.monospace(RichText::new(line).color(TEXT_MAIN));
                                                }
                                            }
                                        }
                                    }
                                });
                        },
                    );
                });
            });
    }
}

fn render_live_app_mockup(
    ui: &mut egui::Ui,
    pal: &QbPalette,
    branding: &FormBranding,
    logo_tex: Option<&TextureHandle>,
) {
    let avail = ui.available_size();
    let mock_w = (avail.x - 8.0).max(320.0);
    let mock_h = (avail.y - 12.0).max(320.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(mock_w, mock_h), Sense::hover());
    let p = ui.painter_at(rect);

    p.rect_filled(rect, CornerRadius::same(6), pal.workspace_bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.5_f32, pal.domain_border),
        egui::StrokeKind::Inside,
    );

    // Custom frameless title bar preview
    let tb_h = 34.0_f32;
    let tb_rect = Rect::from_min_size(rect.min, Vec2::new(mock_w, tb_h));
    p.rect_filled(tb_rect, CornerRadius::ZERO, pal.titlebar_bg);
    p.line_segment(
        [Pos2::new(rect.min.x, rect.min.y + tb_h), Pos2::new(rect.max.x, rect.min.y + tb_h)],
        Stroke::new(1.0_f32, pal.titlebar_border),
    );
    let mut tx = rect.min.x + 12.0;
    if let Some(tex) = logo_tex {
        let icon_r = Rect::from_min_size(Pos2::new(tx, rect.min.y + 7.0), Vec2::new(20.0, 20.0));
        p.image(tex.id(), icon_r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        tx += 26.0;
    }
    p.text(
        Pos2::new(tx, rect.min.y + 17.0),
        egui::Align2::LEFT_CENTER,
        branding.effective_app_name(),
        FontId::proportional(13.5),
        pal.titlebar_text,
    );
    let mode_tag = if branding.apply_ui_theme { "CUSTOM BRAND CHROME" } else { "DEFAULT PALETTE" };
    p.text(
        Pos2::new(rect.max.x - 14.0, rect.min.y + 17.0),
        egui::Align2::RIGHT_CENTER,
        mode_tag,
        FontId::monospace(10.0),
        pal.titlebar_text_muted,
    );

    // Sidebar preview
    let side_w = 156.0_f32;
    let body_top = rect.min.y + tb_h;
    let body_h = mock_h - tb_h;
    let side_rect = Rect::from_min_size(Pos2::new(rect.min.x, body_top), Vec2::new(side_w, body_h));
    p.rect_filled(side_rect, CornerRadius::ZERO, pal.navy_sidebar);
    p.rect_filled(
        Rect::from_min_size(side_rect.min, Vec2::new(side_w, 34.0)),
        CornerRadius::ZERO,
        pal.navy_header,
    );
    p.text(
        Pos2::new(side_rect.min.x + 12.0, side_rect.min.y + 17.0),
        egui::Align2::LEFT_CENTER,
        branding.effective_app_name(),
        FontId::proportional(12.0),
        pal.navy_text,
    );

    for (idx, item) in ["Home", "Customers", "Vendors", "Create Invoices", "Report Center", "Forms & Letterhead"].iter().enumerate() {
        let iy = side_rect.min.y + 44.0 + idx as f32 * 28.0;
        let row_r = Rect::from_min_size(Pos2::new(side_rect.min.x, iy), Vec2::new(side_w, 24.0));
        if idx == 3 {
            p.rect_filled(row_r, CornerRadius::ZERO, pal.navy_hover);
            p.rect_filled(Rect::from_min_size(row_r.min, Vec2::new(3.0, 24.0)), CornerRadius::ZERO, pal.green);
        }
        p.text(
            Pos2::new(side_rect.min.x + 14.0, iy + 12.0),
            egui::Align2::LEFT_CENTER,
            *item,
            FontId::proportional(11.5),
            if idx == 3 { Color32::WHITE } else { pal.navy_text },
        );
    }

    // Main workspace card preview
    let ws_x = rect.min.x + side_w + 18.0;
    let ws_w = (mock_w - side_w - 36.0).max(140.0);
    let card_r = Rect::from_min_size(Pos2::new(ws_x, body_top + 18.0), Vec2::new(ws_w, 150.0));
    p.rect_filled(card_r, CornerRadius::same(6), pal.card_bg);
    p.rect_stroke(card_r, CornerRadius::same(6), Stroke::new(1.0_f32, pal.domain_border), egui::StrokeKind::Inside);
    p.rect_filled(Rect::from_min_size(card_r.min, Vec2::new(ws_w, 28.0)), CornerRadius::same(6), pal.band_header);
    p.text(
        Pos2::new(card_r.min.x + 12.0, card_r.min.y + 14.0),
        egui::Align2::LEFT_CENTER,
        format!("{}  |  WORKFLOW OVERVIEW", branding.company_name),
        FontId::proportional(11.5),
        pal.domain_title,
    );
    p.text(
        Pos2::new(card_r.min.x + 14.0, card_r.min.y + 46.0),
        egui::Align2::LEFT_CENTER,
        "Invoices, Print Preview, and Tray Updates automatically inherit this palette.",
        FontId::proportional(11.5),
        pal.text,
    );

    // Sample primary CTA + accent buttons
    let btn1 = Rect::from_min_size(Pos2::new(card_r.min.x + 14.0, card_r.min.y + 84.0), Vec2::new(136.0, 30.0));
    p.rect_filled(btn1, CornerRadius::same(4), pal.green);
    p.text(btn1.center(), egui::Align2::CENTER_CENTER, "Create Invoice", FontId::proportional(12.0), pal.on_accent);

    let btn2 = Rect::from_min_size(Pos2::new(card_r.min.x + 162.0, card_r.min.y + 84.0), Vec2::new(146.0, 30.0));
    p.rect_filled(btn2, CornerRadius::same(4), pal.blue_accent);
    p.text(btn2.center(), egui::Align2::CENTER_CENTER, "Save & Close", FontId::proportional(12.0), Color32::WHITE);

    let sel_box = Rect::from_min_size(Pos2::new(ws_x, body_top + 186.0), Vec2::new(ws_w, 34.0));
    p.rect_filled(sel_box, CornerRadius::same(4), pal.select_bg);
    p.rect_stroke(sel_box, CornerRadius::same(4), Stroke::new(1.0_f32, pal.hover_ring), egui::StrokeKind::Inside);
    p.text(
        Pos2::new(sel_box.min.x + 12.0, sel_box.center().y),
        egui::Align2::LEFT_CENTER,
        "Highlighted Ledger Row / Active Selection Preview",
        FontId::proportional(11.5),
        pal.text,
    );
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fossbooks-brand-studio {FOSSBOOKS_VERSION}");
        return Ok(());
    }
    let mut build_mode = false;
    let mut brand_dir: Option<PathBuf> = None;
    let mut source_dir: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut screenshot_out: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--build" => {
                build_mode = true;
                i += 1;
            }
            "--brand-dir" if i + 1 < args.len() => {
                brand_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--source-dir" if i + 1 < args.len() => {
                source_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--out-dir" if i + 1 < args.len() => {
                out_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--screenshot" if i + 1 < args.len() => {
                screenshot_out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    let initial_branding = match brand_dir.as_deref() {
        Some(dir) => match FormBranding::load_from_dir(dir) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Brand Studio load error: {e}");
                std::process::exit(1);
            }
        },
        None => {
            let mut b = FormBranding::default_for_company(fossbooks_core::DEMO_COMPANY_NAME);
            b.app_display_name = "CustomBooks 27".into();
            b.brand_slug = "custombooks".into();
            b.apply_ui_theme = true;
            b.show_remit_stub = true;
            b.show_lot_column = true;
            b
        }
    };

    if build_mode {
        let req = PackageRequest {
            branding: initial_branding,
            source_dir: source_dir.unwrap_or_else(default_source_dir),
            out_dir: out_dir.unwrap_or_else(default_out_dir),
        };
        match build_branded_distribution(&req) {
            Ok(res) => {
                println!("PACKAGED_DIR={}", res.package_dir.display());
                println!("INSTALLER={}", res.installer_script.display());
                if let Some(zip) = &res.zip_path {
                    println!("ZIP={}", zip.display());
                }
                if let Some(ico) = &res.icon_path {
                    println!("ICO={}", ico.display());
                }
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("Brand Studio build failed: {e}");
                std::process::exit(1);
            }
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("Merkir\u{2122} Brand Studio ({FOSSBOOKS_VERSION})"))
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([1024.0, 680.0]);
    if let Some(ico) = load_window_icon() {
        viewport = viewport.with_icon(ico);
    }

    eframe::run_native(
        "Merkir Brand Studio",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |_cc| Ok(Box::new(BrandStudioApp::new(initial_branding, screenshot_out)))),
    )
}

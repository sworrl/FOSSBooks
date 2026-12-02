use chrono::Timelike;
use egui::{
    Color32, CornerRadius, FontId, Margin, Stroke, Style, TextStyle, Visuals,
};
use fossbooks_print::FormBranding;
use serde::{Deserialize, Serialize};

// Legacy light constants kept for compatibility
pub const QB_GREEN: Color32 = Color32::from_rgb(78, 158, 25);
pub const QB_GREEN_DARK: Color32 = Color32::from_rgb(56, 120, 16);
pub const QB_BLUE_ACCENT: Color32 = Color32::from_rgb(43, 108, 176);
pub const QB_NAVY_SIDEBAR: Color32 = Color32::from_rgb(30, 41, 59);
pub const QB_NAVY_HEADER: Color32 = Color32::from_rgb(22, 31, 46);
pub const QB_NAVY_HOVER: Color32 = Color32::from_rgb(48, 64, 88);
pub const QB_NAVY_TEXT_MUTED: Color32 = Color32::from_rgb(154, 173, 194);
pub const QB_MENU_BAR: Color32 = Color32::from_rgb(255, 255, 255);
pub const QB_MDI_BAR: Color32 = Color32::from_rgb(220, 230, 241);
pub const QB_MDI_TEXT: Color32 = Color32::from_rgb(28, 51, 78);
pub const QB_WORKSPACE_BG: Color32 = Color32::from_rgb(239, 243, 248);
pub const QB_FORM_BG: Color32 = Color32::from_rgb(235, 241, 247);
pub const QB_RIBBON_BG: Color32 = Color32::from_rgb(246, 248, 251);
pub const QB_BAND_HEADER: Color32 = Color32::from_rgb(226, 235, 244);
pub const QB_DOMAIN_BORDER: Color32 = Color32::from_rgb(192, 205, 220);
pub const QB_DOMAIN_TITLE: Color32 = Color32::from_rgb(33, 68, 108);
pub const QB_FLOW_LINE: Color32 = Color32::from_rgb(198, 206, 215);
pub const QB_FLOW_ARROW: Color32 = Color32::from_rgb(134, 146, 160);
pub const QB_TABLE_HEADER: Color32 = Color32::from_rgb(224, 233, 243);
pub const QB_STATUS_BG: Color32 = Color32::from_rgb(236, 241, 246);
pub const QB_EDGE_SHADOW: Color32 = Color32::from_rgb(184, 198, 212);
pub const QB_WHITE: Color32 = Color32::from_rgb(255, 255, 255);
pub const QB_ALT_ROW: Color32 = Color32::from_rgb(247, 249, 252);
pub const QB_SELECT_BG: Color32 = Color32::from_rgb(218, 236, 206);
pub const QB_HOVER_HALO: Color32 = Color32::from_rgb(229, 242, 252);
pub const QB_HOVER_RING: Color32 = Color32::from_rgb(136, 184, 224);
pub const QB_TEXT: Color32 = Color32::from_rgb(30, 36, 44);
pub const QB_TEXT_LABEL: Color32 = Color32::from_rgb(44, 48, 54);
pub const QB_TEXT_MUTED: Color32 = Color32::from_rgb(95, 108, 123);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    Dark,
    System,
    AutoDayNight,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::AutoDayNight
    }
}

impl ThemeMode {
    pub fn from_cli(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" | "os" => Some(Self::System),
            "auto" | "day" | "night" | "daynight" => Some(Self::AutoDayNight),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
            Self::AutoDayNight => "Auto (Day/Night)",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
            Self::System => Self::AutoDayNight,
            Self::AutoDayNight => Self::Light,
        }
    }

    pub fn resolve_is_dark(self, ctx: &egui::Context) -> bool {
        match self {
            Self::Light => false,
            Self::Dark => true,
            Self::AutoDayNight => {
                let h = chrono::Local::now().hour();
                !(6..19).contains(&h)
            }
            Self::System => {
                if let Some(sys) = ctx.system_theme() {
                    sys == egui::Theme::Dark
                } else {
                    windows_apps_dark_mode().unwrap_or(false)
                }
            }
        }
    }
}

#[cfg(all(windows, not(target_arch = "wasm32")))]
fn windows_apps_dark_mode() -> Option<bool> {
    use std::os::windows::process::CommandExt;
    use std::sync::OnceLock;
    static CACHED: OnceLock<Option<bool>> = OnceLock::new();
    *CACHED.get_or_init(|| {
        let out = std::process::Command::new("reg.exe")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "/v",
                "AppsUseLightTheme",
            ])
            .creation_flags(0x08000000)
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        if s.contains("0x0") {
            Some(true)
        } else if s.contains("0x1") {
            Some(false)
        } else {
            None
        }
    })
}

#[cfg(not(all(windows, not(target_arch = "wasm32"))))]
fn windows_apps_dark_mode() -> Option<bool> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct UiPrefs {
    theme_mode: ThemeMode,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_theme_mode() -> ThemeMode {
    let Ok(base) = std::env::var("LOCALAPPDATA") else {
        return ThemeMode::AutoDayNight;
    };
    let path = std::path::PathBuf::from(base)
        .join("FOSSBooks")
        .join("ui_prefs.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<UiPrefs>(&s).ok())
        .map(|p| p.theme_mode)
        .unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
pub fn load_theme_mode() -> ThemeMode {
    ThemeMode::AutoDayNight
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_theme_mode(mode: ThemeMode) {
    let Ok(base) = std::env::var("LOCALAPPDATA") else {
        return;
    };
    let dir = std::path::PathBuf::from(base).join("FOSSBooks");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(&UiPrefs { theme_mode: mode }) {
        let _ = std::fs::write(dir.join("ui_prefs.json"), json);
    }
}

#[cfg(target_arch = "wasm32")]
pub fn save_theme_mode(_mode: ThemeMode) {}

/// Complete theme-aware QuickBooks Enterprise 27 palette.
#[derive(Debug, Clone, Copy)]
pub struct QbPalette {
    pub is_dark: bool,
    pub green: Color32,
    pub green_dark: Color32,
    pub blue_accent: Color32,
    pub warn_amber: Color32,
    pub danger_red: Color32,

    pub menu_bar: Color32,
    pub ribbon_bg: Color32,
    pub status_bg: Color32,
    pub mdi_bar: Color32,
    pub mdi_text: Color32,
    pub titlebar_bg: Color32,
    pub titlebar_border: Color32,
    pub titlebar_text: Color32,
    pub titlebar_text_muted: Color32,
    pub titlebar_btn_hover: Color32,
    pub titlebar_close_hover: Color32,

    pub navy_sidebar: Color32,
    pub navy_header: Color32,
    pub navy_hover: Color32,
    pub navy_hover_soft: Color32,
    pub navy_text: Color32,
    pub navy_text_muted: Color32,

    pub workspace_bg: Color32,
    pub form_bg: Color32,
    pub card_bg: Color32,
    pub band_header: Color32,
    pub domain_border: Color32,
    pub domain_title: Color32,
    pub flow_line: Color32,
    pub flow_arrow: Color32,

    pub table_header: Color32,
    pub alt_row: Color32,
    pub select_bg: Color32,
    pub hover_halo: Color32,
    pub hover_ring: Color32,

    pub text: Color32,
    pub text_label: Color32,
    pub text_muted: Color32,
    pub edge_shadow: Color32,
    pub on_accent: Color32,
}

impl QbPalette {
    pub fn for_dark(is_dark: bool) -> Self {
        if is_dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            green: Color32::from_rgb(78, 158, 25),
            green_dark: Color32::from_rgb(56, 120, 16),
            blue_accent: Color32::from_rgb(37, 99, 175),
            warn_amber: Color32::from_rgb(180, 108, 14),
            danger_red: Color32::from_rgb(185, 38, 38),

            menu_bar: Color32::from_rgb(255, 255, 255),
            ribbon_bg: Color32::from_rgb(246, 248, 251),
            status_bg: Color32::from_rgb(236, 241, 247),
            mdi_bar: Color32::from_rgb(220, 230, 241),
            mdi_text: Color32::from_rgb(28, 51, 78),
            titlebar_bg: Color32::from_rgb(20, 30, 46),
            titlebar_border: Color32::from_rgb(38, 52, 74),
            titlebar_text: Color32::from_rgb(241, 245, 249),
            titlebar_text_muted: Color32::from_rgb(152, 169, 192),
            titlebar_btn_hover: Color32::from_rgb(43, 59, 84),
            titlebar_close_hover: Color32::from_rgb(196, 43, 43),

            navy_sidebar: Color32::from_rgb(30, 41, 59),
            navy_header: Color32::from_rgb(22, 31, 46),
            navy_hover: Color32::from_rgb(48, 64, 88),
            navy_hover_soft: Color32::from_rgb(41, 56, 77),
            navy_text: Color32::from_rgb(238, 243, 249),
            navy_text_muted: Color32::from_rgb(148, 163, 184),

            workspace_bg: Color32::from_rgb(239, 243, 248),
            form_bg: Color32::from_rgb(235, 241, 247),
            card_bg: Color32::from_rgb(255, 255, 255),
            band_header: Color32::from_rgb(226, 235, 244),
            domain_border: Color32::from_rgb(192, 205, 220),
            domain_title: Color32::from_rgb(33, 68, 108),
            flow_line: Color32::from_rgb(198, 206, 215),
            flow_arrow: Color32::from_rgb(134, 146, 160),

            table_header: Color32::from_rgb(224, 233, 243),
            alt_row: Color32::from_rgb(247, 249, 252),
            select_bg: Color32::from_rgb(218, 236, 206),
            hover_halo: Color32::from_rgb(229, 242, 252),
            hover_ring: Color32::from_rgb(136, 184, 224),

            text: Color32::from_rgb(30, 36, 44),
            text_label: Color32::from_rgb(44, 48, 54),
            text_muted: Color32::from_rgb(95, 108, 123),
            edge_shadow: Color32::from_rgb(184, 198, 212),
            on_accent: Color32::from_rgb(255, 255, 255),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            green: Color32::from_rgb(104, 199, 46),
            green_dark: Color32::from_rgb(122, 214, 66),
            blue_accent: Color32::from_rgb(96, 165, 250),
            warn_amber: Color32::from_rgb(245, 166, 35),
            danger_red: Color32::from_rgb(248, 113, 113),

            menu_bar: Color32::from_rgb(20, 27, 36),
            ribbon_bg: Color32::from_rgb(25, 33, 44),
            status_bg: Color32::from_rgb(18, 24, 32),
            mdi_bar: Color32::from_rgb(28, 38, 52),
            mdi_text: Color32::from_rgb(214, 226, 240),
            titlebar_bg: Color32::from_rgb(11, 15, 22),
            titlebar_border: Color32::from_rgb(34, 44, 60),
            titlebar_text: Color32::from_rgb(236, 242, 250),
            titlebar_text_muted: Color32::from_rgb(138, 154, 176),
            titlebar_btn_hover: Color32::from_rgb(36, 48, 66),
            titlebar_close_hover: Color32::from_rgb(196, 43, 43),

            navy_sidebar: Color32::from_rgb(15, 21, 30),
            navy_header: Color32::from_rgb(11, 15, 22),
            navy_hover: Color32::from_rgb(34, 46, 63),
            navy_hover_soft: Color32::from_rgb(26, 36, 50),
            navy_text: Color32::from_rgb(232, 238, 246),
            navy_text_muted: Color32::from_rgb(132, 148, 168),

            workspace_bg: Color32::from_rgb(17, 23, 31),
            form_bg: Color32::from_rgb(22, 29, 39),
            card_bg: Color32::from_rgb(28, 36, 48),
            band_header: Color32::from_rgb(33, 43, 57),
            domain_border: Color32::from_rgb(51, 65, 84),
            domain_title: Color32::from_rgb(147, 197, 253),
            flow_line: Color32::from_rgb(66, 82, 102),
            flow_arrow: Color32::from_rgb(126, 148, 174),

            table_header: Color32::from_rgb(34, 44, 58),
            alt_row: Color32::from_rgb(32, 41, 54),
            select_bg: Color32::from_rgb(39, 78, 34),
            hover_halo: Color32::from_rgb(37, 52, 72),
            hover_ring: Color32::from_rgb(76, 128, 184),

            text: Color32::from_rgb(230, 237, 245),
            text_label: Color32::from_rgb(216, 224, 234),
            text_muted: Color32::from_rgb(148, 163, 184),
            edge_shadow: Color32::from_rgb(54, 68, 88),
            on_accent: Color32::from_rgb(255, 255, 255),
        }
    }

    pub fn for_dark_branded(is_dark: bool, branding: &FormBranding) -> Self {
        let mut pal = Self::for_dark(is_dark);
        if !branding.apply_ui_theme {
            return pal;
        }
        fn mix_c32(a: [u8; 3], b: [u8; 3], t: f32) -> Color32 {
            let t = t.clamp(0.0, 1.0);
            Color32::from_rgb(
                ((a[0] as f32) * (1.0 - t) + (b[0] as f32) * t).round() as u8,
                ((a[1] as f32) * (1.0 - t) + (b[1] as f32) * t).round() as u8,
                ((a[2] as f32) * (1.0 - t) + (b[2] as f32) * t).round() as u8,
            )
        }
        fn contrast_on(rgb: [u8; 3]) -> Color32 {
            let luma = (rgb[0] as u16 * 30 + rgb[1] as u16 * 59 + rgb[2] as u16 * 11) / 100;
            if luma > 160 {
                Color32::from_rgb(18, 24, 34)
            } else {
                Color32::from_rgb(255, 255, 255)
            }
        }

        let pri = branding.ui_primary_rgb;
        let acc = branding.ui_accent_rgb;
        let side = branding.ui_sidebar_rgb;

        pal.navy_sidebar = mix_c32(side, [12, 16, 22], if is_dark { 0.25 } else { 0.08 });
        pal.navy_header = mix_c32(side, [8, 11, 16], 0.35);
        pal.navy_hover = mix_c32(side, pri, 0.48);
        pal.navy_hover_soft = mix_c32(side, pri, 0.26);
        pal.titlebar_bg = mix_c32(side, [8, 11, 16], 0.42);
        pal.titlebar_border = mix_c32(pri, [45, 58, 76], 0.40);
        pal.titlebar_btn_hover = mix_c32(pri, [55, 70, 92], 0.30);

        if is_dark {
            pal.domain_title = mix_c32(pri, [220, 236, 252], 0.58);
            pal.blue_accent = mix_c32(pri, [225, 240, 255], 0.38);
            pal.green = mix_c32(acc, [235, 248, 224], 0.18);
            pal.green_dark = Color32::from_rgb(acc[0], acc[1], acc[2]);
            pal.select_bg = mix_c32(acc, [22, 28, 36], 0.65);
            pal.hover_ring = mix_c32(pri, [195, 220, 250], 0.45);
        } else {
            pal.domain_title = mix_c32(pri, [16, 24, 36], 0.12);
            pal.blue_accent = Color32::from_rgb(pri[0], pri[1], pri[2]);
            pal.green = Color32::from_rgb(acc[0], acc[1], acc[2]);
            pal.green_dark = mix_c32(acc, [14, 24, 18], 0.25);
            pal.select_bg = mix_c32(acc, [255, 255, 255], 0.76);
            pal.hover_ring = mix_c32(pri, [255, 255, 255], 0.35);
            pal.mdi_text = pal.domain_title;
        }
        pal.on_accent = contrast_on([pal.green.r(), pal.green.g(), pal.green.b()]);
        pal
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_windows_ui_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily};
    use std::sync::Arc;

    let candidates = [
        ("qb-segoe", r"C:\Windows\Fonts\segoeui.ttf"),
        ("qb-tahoma", r"C:\Windows\Fonts\tahoma.ttf"),
        ("qb-arial", r"C:\Windows\Fonts\arial.ttf"),
    ];
    let mut defs = FontDefinitions::default();
    let mut loaded = false;
    for (key, path) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            defs.families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, key.to_owned());
            loaded = true;
            break;
        }
    }
    if loaded {
        ctx.set_fonts(defs);
    }
}

#[cfg(target_arch = "wasm32")]
pub fn load_windows_ui_fonts(_ctx: &egui::Context) {}

pub fn apply_qb_theme(ctx: &egui::Context, is_dark: bool, load_fonts: bool) {
    let pal = QbPalette::for_dark(is_dark);
    apply_qb_theme_with_palette(ctx, is_dark, load_fonts, &pal);
}

pub fn apply_qb_theme_with_palette(
    ctx: &egui::Context,
    is_dark: bool,
    load_fonts: bool,
    pal: &QbPalette,
) {
    if load_fonts {
        load_windows_ui_fonts(ctx);
    }

    let mut style = Style::default();
    let mut vis = if is_dark { Visuals::dark() } else { Visuals::light() };

    vis.window_fill = pal.card_bg;
    vis.panel_fill = pal.workspace_bg;
    vis.faint_bg_color = pal.alt_row;
    vis.extreme_bg_color = pal.card_bg;
    vis.code_bg_color = pal.card_bg;
    vis.selection.bg_fill = pal.select_bg;
    vis.selection.stroke = Stroke::new(1.0_f32, pal.green);

    vis.widgets.noninteractive.bg_fill = pal.form_bg;
    vis.widgets.noninteractive.weak_bg_fill = pal.form_bg;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.domain_border);
    vis.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    vis.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    vis.widgets.inactive.bg_fill = if is_dark {
        Color32::from_rgb(35, 45, 59)
    } else {
        Color32::from_rgb(249, 250, 252)
    };
    vis.widgets.inactive.weak_bg_fill = vis.widgets.inactive.bg_fill;
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.domain_border);
    vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    vis.widgets.inactive.corner_radius = CornerRadius::same(4);

    vis.widgets.hovered.bg_fill = pal.hover_halo;
    vis.widgets.hovered.weak_bg_fill = pal.hover_halo;
    vis.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.hover_ring);
    vis.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text);
    vis.widgets.hovered.corner_radius = CornerRadius::same(4);

    vis.widgets.active.bg_fill = pal.select_bg;
    vis.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.green_dark);
    vis.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text);
    vis.widgets.active.corner_radius = CornerRadius::same(4);

    style.visuals = vis;
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.text_edit_width = 180.0;

    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(14.5));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(12.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(11.5));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(10.5));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(11.5));

    ctx.set_style(style);
}

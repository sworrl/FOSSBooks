use image::ImageEncoder;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const DEFAULT_UPSTREAM_FEED_URL: &str =
    "https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LetterheadLayout {
    #[default]
    ClassicLeftLogo,
    ModernBanner,
    CenteredFormal,
    CompactWholesale,
}

impl LetterheadLayout {
    pub const fn all() -> &'static [LetterheadLayout] {
        &[
            Self::ClassicLeftLogo,
            Self::ModernBanner,
            Self::CenteredFormal,
            Self::CompactWholesale,
        ]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ClassicLeftLogo => "Classic Left Logo",
            Self::ModernBanner => "Modern Banner Header",
            Self::CenteredFormal => "Centered Formal Letterhead",
            Self::CompactWholesale => "Compact Wholesale Header",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogoImage {
    pub width_px: u32,
    pub height_px: u32,
    pub rgba: Arc<Vec<u8>>,
    pub cache_key: u64,
}

fn fnv1a_key(w: u32, h: u32, bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in w.to_le_bytes().into_iter().chain(h.to_le_bytes()) {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

impl LogoImage {
    /// Builds a LogoImage from decoded RGBA8 pixels.
    pub fn from_rgba(width_px: u32, height_px: u32, rgba: Vec<u8>) -> Result<Self, String> {
        let expected = (width_px as usize)
            .checked_mul(height_px as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "logo dimensions overflow".to_string())?;
        if rgba.len() != expected {
            return Err(format!(
                "logo RGBA length {} does not match {}x{}x4",
                rgba.len(),
                width_px,
                height_px
            ));
        }
        let cache_key = fnv1a_key(width_px, height_px, &rgba);
        Ok(Self {
            width_px,
            height_px,
            rgba: Arc::new(rgba),
            cache_key,
        })
    }

    /// Encodes a procedural fallback crest for quick previewing when no file exists.
    pub fn from_dynamic(img: image::DynamicImage) -> Result<Self, String> {
        let resized = if img.width() > 512 || img.height() > 512 {
            img.resize(512, 512, image::imageops::FilterType::Lanczos3)
        } else {
            img
        };
        let rgba = resized.to_rgba8();
        let (w, h) = rgba.dimensions();
        Self::from_rgba(w, h, rgba.into_raw())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_logo_from_path(path: &Path) -> Result<LogoImage, String> {
    let img = image::open(path).map_err(|e| format!("open logo '{}': {e}", path.display()))?;
    LogoImage::from_dynamic(img)
}

#[cfg(target_arch = "wasm32")]
pub fn load_logo_from_path(path: &Path) -> Result<LogoImage, String> {
    Err(format!(
        "filesystem logo load unavailable in WASM for '{}'",
        path.display()
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FormBranding {
    pub company_name: String,
    pub tagline: String,
    pub address_line1: String,
    pub address_line2: String,
    pub city_state_zip: String,
    pub phone: String,
    pub fax: String,
    pub email: String,
    pub website: String,
    pub tax_id: String,

    pub logo_path: String,
    pub show_logo: bool,
    pub logo_max_height_pt: f32,
    #[serde(skip)]
    pub logo_image: Option<LogoImage>,

    pub primary_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub band_fill_rgb: [u8; 3],
    pub border_rgb: [u8; 3],
    pub layout: LetterheadLayout,

    pub invoice_title: String,
    pub sales_order_title: String,
    pub purchase_order_title: String,
    pub pick_list_title: String,
    pub statement_title: String,
    pub watermark_text: String,

    pub show_lot_column: bool,
    pub show_uom_column: bool,
    pub show_ship_to: bool,
    pub show_remit_stub: bool,
    pub show_signature_line: bool,

    pub remit_to_title: String,
    pub remit_to_lines: Vec<String>,
    pub payment_instructions: String,
    pub footer_note: String,
    pub thank_you_line: String,

    // SDK / App UI white-label & upstream update fields
    pub app_display_name: String,
    pub app_subtitle: String,
    pub brand_slug: String,
    pub apply_ui_theme: bool,
    pub ui_primary_rgb: [u8; 3],
    pub ui_accent_rgb: [u8; 3],
    pub ui_sidebar_rgb: [u8; 3],
    pub upstream_feed_url: String,
    pub preserve_branding_on_update: bool,

    // Optional deployment defaults (empty in stock FOSSBooks; populated only in client overlays)
    pub default_company_file: String,
    pub default_company_display_name: String,
    pub default_piparr_url: String,
    pub default_urd_server: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampledPalette {
    pub primary_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub band_fill_rgb: [u8; 3],
    pub border_rgb: [u8; 3],
    pub ui_sidebar_rgb: [u8; 3],
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        ((a[0] as f32) * (1.0 - t) + (b[0] as f32) * t).round() as u8,
        ((a[1] as f32) * (1.0 - t) + (b[1] as f32) * t).round() as u8,
        ((a[2] as f32) * (1.0 - t) + (b[2] as f32) * t).round() as u8,
    ]
}

fn color_dist_sq(a: [u8; 3], b: [u8; 3]) -> i32 {
    let dr = a[0] as i32 - b[0] as i32;
    let dg = a[1] as i32 - b[1] as i32;
    let db = a[2] as i32 - b[2] as i32;
    dr * dr + dg * dg + db * db
}

/// Samples dominant brand colors from non-transparent logo artwork pixels.
pub fn extract_palette_from_logo(img: &LogoImage) -> SampledPalette {
    // 36 hue bins + 1 neutral dark/mid fallback bin
    let mut sum_r = [0u64; 36];
    let mut sum_g = [0u64; 36];
    let mut sum_b = [0u64; 36];
    let mut weight = [0u64; 36];
    let mut neutral_sum = [0u64; 3];
    let mut neutral_count = 0u64;

    let step = ((img.rgba.len() / 4) / 8000).max(1);
    for (idx, px) in img.rgba.as_chunks::<4>().0.iter().enumerate() {
        if idx % step != 0 || px[3] < 128 {
            continue;
        }
        let (r, g, b) = (px[0], px[1], px[2]);
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let chroma = max_c - min_c;
        // Skip near-white canvas and near-black outlines when scanning brand tones
        if max_c > 244 && min_c > 235 {
            continue;
        }
        if chroma < 24 {
            if (28..=215).contains(&max_c) {
                neutral_sum[0] += r as u64;
                neutral_sum[1] += g as u64;
                neutral_sum[2] += b as u64;
                neutral_count += 1;
            }
            continue;
        }
        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;
        let d = (max_c - min_c) as f32 / 255.0;
        let hue = if max_c == r {
            ((gf - bf) / d).rem_euclid(6.0)
        } else if max_c == g {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
        let bin = ((hue / 6.0 * 36.0).floor() as usize).min(35);
        // Area-dominant weighting with moderate chroma preference so background brand fills beat small highlights
        let w = 10 + (chroma as u64 / 32);
        sum_r[bin] += r as u64 * w;
        sum_g[bin] += g as u64 * w;
        sum_b[bin] += b as u64 * w;
        weight[bin] += w;
    }

    let mut ranked: Vec<(usize, u64, [u8; 3])> = (0..36)
        .filter(|&i| weight[i] > 0)
        .map(|i| {
            let w = weight[i];
            let rgb = [
                (sum_r[i] / w) as u8,
                (sum_g[i] / w) as u8,
                (sum_b[i] / w) as u8,
            ];
            (i, w, rgb)
        })
        .collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.1));

    let primary_rgb = if let Some((_, _, rgb)) = ranked.first() {
        *rgb
    } else if let Some(r) = neutral_sum[0].checked_div(neutral_count) {
        [
            r as u8,
            (neutral_sum[1] / neutral_count) as u8,
            (neutral_sum[2] / neutral_count) as u8,
        ]
    } else {
        [30, 58, 95]
    };

    let accent_rgb = ranked
        .iter()
        .skip(1)
        .find(|(_, _, rgb)| color_dist_sq(primary_rgb, *rgb) >= 6400)
        .map(|(_, _, rgb)| *rgb)
        .unwrap_or_else(|| {
            let luma = (primary_rgb[0] as u16 * 30
                + primary_rgb[1] as u16 * 59
                + primary_rgb[2] as u16 * 11)
                / 100;
            if luma < 90 {
                mix_rgb(primary_rgb, [216, 168, 42], 0.45)
            } else {
                mix_rgb(primary_rgb, [24, 148, 82], 0.40)
            }
        });

    SampledPalette {
        primary_rgb,
        accent_rgb,
        band_fill_rgb: mix_rgb(primary_rgb, [255, 255, 255], 0.90),
        border_rgb: mix_rgb(primary_rgb, [255, 255, 255], 0.66),
        ui_sidebar_rgb: mix_rgb(primary_rgb, [14, 18, 24], 0.58),
    }
}

/// Encodes a LogoImage into a multi-resolution PNG-inside-ICO Windows icon file.
pub fn encode_multi_ico(img: &LogoImage) -> Result<Vec<u8>, String> {
    let src = image::RgbaImage::from_raw(img.width_px, img.height_px, (*img.rgba).clone())
        .ok_or_else(|| "invalid source RGBA buffer for ICO".to_string())?;
    let sizes: &[u32] = &[16, 32, 48, 64, 128, 256];
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &s in sizes {
        let resized = image::imageops::resize(
            &src,
            s,
            s,
            image::imageops::FilterType::Lanczos3,
        );
        let mut png_bytes = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
        encoder
            .write_image(
                resized.as_raw(),
                s,
                s,
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| format!("encode ICO PNG {s}x{s}: {e}"))?;
        frames.push((s, png_bytes));
    }

    let count = frames.len() as u16;
    let mut out = Vec::with_capacity(6 + (count as usize) * 16 + frames.iter().map(|f| f.1.len()).sum::<usize>());
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (count as u32) * 16;
    for (s, png) in &frames {
        let dim = if *s >= 256 { 0u8 } else { *s as u8 };
        out.push(dim);
        out.push(dim);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in frames {
        out.extend_from_slice(&png);
    }
    Ok(out)
}

impl Default for FormBranding {
    fn default() -> Self {
        Self::default_for_company("My Company LLC")
    }
}

impl FormBranding {
    /// Clean, zero-PII default letterhead template for any company.
    pub fn default_for_company(company_name: &str) -> Self {
        let cname = if company_name.trim().is_empty() {
            "My Company LLC".to_string()
        } else {
            company_name.trim().to_string()
        };
        Self {
            company_name: cname,
            tagline: "FOSSBooks 27 Enterprise Accounting & Wholesale Suite".into(),
            address_line1: String::new(),
            address_line2: String::new(),
            city_state_zip: String::new(),
            phone: String::new(),
            fax: String::new(),
            email: String::new(),
            website: String::new(),
            tax_id: String::new(),

            logo_path: String::new(),
            show_logo: true,
            logo_max_height_pt: 44.0,
            logo_image: None,

            primary_rgb: [30, 58, 95],
            accent_rgb: [44, 112, 22],
            band_fill_rgb: [232, 239, 247],
            border_rgb: [184, 196, 210],
            layout: LetterheadLayout::ClassicLeftLogo,

            invoice_title: "INVOICE".into(),
            sales_order_title: "SALES ORDER".into(),
            purchase_order_title: "PURCHASE ORDER".into(),
            pick_list_title: "WAREHOUSE PICK LIST".into(),
            statement_title: "STATEMENT".into(),
            watermark_text: String::new(),

            show_lot_column: false,
            show_uom_column: true,
            show_ship_to: true,
            show_remit_stub: false,
            show_signature_line: false,

            remit_to_title: "REMIT PAYMENT TO".into(),
            remit_to_lines: Vec::new(),
            payment_instructions: String::new(),
            footer_note: "Printed with FOSSBooks 27 Vector Print Engine".into(),
            thank_you_line: "Thank you for your business.".into(),

            app_display_name: String::new(),
            app_subtitle: String::new(),
            brand_slug: String::new(),
            apply_ui_theme: false,
            ui_primary_rgb: [30, 58, 95],
            ui_accent_rgb: [78, 158, 25],
            ui_sidebar_rgb: [22, 31, 46],
            upstream_feed_url: DEFAULT_UPSTREAM_FEED_URL.into(),
            preserve_branding_on_update: true,

            default_company_file: String::new(),
            default_company_display_name: String::new(),
            default_piparr_url: String::new(),
            default_urd_server: String::new(),
        }
    }

    pub fn effective_app_name(&self) -> &str {
        let t = self.app_display_name.trim();
        if t.is_empty() {
            "FOSSBooks 27"
        } else {
            t
        }
    }

    pub fn effective_slug(&self) -> String {
        let raw = if !self.brand_slug.trim().is_empty() {
            self.brand_slug.trim()
        } else if !self.app_display_name.trim().is_empty() {
            self.app_display_name.trim()
        } else {
            self.company_name.trim()
        };
        let mut slug = String::new();
        let mut last_dash = false;
        for ch in raw.chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch.to_ascii_lowercase());
                last_dash = false;
            } else if !last_dash && !slug.is_empty() {
                slug.push('-');
                last_dash = true;
            }
        }
        let trimmed = slug.trim_matches('-').to_string();
        if trimmed.is_empty() {
            "custom-brand".into()
        } else {
            trimmed
        }
    }

    pub fn apply_sampled_palette(&mut self, pal: SampledPalette) {
        self.primary_rgb = pal.primary_rgb;
        self.accent_rgb = pal.accent_rgb;
        self.band_fill_rgb = pal.band_fill_rgb;
        self.border_rgb = pal.border_rgb;
        self.ui_primary_rgb = pal.primary_rgb;
        self.ui_accent_rgb = pal.accent_rgb;
        self.ui_sidebar_rgb = pal.ui_sidebar_rgb;
    }

    pub fn formatted_address_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for l in [&self.address_line1, &self.address_line2, &self.city_state_zip] {
            let trimmed = l.trim();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
        let mut contact = Vec::new();
        if !self.phone.trim().is_empty() {
            contact.push(format!("Tel: {}", self.phone.trim()));
        }
        if !self.fax.trim().is_empty() {
            contact.push(format!("Fax: {}", self.fax.trim()));
        }
        if !contact.is_empty() {
            lines.push(contact.join("  |  "));
        }
        let mut web_tax = Vec::new();
        if !self.email.trim().is_empty() {
            web_tax.push(self.email.trim().to_string());
        }
        if !self.website.trim().is_empty() {
            web_tax.push(self.website.trim().to_string());
        }
        if !self.tax_id.trim().is_empty() {
            web_tax.push(self.tax_id.trim().to_string());
        }
        if !web_tax.is_empty() {
            lines.push(web_tax.join("  |  "));
        }
        lines
    }

    /// Ensures logo_image is loaded from logo_path (or fallback logo.png/logo.jpg in base_dir).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload_logo(&mut self, base_dir: Option<&Path>) {
        if !self.show_logo {
            self.logo_image = None;
            return;
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        let trimmed = self.logo_path.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() {
                candidates.push(p);
            } else if let Some(dir) = base_dir {
                candidates.push(dir.join(&p));
            } else {
                candidates.push(p);
            }
        }
        if let Some(dir) = base_dir {
            candidates.push(dir.join("logo.png"));
            candidates.push(dir.join("logo.jpg"));
            candidates.push(dir.join("logo.jpeg"));
        }
        for c in candidates {
            if c.exists() {
                if let Ok(img) = load_logo_from_path(&c) {
                    if self.logo_path.trim().is_empty() {
                        self.logo_path = c.to_string_lossy().into_owned();
                    }
                    self.logo_image = Some(img);
                    return;
                }
            }
        }
        self.logo_image = None;
    }

    #[cfg(target_arch = "wasm32")]
    pub fn reload_logo(&mut self, _base_dir: Option<&Path>) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_from_dir(dir: &Path) -> Result<Self, String> {
        let json_path = dir.join("branding.json");
        let raw = std::fs::read_to_string(&json_path)
            .map_err(|e| format!("read '{}': {e}", json_path.display()))?;
        let mut branding: Self =
            serde_json::from_str(&raw).map_err(|e| format!("parse '{}': {e}", json_path.display()))?;
        branding.reload_logo(Some(dir));
        Ok(branding)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load_from_dir(dir: &Path) -> Result<Self, String> {
        Err(format!("load_from_dir unavailable in WASM ({})", dir.display()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_to_dir(&self, dir: &Path) -> Result<PathBuf, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("mkdir '{}': {e}", dir.display()))?;
        let json_path = dir.join("branding.json");
        let pretty = serde_json::to_string_pretty(self)
            .map_err(|e| format!("serialize branding: {e}"))?;
        std::fs::write(&json_path, pretty)
            .map_err(|e| format!("write '{}': {e}", json_path.display()))?;
        Ok(json_path)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save_to_dir(&self, _dir: &Path) -> Result<PathBuf, String> {
        Err("save_to_dir requires desktop filesystem".into())
    }

    /// Discovers active FormBranding using priority order:
    /// 1) Explicit CLI --branding-dir
    /// 2) FOSSBOOKS_BRANDING_DIR environment variable
    /// 3) %LOCALAPPDATA%\FOSSBooks\branding\
    /// 4) <exe_dir>\branding\ (deployed by client-branded Setup packages)
    /// 5) Generic zero-PII default_for_company(fallback_company)
    #[cfg(not(target_arch = "wasm32"))]
    pub fn discover_active(
        cli_branding_dir: Option<&Path>,
        fallback_company: &str,
    ) -> (Self, Option<PathBuf>) {
        let mut search: Vec<PathBuf> = Vec::new();
        if let Some(cli) = cli_branding_dir {
            search.push(cli.to_path_buf());
        }
        if let Ok(env_dir) = std::env::var("FOSSBOOKS_BRANDING_DIR") {
            let trimmed = env_dir.trim();
            if !trimmed.is_empty() {
                search.push(PathBuf::from(trimmed));
            }
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            if !local_app.trim().is_empty() {
                search.push(PathBuf::from(local_app).join("FOSSBooks").join("branding"));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                search.push(parent.join("branding"));
            }
        }
        for dir in search {
            if dir.join("branding.json").exists() {
                if let Ok(b) = Self::load_from_dir(&dir) {
                    return (b, Some(dir));
                }
            }
        }
        (Self::default_for_company(fallback_company), None)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn discover_active(
        _cli_branding_dir: Option<&Path>,
        fallback_company: &str,
    ) -> (Self, Option<PathBuf>) {
        (Self::default_for_company(fallback_company), None)
    }

    /// Returns a sensible default per-user branding folder for saving UI customizations.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn default_user_branding_dir() -> PathBuf {
        std::env::var("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("FOSSBooks").join("branding"))
            .unwrap_or_else(|_| PathBuf::from("branding"))
    }
}

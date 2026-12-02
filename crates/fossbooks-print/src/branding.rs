use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
        }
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

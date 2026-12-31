use crate::directory_sync;
use fossbooks_print::{
    list_windows_printers, load_logo_from_path, print_doc_win32, save_and_open_pdf, FormBranding,
    LogoImage, PrintDoc, PrinterInfo,
};
use fossbooks_ui::PrintHandle;
use std::path::{Path, PathBuf};

pub struct NativePrintHandle {
    pub branding_save_dir: PathBuf,
    pub source_branding_dir: Option<PathBuf>,
    pub email_company_name: String,
}

impl Default for NativePrintHandle {
    fn default() -> Self {
        Self {
            branding_save_dir: FormBranding::default_user_branding_dir(),
            source_branding_dir: None,
            email_company_name: "FOSSBooks 27".into(),
        }
    }
}

impl NativePrintHandle {
    pub fn with_branding(save_dir: PathBuf, source_dir: Option<PathBuf>, company_name: String) -> Self {
        Self {
            branding_save_dir: save_dir,
            source_branding_dir: source_dir,
            email_company_name: if company_name.trim().is_empty() {
                "FOSSBooks 27".into()
            } else {
                company_name
            },
        }
    }
}

fn pdf_export_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Documents").join("FOSSBooks PDFs"))
        .unwrap_or_else(|_| std::env::temp_dir().join("fossbooks_print"))
}

impl PrintHandle for NativePrintHandle {
    fn list_printers(&self) -> Vec<PrinterInfo> {
        list_windows_printers()
    }

    fn print_direct(&self, doc: &PrintDoc, printer_name: &str, copies: u16) -> Result<String, String> {
        print_doc_win32(doc, printer_name, copies)
    }

    fn save_pdf(&self, doc: &PrintDoc) -> Result<String, String> {
        let safe: String = doc
            .title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let target = pdf_export_dir().join(format!("{safe}.pdf"));
        let p = save_and_open_pdf(doc, Some(&target))?;
        Ok(format!("Saved PDF to {}", p.display()))
    }

    fn open_pdf(&self, doc: &PrintDoc) -> Result<String, String> {
        let p = save_and_open_pdf(doc, None)?;
        Ok(format!("Opened PDF: {}", p.display()))
    }

    fn email_pdf_draft(&self, doc: &PrintDoc, to_email: &str) -> Result<String, String> {
        let safe: String = doc
            .title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let target = std::env::temp_dir()
            .join("fossbooks_print")
            .join(format!("{safe}_{ts}.pdf"));
        let p = save_and_open_pdf(doc, Some(&target))?;
        let body = format!(
            "Hello,\n\nPlease find the attached PDF for {}.\n\nThank you,\n{}",
            doc.title, self.email_company_name
        );
        directory_sync::open_outlook_draft(to_email, &doc.title, &body, Some(&p))
    }

    fn save_csv_report(&self, filename: &str, csv: &str) -> Result<String, String> {
        let safe: String = filename
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
            .collect();
        let dir = std::env::var("USERPROFILE")
            .map(|p| PathBuf::from(p).join("Documents").join("FOSSBooks Reports"))
            .unwrap_or_else(|_| std::env::temp_dir().join("fossbooks_reports"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let target = dir.join(safe);
        std::fs::write(&target, csv.as_bytes()).map_err(|e| e.to_string())?;
        Ok(format!("Exported CSV to {}", target.display()))
    }

    fn save_branding(&self, branding: &FormBranding) -> Result<String, String> {
        let mut to_save = branding.clone();
        // Copy external or install-dir logo beside branding.json so user overrides preserve the logo.
        let logo_raw = to_save.logo_path.trim().to_string();
        if !logo_raw.is_empty() {
            let p = Path::new(&logo_raw);
            let resolved = if p.is_absolute() || p.exists() {
                Some(p.to_path_buf())
            } else if let Some(src_dir) = &self.source_branding_dir {
                let cand = src_dir.join(p);
                cand.exists().then_some(cand)
            } else {
                None
            };
            if let Some(src) = resolved {
                if src.parent() != Some(self.branding_save_dir.as_path()) {
                    let _ = std::fs::create_dir_all(&self.branding_save_dir);
                    let ext = src
                        .extension()
                        .and_then(|e| e.to_str())
                        .filter(|e| !e.is_empty())
                        .unwrap_or("png");
                    let dst_name = format!("logo.{ext}");
                    let dst = self.branding_save_dir.join(&dst_name);
                    if std::fs::copy(&src, &dst).is_ok() {
                        to_save.logo_path = dst_name;
                    }
                }
            }
        }
        let saved = to_save.save_to_dir(&self.branding_save_dir)?;
        Ok(format!("Saved letterhead & form branding to {}", saved.display()))
    }

    fn load_logo(&self, path: &str) -> Result<LogoImage, String> {
        let trimmed = path.trim();
        let p = Path::new(trimmed);
        if p.is_absolute() || p.exists() {
            load_logo_from_path(p)
        } else {
            let in_save = self.branding_save_dir.join(p);
            if in_save.exists() {
                load_logo_from_path(&in_save)
            } else if let Some(src_dir) = &self.source_branding_dir {
                load_logo_from_path(&src_dir.join(p))
            } else {
                load_logo_from_path(&in_save)
            }
        }
    }
}

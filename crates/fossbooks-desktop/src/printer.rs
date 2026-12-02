use crate::directory_sync;
use fossbooks_print::{list_windows_printers, print_doc_win32, save_and_open_pdf, PrintDoc, PrinterInfo};
use fossbooks_ui::PrintHandle;
use std::path::PathBuf;

#[derive(Default)]
pub struct NativePrintHandle;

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
        let target = std::env::temp_dir().join("fossbooks_print").join(format!("{safe}.pdf"));
        let p = save_and_open_pdf(doc, Some(&target))?;
        let body = format!(
            "Hello,\n\nPlease find the attached PDF for {}.\n\nThank you,\nNorthwind Wholesale Supply",
            doc.title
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
}

use crate::ir::{DrawOp, PrintDoc, TextAlign};
use std::fmt::Write as _;

fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) >= 32 && (c as u32) <= 126 => out.push(c),
            '—' | '–' => out.push('-'),
            _ => out.push(' '),
        }
    }
    out
}

fn rgb_norm(rgb: [u8; 3]) -> (f32, f32, f32) {
    (
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    )
}

/// Renders a multi-page `PrintDoc` into pure-Rust vector PDF 1.4 bytes.
pub fn render_pdf(doc: &PrintDoc) -> Vec<u8> {
    let mut objs: Vec<Vec<u8>> = Vec::new();
    // 1: Catalog, 2: Pages, 3: Font Helvetica, 4: Font Helvetica-Bold
    objs.push(Vec::new());
    objs.push(Vec::new());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec());

    let mut page_ids = Vec::new();
    let h = doc.page_height_pt;

    for page in &doc.pages {
        let mut stream = String::new();
        for op in &page.ops {
            match op {
                DrawOp::FillRect { x, y, w, h: rh, rgb } => {
                    let (r, g, b) = rgb_norm(*rgb);
                    let pdf_y = h - (*y + *rh);
                    let _ = writeln!(stream, "{r:.3} {g:.3} {b:.3} rg {x:.2} {pdf_y:.2} {w:.2} {rh:.2} re f");
                }
                DrawOp::StrokeRect {
                    x,
                    y,
                    w,
                    h: rh,
                    rgb,
                    width_pt,
                } => {
                    let (r, g, b) = rgb_norm(*rgb);
                    let pdf_y = h - (*y + *rh);
                    let _ = writeln!(
                        stream,
                        "{width_pt:.2} w {r:.3} {g:.3} {b:.3} RG {x:.2} {pdf_y:.2} {w:.2} {rh:.2} re S"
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
                    let (r, g, b) = rgb_norm(*rgb);
                    let py1 = h - *y1;
                    let py2 = h - *y2;
                    let _ = writeln!(
                        stream,
                        "{width_pt:.2} w {r:.3} {g:.3} {b:.3} RG {x1:.2} {py1:.2} m {x2:.2} {py2:.2} l S"
                    );
                }
                DrawOp::Text {
                    x,
                    y,
                    size_pt,
                    bold,
                    align,
                    rgb,
                    text,
                } => {
                    let (r, g, b) = rgb_norm(*rgb);
                    let approx_w = (text.chars().count() as f32) * (*size_pt) * 0.49;
                    let tx = match align {
                        TextAlign::Left => *x,
                        TextAlign::Center => (*x - approx_w * 0.5).max(8.0),
                        TextAlign::Right => (*x - approx_w).max(8.0),
                    };
                    let ty = h - (*y + *size_pt * 0.85);
                    let font = if *bold { "/F2" } else { "/F1" };
                    let esc = pdf_escape(text);
                    let _ = writeln!(
                        stream,
                        "BT {r:.3} {g:.3} {b:.3} rg {font} {size_pt:.1} Tf 1 0 0 1 {tx:.2} {ty:.2} Tm ({esc}) Tj ET"
                    );
                }
            }
        }

        let content_bytes = stream.into_bytes();
        let content_id = objs.len() + 1;
        let mut cobj = format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
        cobj.extend_from_slice(&content_bytes);
        cobj.extend_from_slice(b"\nendstream");
        objs.push(cobj);

        let page_id = objs.len() + 1;
        page_ids.push(page_id);
        let pobj = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_id} 0 R >>",
            doc.page_width_pt, doc.page_height_pt
        )
        .into_bytes();
        objs.push(pobj);
    }

    let kids: Vec<String> = page_ids.iter().map(|id| format!("{id} 0 R")).collect();
    objs[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    objs[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        page_ids.len()
    )
    .into_bytes();

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = vec![0usize; objs.len() + 1];
    for (idx, body) in objs.iter().enumerate() {
        let obj_num = idx + 1;
        offsets[obj_num] = out.len();
        out.extend_from_slice(format!("{obj_num} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }

    let xref_pos = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets.iter().skip(1) {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

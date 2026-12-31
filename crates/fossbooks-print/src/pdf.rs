use crate::ir::{DrawOp, PrintDoc, TextAlign};
use std::collections::HashMap;
use std::fmt::Write as _;

fn win1252_byte(ch: char) -> Option<u8> {
    let cp = ch as u32;
    if (0x20..=0x7E).contains(&cp) || (0xA0..=0xFF).contains(&cp) {
        return Some(cp as u8);
    }
    match ch {
        '€' => Some(0x80),
        '‚' => Some(0x82),
        'ƒ' => Some(0x83),
        '„' => Some(0x84),
        '…' => Some(0x85),
        '†' => Some(0x86),
        '‡' => Some(0x87),
        'ˆ' => Some(0x88),
        '‰' => Some(0x89),
        'Š' => Some(0x8A),
        '‹' => Some(0x8B),
        'Œ' => Some(0x8C),
        'Ž' => Some(0x8E),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '•' => Some(0x95),
        '–' => Some(0x96),
        '—' => Some(0x97),
        '˜' => Some(0x98),
        '™' => Some(0x99),
        'š' => Some(0x9A),
        '›' => Some(0x9B),
        'œ' => Some(0x9C),
        'ž' => Some(0x9E),
        'Ÿ' => Some(0x9F),
        _ => None,
    }
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) >= 32 && (c as u32) <= 126 => out.push(c),
            c => {
                if let Some(b) = win1252_byte(c) {
                    let _ = write!(out, "\\{:03o}", b);
                } else {
                    out.push('?');
                }
            }
        }
    }
    out
}

/// Accurate Helvetica / Helvetica-Bold width estimator (in em units) so right/center aligned
/// titles and currency amounts do not clip past the 612pt page edge.
fn helvetica_text_width_pt(text: &str, size_pt: f32, bold: bool) -> f32 {
    let mut em = 0.0_f32;
    for ch in text.chars() {
        let w = match ch {
            ' ' | 'i' | 'l' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | '`' => 0.28,
            'I' | 'j' | 't' | 'f' | 'r' | '(' | ')' | '[' | ']' | '-' | '/' => 0.34,
            'a'..='z' => match ch {
                'm' | 'w' => 0.83,
                _ => 0.54,
            },
            '0'..='9' | '$' | '+' | '=' | '#' | '*' => 0.56,
            'A'..='Z' => match ch {
                'M' | 'W' => 0.88,
                'Q' | 'O' | 'G' | 'D' | 'H' | 'N' | 'U' => 0.74,
                'J' | 'L' | 'F' | 'T' | 'E' | 'Z' => 0.60,
                _ => 0.69,
            },
            '%' | '@' | '&' => 0.85,
            _ => 0.56,
        };
        em += if bold { w * 1.07 } else { w };
    }
    em * size_pt
}

fn rgb_norm(rgb: [u8; 3]) -> (f32, f32, f32) {
    (
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    )
}

fn rgba_to_white_rgb24(rgba: &[u8]) -> Vec<u8> {
    let px_count = rgba.len() / 4;
    let mut out = Vec::with_capacity(px_count * 3);
    for chunk in rgba.as_chunks::<4>().0 {
        let a = chunk[3] as u16;
        let inv = 255 - a;
        let r = ((chunk[0] as u16 * a + 255 * inv) / 255) as u8;
        let g = ((chunk[1] as u16 * a + 255 * inv) / 255) as u8;
        let b = ((chunk[2] as u16 * a + 255 * inv) / 255) as u8;
        out.push(r);
        out.push(g);
        out.push(b);
    }
    out
}

/// Renders a multi-page `PrintDoc` into pure-Rust vector PDF 1.4 bytes (including embedded Image XObjects).
pub fn render_pdf(doc: &PrintDoc) -> Vec<u8> {
    // 1: Catalog, 2: Pages, 3: Font Helvetica (WinAnsi), 4: Font Helvetica-Bold (WinAnsi)
    let mut objs: Vec<Vec<u8>> = vec![
        Vec::new(),
        Vec::new(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    ];

    // Pre-emit unique Image XObjects across all pages
    let mut xobj_by_key: HashMap<u64, (String, usize)> = HashMap::new();
    for page in &doc.pages {
        for op in &page.ops {
            if let DrawOp::Image {
                width_px,
                height_px,
                rgba,
                cache_key,
                ..
            } = op
            {
                if !xobj_by_key.contains_key(cache_key) && *width_px > 0 && *height_px > 0 {
                    let rgb24 = rgba_to_white_rgb24(rgba);
                    let im_idx = xobj_by_key.len() + 1;
                    let im_name = format!("Im{im_idx}");
                    let obj_id = objs.len() + 1;
                    let mut im_obj = format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length {} >>\nstream\n",
                        width_px,
                        height_px,
                        rgb24.len()
                    )
                    .into_bytes();
                    im_obj.extend_from_slice(&rgb24);
                    im_obj.extend_from_slice(b"\nendstream");
                    objs.push(im_obj);
                    xobj_by_key.insert(*cache_key, (im_name, obj_id));
                }
            }
        }
    }

    let mut page_ids = Vec::new();
    let h = doc.page_height_pt;

    for page in &doc.pages {
        let mut stream = String::new();
        let mut page_xobjs: Vec<(String, usize)> = Vec::new();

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
                    let approx_w = helvetica_text_width_pt(text, *size_pt, *bold);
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
                DrawOp::Image {
                    x,
                    y,
                    w,
                    h: ih,
                    cache_key,
                    ..
                } => {
                    if let Some((im_name, obj_id)) = xobj_by_key.get(cache_key) {
                        if !page_xobjs.iter().any(|(n, _)| n == im_name) {
                            page_xobjs.push((im_name.clone(), *obj_id));
                        }
                        let pdf_y = h - (*y + *ih);
                        let _ = writeln!(
                            stream,
                            "q {w:.2} 0 0 {ih:.2} {x:.2} {pdf_y:.2} cm /{im_name} Do Q"
                        );
                    }
                }
            }
        }

        let content_bytes = stream.into_bytes();
        let content_id = objs.len() + 1;
        let mut cobj = format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
        cobj.extend_from_slice(&content_bytes);
        cobj.extend_from_slice(b"\nendstream");
        objs.push(cobj);

        let xobj_dict = if page_xobjs.is_empty() {
            String::new()
        } else {
            let entries: Vec<String> = page_xobjs
                .iter()
                .map(|(n, id)| format!("/{n} {id} 0 R"))
                .collect();
            format!(" /XObject << {} >>", entries.join(" "))
        };

        let page_id = objs.len() + 1;
        page_ids.push(page_id);
        let pobj = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >>{xobj_dict} >> /Contents {content_id} 0 R >>",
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

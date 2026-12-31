use crate::ir::PrintDoc;
use crate::pdf::render_pdf;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PrinterInfo {
    pub name: String,
    pub is_default: bool,
    pub port: String,
    pub status: String,
}

pub fn list_windows_printers() -> Vec<PrinterInfo> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = r#"
$def = (Get-CimInstance Win32_Printer -ErrorAction SilentlyContinue | Where-Object { $_.Default } | Select-Object -First 1).Name
Get-Printer -ErrorAction SilentlyContinue | ForEach-Object {
    $isDef = if ($_.Name -eq $def) { '1' } else { '0' }
    "{0}`t{1}`t{2}`t{3}" -f $_.Name, $isDef, $_.PortName, $_.PrinterStatus
}
"#;
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let txt = String::from_utf8_lossy(&out.stdout);
                let mut list = Vec::new();
                for line in txt.lines() {
                    let parts: Vec<&str> = line.split('\t').collect();
                    if !parts[0].trim().is_empty() {
                        list.push(PrinterInfo {
                            name: parts[0].trim().to_string(),
                            is_default: parts.get(1).copied() == Some("1"),
                            port: parts.get(2).unwrap_or(&"").trim().to_string(),
                            status: parts.get(3).unwrap_or(&"Normal").trim().to_string(),
                        });
                    }
                }
                if !list.is_empty() {
                    return list;
                }
            }
        }
    }
    vec![PrinterInfo {
        name: "Microsoft Print to PDF".into(),
        is_default: true,
        port: "PORTPROMPT:".into(),
        status: "Normal".into(),
    }]
}

pub fn save_and_open_pdf(doc: &PrintDoc, out_path: Option<&Path>) -> Result<PathBuf, String> {
    let bytes = render_pdf(doc);
    let path = match out_path {
        Some(p) => p.to_path_buf(),
        None => {
            let safe_name: String = doc
                .title
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                .collect();
            let dir = std::env::temp_dir().join("fossbooks_print");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            dir.join(format!("{safe_name}_{ts}.pdf"))
        }
    };
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::write(&path, bytes).map_err(|e| e.to_string())?;

    if out_path.is_none() {
        #[cfg(windows)]
        {
            open_shell_path_win32(&path);
        }
    }
    Ok(path)
}

#[cfg(windows)]
fn open_shell_path_win32(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let file_w: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(windows)]
pub fn print_doc_win32(doc: &PrintDoc, printer_name: &str, copies: u16) -> Result<String, String> {
    use crate::ir::{DrawOp, TextAlign};
    use std::ptr;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Storage::Xps::{
        AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    fn colorref(rgb: [u8; 3]) -> u32 {
        (rgb[0] as u32) | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
    }

    let w_driver = wide("WINSPOOL");
    let w_printer = wide(printer_name);
    let hdc = unsafe { CreateDCW(w_driver.as_ptr(), w_printer.as_ptr(), ptr::null(), ptr::null()) };
    if hdc.is_null() {
        return Err(format!("CreateDCW failed for printer '{printer_name}'"));
    }

    let dpi_x = unsafe { GetDeviceCaps(hdc, LOGPIXELSX as i32) }.max(72) as f32;
    let dpi_y = unsafe { GetDeviceCaps(hdc, LOGPIXELSY as i32) }.max(72) as f32;
    let off_x = unsafe { GetDeviceCaps(hdc, PHYSICALOFFSETX as i32) }.max(0);
    let off_y = unsafe { GetDeviceCaps(hdc, PHYSICALOFFSETY as i32) }.max(0);
    let sx = dpi_x / 72.0;
    let sy = dpi_y / 72.0;
    let px_x = |pt: f32| (pt * sx).round() as i32 - off_x;
    let px_y = |pt: f32| (pt * sy).round() as i32 - off_y;

    let w_title = wide(&doc.title);
    let di = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: w_title.as_ptr(),
        lpszOutput: ptr::null(),
        lpszDatatype: ptr::null(),
        fwType: 0,
    };

    let job_id = unsafe { StartDocW(hdc, &di) };
    if job_id <= 0 {
        unsafe { DeleteDC(hdc) };
        return Err(format!("StartDocW failed for '{printer_name}'"));
    }

    let w_face = wide("Segoe UI");
    let copy_count = copies.max(1);
    for _copy in 0..copy_count {
        for page in &doc.pages {
            if unsafe { StartPage(hdc) } <= 0 {
                unsafe {
                    AbortDoc(hdc);
                    DeleteDC(hdc);
                }
                return Err("StartPage failed".into());
            }

            unsafe { SetBkMode(hdc, TRANSPARENT as i32) };

            for op in &page.ops {
                match op {
                    DrawOp::FillRect { x, y, w, h, rgb } => {
                        let rc = windows_sys::Win32::Foundation::RECT {
                            left: px_x(*x),
                            top: px_y(*y),
                            right: px_x(*x + *w),
                            bottom: px_y(*y + *h),
                        };
                        let brush = unsafe { CreateSolidBrush(colorref(*rgb)) };
                        unsafe {
                            FillRect(hdc, &rc, brush);
                            DeleteObject(brush);
                        }
                    }
                    DrawOp::StrokeRect { x, y, w, h, rgb, width_pt } => {
                        let pw = (*width_pt * sx).round().max(1.0) as i32;
                        let pen = unsafe { CreatePen(PS_SOLID as i32, pw, colorref(*rgb)) };
                        let old_pen = unsafe { SelectObject(hdc, pen) };
                        let null_brush = unsafe { GetStockObject(NULL_BRUSH as i32) };
                        let old_brush = unsafe { SelectObject(hdc, null_brush) };
                        unsafe {
                            Rectangle(
                                hdc,
                                px_x(*x),
                                px_y(*y),
                                px_x(*x + *w),
                                px_y(*y + *h),
                            );
                            SelectObject(hdc, old_brush);
                            SelectObject(hdc, old_pen);
                            DeleteObject(pen);
                        }
                    }
                    DrawOp::Line { x1, y1, x2, y2, rgb, width_pt } => {
                        let pw = (*width_pt * sx).round().max(1.0) as i32;
                        let pen = unsafe { CreatePen(PS_SOLID as i32, pw, colorref(*rgb)) };
                        let old_pen = unsafe { SelectObject(hdc, pen) };
                        unsafe {
                            MoveToEx(hdc, px_x(*x1), px_y(*y1), ptr::null_mut());
                            LineTo(hdc, px_x(*x2), px_y(*y2));
                            SelectObject(hdc, old_pen);
                            DeleteObject(pen);
                        }
                    }
                    DrawOp::Text { x, y, size_pt, bold, align, rgb, text } => {
                        let px_h = -((*size_pt * sy).round().max(8.0) as i32);
                        let weight = if *bold { 700 } else { 400 };
                        let font = unsafe {
                            CreateFontW(
                                px_h, 0, 0, 0, weight, 0, 0, 0,
                                DEFAULT_CHARSET as u32,
                                OUT_DEFAULT_PRECIS as u32,
                                CLIP_DEFAULT_PRECIS as u32,
                                CLEARTYPE_QUALITY as u32,
                                FF_SWISS as u32,
                                w_face.as_ptr(),
                            )
                        };
                        let old_font = unsafe { SelectObject(hdc, font) };
                        let gdi_align = match align {
                            TextAlign::Left => TA_LEFT | TA_TOP,
                            TextAlign::Center => TA_CENTER | TA_TOP,
                            TextAlign::Right => TA_RIGHT | TA_TOP,
                        };
                        unsafe {
                            SetTextAlign(hdc, gdi_align as u32);
                            SetTextColor(hdc, colorref(*rgb));
                        }
                        let utf16: Vec<u16> = text.encode_utf16().collect();
                        unsafe {
                            TextOutW(
                                hdc,
                                px_x(*x),
                                px_y(*y),
                                utf16.as_ptr(),
                                utf16.len() as i32,
                            );
                            SelectObject(hdc, old_font);
                            DeleteObject(font);
                        }
                    }
                    DrawOp::Image {
                        x,
                        y,
                        w,
                        h,
                        width_px,
                        height_px,
                        rgba,
                        ..
                    } => {
                        let expected_bytes = (*width_px as usize)
                            .saturating_mul(*height_px as usize)
                            .saturating_mul(4);
                        if *width_px > 0 && *height_px > 0 && rgba.len() >= expected_bytes {
                            let mut bgra = Vec::with_capacity(expected_bytes);
                            for px in rgba[..expected_bytes].chunks_exact(4) {
                                let a = px[3] as u16;
                                let inv = 255 - a;
                                let r = ((px[0] as u16 * a + 255 * inv) / 255) as u8;
                                let g = ((px[1] as u16 * a + 255 * inv) / 255) as u8;
                                let b = ((px[2] as u16 * a + 255 * inv) / 255) as u8;
                                bgra.push(b);
                                bgra.push(g);
                                bgra.push(r);
                                bgra.push(255);
                            }
                            let bmi = BITMAPINFO {
                                bmiHeader: BITMAPINFOHEADER {
                                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                    biWidth: *width_px as i32,
                                    biHeight: -(*height_px as i32),
                                    biPlanes: 1,
                                    biBitCount: 32,
                                    biCompression: BI_RGB as u32,
                                    biSizeImage: 0,
                                    biXPelsPerMeter: 0,
                                    biYPelsPerMeter: 0,
                                    biClrUsed: 0,
                                    biClrImportant: 0,
                                },
                                bmiColors: [RGBQUAD {
                                    rgbBlue: 0,
                                    rgbGreen: 0,
                                    rgbRed: 0,
                                    rgbReserved: 0,
                                }],
                            };
                            unsafe {
                                SetStretchBltMode(hdc, HALFTONE as i32);
                                SetBrushOrgEx(hdc, 0, 0, ptr::null_mut());
                                StretchDIBits(
                                    hdc,
                                    px_x(*x),
                                    px_y(*y),
                                    (*w * sx).round() as i32,
                                    (*h * sy).round() as i32,
                                    0,
                                    0,
                                    *width_px as i32,
                                    *height_px as i32,
                                    bgra.as_ptr().cast(),
                                    &bmi,
                                    DIB_RGB_COLORS,
                                    SRCCOPY,
                                );
                            }
                        }
                    }
                }
            }

            if unsafe { EndPage(hdc) } <= 0 {
                unsafe {
                    AbortDoc(hdc);
                    DeleteDC(hdc);
                }
                return Err("EndPage failed".into());
            }
        }
    }

    unsafe {
        EndDoc(hdc);
        DeleteDC(hdc);
    }
    Ok(format!(
        "Spooled '{}' ({} page(s), {} copy/copies) directly to {} via Win32 GDI",
        doc.title,
        doc.pages.len(),
        copy_count,
        printer_name
    ))
}

#[cfg(not(windows))]
pub fn print_doc_win32(_doc: &PrintDoc, printer_name: &str, _copies: u16) -> Result<String, String> {
    Err(format!(
        "Direct Win32 GDI spooling to {printer_name} requires Windows; use Save PDF instead."
    ))
}

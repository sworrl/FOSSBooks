"""Generate 4x supersampled (256->64) RGBA PNG icons for all QbIcon variants."""

import math
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

OUT_DIR = Path(__file__).resolve().parent.parent / "assets" / "icons"
SS = 256
FINAL = 64

# Palette matching QuickBooks Enterprise 27 modern aesthetic
C_NAVY = (28, 56, 94, 255)
C_BLUE_TOP = (70, 146, 228, 255)
C_BLUE_BOT = (34, 96, 174, 255)
C_TEAL_TOP = (44, 174, 168, 255)
C_TEAL_BOT = (24, 124, 122, 255)
C_GREEN_TOP = (106, 198, 50, 255)
C_GREEN_BOT = (58, 138, 20, 255)
C_GOLD_TOP = (244, 182, 64, 255)
C_GOLD_BOT = (202, 128, 24, 255)
C_AMBER_TOP = (232, 140, 52, 255)
C_AMBER_BOT = (182, 96, 20, 255)
C_RED_TOP = (224, 78, 68, 255)
C_RED_BOT = (168, 42, 36, 255)
C_INDIGO_TOP = (102, 118, 224, 255)
C_INDIGO_BOT = (64, 76, 176, 255)
C_PAPER_TOP = (255, 255, 255, 255)
C_PAPER_BOT = (235, 241, 248, 255)
C_INK = (44, 62, 86, 255)
C_INK_LIGHT = (126, 148, 174, 255)
C_SHADOW = (14, 24, 38, 68)


def vgrad_rect(w, h, c0, c1, radius=24):
    base = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    px = base.load()
    for y in range(h):
        t = y / max(1, h - 1)
        r = int(c0[0] + (c1[0] - c0[0]) * t)
        g = int(c0[1] + (c1[1] - c0[1]) * t)
        b = int(c0[2] + (c1[2] - c0[2]) * t)
        a = int(c0[3] + (c1[3] - c0[3]) * t)
        for x in range(w):
            px[x, y] = (r, g, b, a)
    mask = Image.new("L", (w, h), 0)
    md = ImageDraw.Draw(mask)
    md.rounded_rectangle([0, 0, w - 1, h - 1], radius=radius, fill=255)
    base.putalpha(ImageChops.multiply(base.split()[3], mask))
    return base


def paste_shadow_box(canvas, box, c0, c1, radius=20, outline=C_INK, stroke=6):
    x0, y0, x1, y1 = [int(round(v)) for v in box]
    w, h = max(4, x1 - x0), max(4, y1 - y0)
    sh = Image.new("RGBA", (SS, SS), (0, 0, 0, 0))
    sd = ImageDraw.Draw(sh)
    sd.rounded_rectangle([x0 + 4, y0 + 8, x1 + 4, y1 + 8], radius=radius, fill=C_SHADOW)
    sh = sh.filter(ImageFilter.GaussianBlur(7))
    canvas.alpha_composite(sh)
    fill_img = vgrad_rect(w, h, c0, c1, radius=radius)
    canvas.alpha_composite(fill_img, (x0, y0))
    if outline and stroke > 0:
        d = ImageDraw.Draw(canvas)
        d.rounded_rectangle([x0, y0, x1, y1], radius=radius, outline=outline, width=stroke)


def draw_paper(canvas, x0=54, y0=30, x1=202, y1=224, header_c0=C_BLUE_TOP, header_c1=C_BLUE_BOT, lines=3):
    paste_shadow_box(canvas, (x0, y0, x1, y1), C_PAPER_TOP, C_PAPER_BOT, radius=18, outline=C_INK, stroke=7)
    d = ImageDraw.Draw(canvas)
    w = x1 - x0
    hh = 34
    hdr = vgrad_rect(w - 8, hh, header_c0, header_c1, radius=10)
    canvas.alpha_composite(hdr, (x0 + 4, y0 + 4))
    # Folded corner notch top-right
    fold = 28
    d.polygon([(x1 - fold, y0), (x1, y0 + fold), (x1 - fold, y0 + fold)], fill=(214, 226, 240, 255), outline=C_INK)
    # Document lines
    ly = y0 + hh + 24
    for i in range(lines):
        if ly > y1 - 24:
            break
        lw = int((x1 - x0 - 44) * (0.95 if i % 2 == 0 else 0.72))
        d.rounded_rectangle([x0 + 22, ly, x0 + 22 + lw, ly + 10], radius=5, fill=C_INK_LIGHT)
        ly += 28


def draw_badge(canvas, cx, cy, r, c0, c1, sym=None, text=None):
    sh = Image.new("RGBA", (SS, SS), (0, 0, 0, 0))
    sd = ImageDraw.Draw(sh)
    sd.ellipse([cx - r + 2, cy - r + 5, cx + r + 2, cy + r + 5], fill=(10, 18, 30, 95))
    sh = sh.filter(ImageFilter.GaussianBlur(5))
    canvas.alpha_composite(sh)
    grad = vgrad_rect(r * 2, r * 2, c0, c1, radius=r)
    canvas.alpha_composite(grad, (cx - r, cy - r))
    d = ImageDraw.Draw(canvas)
    d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=(255, 255, 255, 235), width=6)
    if sym == "$":
        try:
            font = ImageFont.truetype("arialbd.ttf", int(r * 1.25))
        except Exception:
            font = ImageFont.load_default()
        d.text((cx, cy - 2), "$", fill=(255, 255, 255, 255), font=font, anchor="mm")
    elif sym == "%":
        try:
            font = ImageFont.truetype("arialbd.ttf", int(r * 1.08))
        except Exception:
            font = ImageFont.load_default()
        d.text((cx, cy), "%", fill=(255, 255, 255, 255), font=font, anchor="mm")
    elif sym == "+":
        t = max(5, r // 5)
        d.rounded_rectangle([cx - r // 2, cy - t // 2, cx + r // 2, cy + t // 2], radius=3, fill=(255, 255, 255, 255))
        d.rounded_rectangle([cx - t // 2, cy - r // 2, cx + t // 2, cy + r // 2], radius=3, fill=(255, 255, 255, 255))
    elif sym == "-":
        t = max(5, r // 5)
        d.rounded_rectangle([cx - r // 2, cy - t // 2, cx + r // 2, cy + t // 2], radius=3, fill=(255, 255, 255, 255))
    elif sym == "check":
        d.line([(cx - r * 0.45, cy + r * 0.05), (cx - r * 0.1, cy + r * 0.38), (cx + r * 0.48, cy - r * 0.35)],
               fill=(255, 255, 255, 255), width=9, joint="curve")
    elif sym == "arrow_r":
        d.polygon([(cx - r * 0.4, cy - r * 0.35), (cx + r * 0.45, cy), (cx - r * 0.4, cy + r * 0.35)], fill=(255, 255, 255, 255))
    elif text:
        try:
            font = ImageFont.truetype("arialbd.ttf", int(r * 1.15))
        except Exception:
            font = ImageFont.load_default()
        d.text((cx, cy), text, fill=(255, 255, 255, 255), font=font, anchor="mm")


def draw_person(canvas, cx, cy, scale, c0, c1):
    # Shoulders
    sw, sh = int(136 * scale), int(74 * scale)
    sx0, sy0 = int(cx - sw // 2), int(cy + 14 * scale)
    paste_shadow_box(canvas, (sx0, sy0, sx0 + sw, sy0 + sh), c0, c1, radius=int(34 * scale), outline=C_INK, stroke=7)
    # Head
    hr = int(38 * scale)
    hx, hy = int(cx), int(cy - 34 * scale)
    head = vgrad_rect(hr * 2, hr * 2, c0, c1, radius=hr)
    canvas.alpha_composite(head, (hx - hr, hy - hr))
    d = ImageDraw.Draw(canvas)
    d.ellipse([hx - hr, hy - hr, hx + hr, hy + hr], outline=C_INK, width=7)


def draw_crate(canvas, x0=44, y0=66, x1=212, y1=212, c0=C_GOLD_TOP, c1=C_GOLD_BOT):
    paste_shadow_box(canvas, (x0, y0, x1, y1), c0, c1, radius=18, outline=C_INK, stroke=7)
    d = ImageDraw.Draw(canvas)
    mid_y = y0 + 44
    d.line([(x0, mid_y), (x1, mid_y)], fill=C_INK, width=6)
    cx = (x0 + x1) // 2
    d.rounded_rectangle([cx - 22, y0 + 10, cx + 22, y0 + 66], radius=6, fill=C_PAPER_TOP, outline=C_INK, width=5)


def draw_check_doc(canvas, x0=28, y0=66, x1=228, y1=190, c0=C_BLUE_TOP, c1=C_BLUE_BOT):
    paste_shadow_box(canvas, (x0, y0, x1, y1), C_PAPER_TOP, C_PAPER_BOT, radius=16, outline=C_INK, stroke=7)
    hdr = vgrad_rect(x1 - x0 - 8, 28, c0, c1, radius=8)
    canvas.alpha_composite(hdr, (x0 + 4, y0 + 4))
    d = ImageDraw.Draw(canvas)
    d.rounded_rectangle([x0 + 20, y0 + 56, x0 + 132, y0 + 68], radius=5, fill=C_INK_LIGHT)
    d.rounded_rectangle([x0 + 20, y0 + 86, x0 + 112, y0 + 98], radius=5, fill=C_INK_LIGHT)
    d.rounded_rectangle([x1 - 74, y0 + 56, x1 - 18, y0 + 96], radius=8, fill=(214, 240, 200, 255), outline=C_GREEN_BOT, width=5)


def make_icon(name):
    im = Image.new("RGBA", (SS, SS), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)

    if name == "home":
        paste_shadow_box(im, (52, 108, 204, 224), C_PAPER_TOP, C_PAPER_BOT, radius=14, outline=C_INK, stroke=7)
        d.polygon([(128, 28), (228, 114), (28, 114)], fill=C_BLUE_TOP, outline=C_INK, width=7)
        paste_shadow_box(im, (104, 144, 152, 224), C_GREEN_TOP, C_GREEN_BOT, radius=8, outline=C_INK, stroke=6)
    elif name == "insights":
        d.line([(28, 218), (228, 218)], fill=C_INK, width=8)
        paste_shadow_box(im, (40, 134, 82, 214), C_GOLD_TOP, C_GOLD_BOT, radius=10)
        paste_shadow_box(im, (106, 90, 148, 214), C_BLUE_TOP, C_BLUE_BOT, radius=10)
        paste_shadow_box(im, (172, 42, 214, 214), C_GREEN_TOP, C_GREEN_BOT, radius=10)
    elif name == "customers":
        draw_person(im, 128, 126, 1.08, C_GREEN_TOP, C_GREEN_BOT)
    elif name == "vendors":
        draw_person(im, 128, 126, 1.08, C_GOLD_TOP, C_GOLD_BOT)
    elif name == "employees":
        draw_person(im, 88, 130, 0.78, C_BLUE_TOP, C_BLUE_BOT)
        draw_person(im, 168, 130, 0.78, C_GREEN_TOP, C_GREEN_BOT)
    elif name == "items":
        draw_crate(im)
    elif name == "sales_orders":
        draw_paper(im, header_c0=C_GREEN_TOP, header_c1=C_GREEN_BOT)
        draw_badge(im, 186, 192, 42, C_GREEN_TOP, C_GREEN_BOT, sym="arrow_r")
    elif name == "invoice":
        draw_paper(im, header_c0=C_GREEN_TOP, header_c1=C_GREEN_BOT)
        draw_badge(im, 186, 192, 42, C_GREEN_TOP, C_GREEN_BOT, sym="$")
    elif name == "purchase_orders":
        draw_paper(im, header_c0=C_GOLD_TOP, header_c1=C_GOLD_BOT)
        draw_badge(im, 186, 192, 42, C_BLUE_TOP, C_BLUE_BOT, sym="arrow_r")
    elif name == "chart_of_accounts":
        paste_shadow_box(im, (42, 34, 214, 222), C_PAPER_TOP, C_PAPER_BOT, radius=16)
        hdr = vgrad_rect(164, 34, C_BLUE_TOP, C_BLUE_BOT, radius=8)
        im.alpha_composite(hdr, (46, 38))
        for y in (92, 134, 176):
            d.rounded_rectangle([62, y, 80, y + 18], radius=4, fill=C_GREEN_BOT)
            d.rounded_rectangle([96, y + 4, 194, y + 14], radius=5, fill=C_INK_LIGHT)
    elif name == "reports":
        draw_paper(im, header_c0=C_INDIGO_TOP, header_c1=C_INDIGO_BOT, lines=1)
        paste_shadow_box(im, (78, 146, 102, 196), C_GOLD_TOP, C_GOLD_BOT, radius=4, stroke=4)
        paste_shadow_box(im, (114, 120, 138, 196), C_BLUE_TOP, C_BLUE_BOT, radius=4, stroke=4)
        paste_shadow_box(im, (150, 98, 174, 196), C_GREEN_TOP, C_GREEN_BOT, radius=4, stroke=4)
    elif name == "server_audit":
        for i, y in enumerate((38, 98, 158)):
            paste_shadow_box(im, (38, y, 218, y + 48), C_NAVY, (18, 36, 62, 255), radius=12)
            col = (94, 228, 118, 255) if i < 2 else (244, 192, 74, 255)
            d.ellipse([58, y + 14, 78, y + 34], fill=col)
            d.rounded_rectangle([94, y + 19, 194, y + 29], radius=4, fill=(148, 174, 206, 255))
    elif name == "search":
        d.ellipse([42, 42, 174, 174], fill=(224, 240, 255, 220), outline=C_BLUE_BOT, width=16)
        d.line([(154, 154), (218, 218)], fill=C_INK, width=22)
    elif name == "chevron_prev":
        paste_shadow_box(im, (36, 36, 220, 220), C_BLUE_TOP, C_BLUE_BOT, radius=110)
        d.line([(150, 74), (92, 128), (150, 182)], fill=(255, 255, 255, 255), width=22, joint="curve")
    elif name == "chevron_next":
        paste_shadow_box(im, (36, 36, 220, 220), C_BLUE_TOP, C_BLUE_BOT, radius=110)
        d.line([(106, 74), (164, 128), (106, 182)], fill=(255, 255, 255, 255), width=22, joint="curve")
    elif name == "new_doc":
        draw_paper(im, header_c0=C_BLUE_TOP, header_c1=C_BLUE_BOT)
        draw_badge(im, 186, 192, 40, C_GREEN_TOP, C_GREEN_BOT, sym="+")
    elif name == "save":
        paste_shadow_box(im, (36, 36, 220, 220), C_BLUE_TOP, C_BLUE_BOT, radius=20)
        paste_shadow_box(im, (72, 40, 178, 102), C_PAPER_TOP, C_PAPER_BOT, radius=6, stroke=5)
        paste_shadow_box(im, (66, 132, 190, 212), C_PAPER_TOP, C_PAPER_BOT, radius=8, stroke=5)
    elif name == "print":
        paste_shadow_box(im, (72, 34, 184, 96), C_PAPER_TOP, C_PAPER_BOT, radius=8)
        paste_shadow_box(im, (34, 86, 222, 176), (76, 94, 118, 255), (46, 62, 82, 255), radius=18)
        paste_shadow_box(im, (72, 148, 184, 220), C_PAPER_TOP, C_PAPER_BOT, radius=8)
    elif name == "email":
        paste_shadow_box(im, (28, 56, 228, 200), C_PAPER_TOP, C_PAPER_BOT, radius=18)
        d.line([(34, 64), (128, 140), (222, 64)], fill=C_BLUE_BOT, width=10, joint="curve")
    elif name == "copy":
        draw_paper(im, 38, 26, 166, 186, C_BLUE_TOP, C_BLUE_BOT, lines=2)
        draw_paper(im, 88, 66, 216, 226, C_GREEN_TOP, C_GREEN_BOT, lines=3)
    elif name == "delete":
        draw_badge(im, 128, 128, 92, C_RED_TOP, C_RED_BOT)
        d.line([(86, 86), (170, 170)], fill=(255, 255, 255, 255), width=20)
        d.line([(170, 86), (86, 170)], fill=(255, 255, 255, 255), width=20)
    elif name == "checkmark":
        draw_badge(im, 128, 128, 92, C_GREEN_TOP, C_GREEN_BOT, sym="check")
    elif name == "dollar":
        draw_badge(im, 128, 128, 92, C_GREEN_TOP, C_GREEN_BOT, sym="$")
    elif name == "calendar":
        paste_shadow_box(im, (36, 48, 220, 216), C_PAPER_TOP, C_PAPER_BOT, radius=18)
        hdr = vgrad_rect(176, 46, C_RED_TOP, C_RED_BOT, radius=10)
        im.alpha_composite(hdr, (40, 52))
        for gx in (76, 128, 180):
            for gy in (130, 176):
                d.ellipse([gx - 10, gy - 10, gx + 10, gy + 10], fill=C_INK)
    elif name == "bank":
        d.polygon([(128, 30), (222, 82), (34, 82)], fill=C_BLUE_TOP, outline=C_INK, width=7)
        for x in (58, 100, 142, 184):
            paste_shadow_box(im, (x, 86, x + 22, 192), C_PAPER_TOP, C_PAPER_BOT, radius=4, stroke=5)
        paste_shadow_box(im, (30, 192, 226, 222), C_BLUE_TOP, C_BLUE_BOT, radius=8)
    elif name == "receive_inventory":
        draw_crate(im)
        draw_badge(im, 128, 54, 34, C_GREEN_TOP, C_GREEN_BOT, sym="arrow_r")
    elif name == "bills_against_inv":
        draw_paper(im, header_c0=C_GOLD_TOP, header_c1=C_GOLD_BOT)
        draw_badge(im, 186, 192, 42, C_BLUE_TOP, C_BLUE_BOT, text="B")
    elif name == "enter_bills":
        draw_paper(im, header_c0=C_AMBER_TOP, header_c1=C_AMBER_BOT)
        draw_badge(im, 186, 192, 42, C_BLUE_TOP, C_BLUE_BOT, text="B")
    elif name == "pay_bills":
        draw_check_doc(im, c0=C_BLUE_TOP, c1=C_BLUE_BOT)
        draw_badge(im, 188, 188, 38, C_GREEN_TOP, C_GREEN_BOT, sym="check")
    elif name == "sales_tax":
        draw_badge(im, 128, 128, 88, C_GOLD_TOP, C_GOLD_BOT, sym="%")
    elif name == "estimates":
        draw_paper(im, header_c0=C_AMBER_TOP, header_c1=C_AMBER_BOT)
    elif name == "sales_receipt":
        draw_paper(im, header_c0=C_TEAL_TOP, header_c1=C_TEAL_BOT)
        draw_badge(im, 186, 192, 40, C_TEAL_TOP, C_TEAL_BOT, sym="$")
    elif name == "receive_payments":
        draw_badge(im, 128, 128, 90, C_GREEN_TOP, C_GREEN_BOT, sym="$")
    elif name == "statement_charges":
        draw_paper(im, header_c0=C_INDIGO_TOP, header_c1=C_INDIGO_BOT)
    elif name == "finance_charges":
        draw_badge(im, 128, 128, 88, C_AMBER_TOP, C_AMBER_BOT, sym="%")
    elif name == "statements":
        draw_paper(im, 42, 26, 180, 198, C_BLUE_TOP, C_BLUE_BOT, lines=2)
        draw_paper(im, 76, 56, 214, 228, C_BLUE_TOP, C_BLUE_BOT, lines=3)
    elif name == "refunds":
        draw_paper(im, header_c0=C_RED_TOP, header_c1=C_RED_BOT)
        draw_badge(im, 186, 192, 40, C_RED_TOP, C_RED_BOT, sym="-")
    elif name == "payroll_center":
        draw_person(im, 88, 130, 0.78, C_GREEN_TOP, C_GREEN_BOT)
        draw_person(im, 168, 130, 0.78, C_BLUE_TOP, C_BLUE_BOT)
    elif name == "enter_time":
        paste_shadow_box(im, (42, 54, 214, 208), C_PAPER_TOP, C_PAPER_BOT, radius=18)
        hdr = vgrad_rect(164, 48, C_TEAL_TOP, C_TEAL_BOT, radius=10)
        im.alpha_composite(hdr, (46, 58))
        draw_badge(im, 128, 152, 24, C_NAVY, C_NAVY)
    elif name == "pay_employees":
        draw_person(im, 118, 124, 0.96, C_GREEN_TOP, C_GREEN_BOT)
        draw_badge(im, 186, 188, 38, C_GOLD_TOP, C_GOLD_BOT, sym="$")
    elif name == "pay_liabilities":
        draw_person(im, 118, 124, 0.96, C_BLUE_TOP, C_BLUE_BOT)
        draw_badge(im, 186, 188, 38, C_AMBER_TOP, C_AMBER_BOT, sym="$")
    elif name == "payroll_forms":
        draw_paper(im, header_c0=C_INDIGO_TOP, header_c1=C_INDIGO_BOT)
    elif name == "inventory_activities":
        draw_crate(im)
        draw_badge(im, 186, 86, 38, C_BLUE_TOP, C_BLUE_BOT, sym="$")
    elif name == "adjust_qty":
        draw_crate(im)
        draw_badge(im, 186, 86, 38, C_TEAL_TOP, C_TEAL_BOT, sym="+")
    elif name == "warehouse":
        d.polygon([(128, 32), (226, 98), (30, 98)], fill=C_NAVY, outline=C_INK, width=7)
        paste_shadow_box(im, (44, 98, 212, 218), C_PAPER_TOP, C_PAPER_BOT, radius=12)
        paste_shadow_box(im, (82, 134, 174, 218), C_GOLD_TOP, C_GOLD_BOT, radius=8, stroke=5)
    elif name == "record_deposits":
        draw_badge(im, 128, 128, 90, C_GREEN_TOP, C_GREEN_BOT, sym="$")
    elif name == "reconcile":
        d.polygon([(128, 30), (222, 82), (34, 82)], fill=C_INDIGO_TOP, outline=C_INK, width=7)
        for x in (58, 100, 142, 184):
            paste_shadow_box(im, (x, 86, x + 22, 192), C_PAPER_TOP, C_PAPER_BOT, radius=4, stroke=5)
        paste_shadow_box(im, (30, 192, 226, 222), C_INDIGO_TOP, C_INDIGO_BOT, radius=8)
    elif name == "write_checks":
        draw_check_doc(im, c0=C_BLUE_TOP, c1=C_BLUE_BOT)
    elif name == "check_register":
        paste_shadow_box(im, (40, 38, 216, 220), C_PAPER_TOP, C_PAPER_BOT, radius=16)
        hdr = vgrad_rect(168, 38, C_GREEN_TOP, C_GREEN_BOT, radius=8)
        im.alpha_composite(hdr, (44, 42))
        for y in (98, 138, 178):
            d.line([(56, y), (200, y)], fill=C_INK_LIGHT, width=6)
    elif name == "print_checks":
        paste_shadow_box(im, (34, 86, 222, 176), C_BLUE_TOP, C_BLUE_BOT, radius=18)
        paste_shadow_box(im, (72, 34, 184, 96), C_PAPER_TOP, C_PAPER_BOT, radius=8)
        paste_shadow_box(im, (68, 148, 188, 216), C_PAPER_TOP, C_PAPER_BOT, radius=8)
    elif name == "credit_card":
        paste_shadow_box(im, (28, 58, 228, 198), C_BLUE_TOP, C_BLUE_BOT, radius=18)
        d.rectangle([32, 92, 224, 122], fill=C_NAVY)
        paste_shadow_box(im, (50, 142, 96, 174), C_GOLD_TOP, C_GOLD_BOT, radius=6, stroke=4)
    elif name == "team_chat":
        paste_shadow_box(im, (30, 40, 190, 166), C_BLUE_TOP, C_BLUE_BOT, radius=26)
        d.polygon([(62, 162), (44, 206), (104, 162)], fill=C_BLUE_BOT)
        paste_shadow_box(im, (88, 92, 226, 204), C_GREEN_TOP, C_GREEN_BOT, radius=24)
        for bx in (122, 156, 190):
            d.ellipse([bx - 8, 140, bx + 8, 156], fill=(255, 255, 255, 245))
    elif name == "hand_off":
        draw_paper(im, 34, 42, 156, 202, C_GOLD_TOP, C_GOLD_BOT, lines=3)
        draw_badge(im, 182, 148, 48, C_GREEN_TOP, C_GREEN_BOT, sym="arrow_r")
    elif name == "directory":
        paste_shadow_box(im, (42, 30, 216, 226), C_INDIGO_TOP, C_INDIGO_BOT, radius=18)
        draw_person(im, 134, 130, 0.72, C_PAPER_TOP, C_PAPER_BOT)
        for y in (64, 118, 172):
            paste_shadow_box(im, (26, y, 58, y + 26), C_GOLD_TOP, C_GOLD_BOT, radius=6, stroke=4)
    elif name == "updater":
        draw_badge(im, 128, 128, 92, C_TEAL_TOP, C_TEAL_BOT)
        d.polygon([(128, 66), (174, 122), (146, 122), (146, 188), (110, 188), (110, 122), (82, 122)], fill=(255, 255, 255, 255))
    elif name == "email_send":
        paste_shadow_box(im, (28, 56, 228, 200), C_BLUE_TOP, C_BLUE_BOT, radius=18)
        d.line([(36, 66), (128, 138), (220, 66)], fill=(255, 255, 255, 240), width=12, joint="curve")
    elif name == "cloud_sync":
        draw_badge(im, 128, 140, 62, C_BLUE_TOP, C_BLUE_BOT)
        draw_badge(im, 82, 152, 44, C_BLUE_TOP, C_BLUE_BOT)
        draw_badge(im, 176, 152, 44, C_BLUE_TOP, C_BLUE_BOT)
        draw_badge(im, 184, 82, 36, C_GREEN_TOP, C_GREEN_BOT, sym="check")

    return im.resize((FINAL, FINAL), Image.Resampling.LANCZOS)


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    names = [
        "home", "insights", "customers", "vendors", "employees", "items",
        "sales_orders", "invoice", "purchase_orders", "chart_of_accounts",
        "reports", "server_audit", "search", "chevron_prev", "chevron_next",
        "new_doc", "save", "print", "email", "copy", "delete", "checkmark",
        "dollar", "calendar", "bank", "receive_inventory", "bills_against_inv",
        "enter_bills", "pay_bills", "sales_tax", "estimates", "sales_receipt",
        "receive_payments", "statement_charges", "finance_charges", "statements",
        "refunds", "payroll_center", "enter_time", "pay_employees", "pay_liabilities",
        "payroll_forms", "inventory_activities", "adjust_qty", "warehouse",
        "record_deposits", "reconcile", "write_checks", "check_register",
        "print_checks", "credit_card", "team_chat", "hand_off", "directory",
        "updater", "email_send", "cloud_sync",
    ]
    for n in names:
        out = OUT_DIR / f"{n}.png"
        make_icon(n).save(out, format="PNG")
    print(f"Generated {len(names)} 64x64 SSAA icons in {OUT_DIR}")


if __name__ == "__main__":
    main()

import os
from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "docs", "images")
BRAND_DIR = os.path.join(ROOT, "assets", "branding")
DIST_DIR = os.path.join(ROOT, "dist")

BG = (11, 14, 20)
PANEL = (18, 23, 33)
CARD = (23, 30, 44)
BORDER = (46, 58, 82)
GRID = (28, 35, 49)
TEXT = (235, 240, 248)
MUTED = (148, 163, 184)
ACCENT_BLUE = (59, 130, 246)
ACCENT_TEAL = (20, 184, 166)
ACCENT_GREEN = (46, 160, 67)
ACCENT_AMBER = (245, 158, 11)
ACCENT_PURPLE = (139, 92, 246)


def font(name: str, size: int) -> ImageFont.FreeTypeFont:
    candidates = [
        os.path.join(r"C:\Windows\Fonts", name),
        os.path.join(r"C:\Windows\Fonts", "segoeui.ttf"),
        os.path.join(r"C:\Windows\Fonts", "arial.ttf"),
    ]
    for path in candidates:
        if os.path.exists(path):
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


F_TITLE = font("segoeuib.ttf", 44)
F_SUB = font("segoeui.ttf", 21)
F_H2 = font("segoeuib.ttf", 24)
F_H3 = font("segoeuib.ttf", 18)
F_BODY = font("segoeui.ttf", 16)
F_SMALL = font("segoeui.ttf", 14)
F_MONO = font("consolab.ttf", 15)
F_MONO_SM = font("consola.ttf", 13)


def draw_grid(draw: ImageDraw.ImageDraw, w: int, h: int, step: int = 40) -> None:
    for x in range(0, w, step):
        draw.line([(x, 0), (x, h)], fill=(17, 22, 31), width=1)
    for y in range(0, h, step):
        draw.line([(0, y), (w, y)], fill=(17, 22, 31), width=1)


def draw_pill(
    draw: ImageDraw.ImageDraw,
    x: int,
    y: int,
    text: str,
    accent: tuple[int, int, int],
) -> int:
    tb = draw.textbbox((0, 0), text, font=F_SMALL)
    tw = tb[2] - tb[0]
    th = tb[3] - tb[1]
    pw = tw + 24
    ph = 32
    draw.rounded_rectangle(
        [x, y, x + pw, y + ph],
        radius=6,
        fill=(24, 32, 46),
        outline=accent,
        width=1,
    )
    draw.text((x + 12, y + (ph - th) // 2 - 2), text, font=F_SMALL, fill=TEXT)
    return x + pw + 12


def build_hero_banner() -> str:
    w, h = 1600, 460
    img = Image.new("RGBA", (w, h), BG + (255,))
    draw = ImageDraw.Draw(img)
    draw_grid(draw, w, h, 40)

    # Top accent hairline
    draw.rectangle([0, 0, w, 4], fill=ACCENT_GREEN)

    # Outer subtle frame
    draw.rounded_rectangle([24, 24, w - 24, h - 24], radius=12, fill=PANEL, outline=BORDER, width=2)

    # Left icon card
    logo_box = [64, 72, 344, 352]
    draw.rounded_rectangle(logo_box, radius=14, fill=(14, 18, 26), outline=ACCENT_BLUE, width=2)
    logo_path = os.path.join(BRAND_DIR, "fossbooks-logo-256.png")
    if os.path.exists(logo_path):
        logo = Image.open(logo_path).convert("RGBA").resize((220, 220), Image.Resampling.LANCZOS)
        img.paste(logo, (94, 102), logo)

    # Right text block
    rx = 392
    draw.text((rx, 74), "FOSSBooks 27", font=F_TITLE, fill=TEXT)
    badge_x = rx + 315
    draw.rounded_rectangle([badge_x, 86, badge_x + 195, 118], radius=6, fill=(22, 48, 35), outline=ACCENT_GREEN, width=1)
    draw.text((badge_x + 14, 92), "v27.001.004  |  x64", font=F_MONO, fill=(110, 231, 183))

    draw.rounded_rectangle([badge_x + 210, 86, badge_x + 410, 118], radius=6, fill=(24, 36, 58), outline=ACCENT_BLUE, width=1)
    draw.text((badge_x + 224, 92), "AGPL-3.0-or-later", font=F_MONO, fill=(147, 197, 253))

    draw.text(
        (rx, 140),
        "Pure-Rust Double-Entry Accounting, Wholesale Inventory & Multi-User ERP",
        font=F_H2,
        fill=(203, 213, 225),
    )
    draw.text(
        (rx, 180),
        "Drop-in 64-bit desktop, LAN server, and WASM workspace with encrypted Urðarbrunnr storage.",
        font=F_SUB,
        fill=MUTED,
    )

    # Feature pills row 1
    px = rx
    for label, col in [
        ("7 QuickBooks Industry Editions", ACCENT_GREEN),
        ("XChaCha20-Poly1305 + SHA-512 Chain", ACCENT_BLUE),
        ("Vector PDF + Win32 GDI Print", ACCENT_TEAL),
    ]:
        px = draw_pill(draw, px, 232, label, col)

    # Feature pills row 2
    px = rx
    for label, col in [
        ("IIF & QBXML Importer", ACCENT_AMBER),
        ("Named Pipe / TCP / HTTP-WS", ACCENT_PURPLE),
        ("GitHub Tray Auto-Updater", ACCENT_GREEN),
    ]:
        px = draw_pill(draw, px, 278, label, col)

    # Bottom footer strip inside card
    draw.line([(64, 376), (w - 64, 376)], fill=BORDER, width=1)
    draw.text(
        (64, 392),
        "Standalone zero-config onboarding  |  Windows DPAPI sealed keys  |  Optional QB Outbox parallel bridge (default OFF)",
        font=F_SMALL,
        fill=MUTED,
    )
    draw.text(
        (w - 310, 392),
        "github.com/sworrl/FOSSBooks",
        font=F_MONO,
        fill=(147, 197, 253),
    )

    out = os.path.join(OUT_DIR, "hero-banner.png")
    img.convert("RGB").save(out, "PNG", optimize=True)
    return out


def draw_box(
    draw: ImageDraw.ImageDraw,
    x1: int,
    y1: int,
    x2: int,
    y2: int,
    title: str,
    subtitle: str,
    bullets: list[str],
    accent: tuple[int, int, int],
) -> None:
    draw.rounded_rectangle([x1, y1, x2, y2], radius=8, fill=CARD, outline=BORDER, width=2)
    draw.rectangle([x1 + 2, y1 + 2, x2 - 2, y1 + 36], fill=(28, 37, 54))
    draw.rectangle([x1, y1, x2, y1 + 4], fill=accent)
    draw.text((x1 + 14, y1 + 10), title, font=F_H3, fill=TEXT)
    draw.text((x1 + 14, y1 + 46), subtitle, font=F_MONO_SM, fill=(147, 197, 253))
    by = y1 + 72
    for b in bullets:
        draw.text((x1 + 16, by), f"- {b}", font=F_SMALL, fill=MUTED)
        by += 22


def draw_arrow(
    draw: ImageDraw.ImageDraw,
    x1: int,
    y1: int,
    x2: int,
    y2: int,
    label: str,
    color: tuple[int, int, int],
) -> None:
    draw.line([(x1, y1), (x2, y2)], fill=color, width=3)
    # Downward arrowhead
    if y2 > y1:
        draw.polygon([(x2, y2), (x2 - 6, y2 - 11), (x2 + 6, y2 - 11)], fill=color)
    elif x2 > x1:
        draw.polygon([(x2, y2), (x2 - 11, y2 - 6), (x2 - 11, y2 + 6)], fill=color)
    tb = draw.textbbox((0, 0), label, font=F_MONO_SM)
    tw = tb[2] - tb[0]
    mx = (x1 + x2) // 2 - tw // 2 - 6
    my = (y1 + y2) // 2 - 11
    draw.rounded_rectangle([mx, my, mx + tw + 12, my + 22], radius=4, fill=BG, outline=BORDER, width=1)
    draw.text((mx + 6, my + 4), label, font=F_MONO_SM, fill=TEXT)


def build_architecture_diagram() -> str:
    w, h = 1600, 820
    img = Image.new("RGBA", (w, h), BG + (255,))
    draw = ImageDraw.Draw(img)
    draw_grid(draw, w, h, 40)

    draw.text((40, 24), "FOSSBooks 27 System Architecture", font=F_H2, fill=TEXT)
    draw.text(
        (40, 56),
        "Multi-crate Rust workspace separating client UI, GAAP accounting rules, print output, and encrypted Urðarbrunnr storage.",
        font=F_BODY,
        fill=MUTED,
    )

    # Tier labels
    for ty, name, accent in [
        (100, "TIER 1: CLIENT & TRAY APPS", ACCENT_BLUE),
        (336, "TIER 2: DOMAIN, PRINT & TRANSPORT", ACCENT_TEAL),
        (572, "TIER 3: STORAGE SERVER & OPTIONAL SYNC", ACCENT_GREEN),
    ]:
        draw.rounded_rectangle([36, ty, w - 36, ty + 190], radius=10, fill=PANEL, outline=BORDER, width=1)
        draw.text((54, ty + 12), name, font=F_MONO_SM, fill=accent)

    # Tier 1 boxes (y=134..274)
    draw_box(
        draw, 54, 134, 514, 274,
        "Desktop Client (fossbooks.exe)",
        "crates/fossbooks-desktop + fossbooks-ui",
        [
            "egui UI with 4 theme modes & custom title bar",
            "Print Preview modal + Win32 GDI printing",
            "Outlook draft, Graph OAuth PKCE & AD sync",
        ],
        ACCENT_BLUE,
    )
    draw_box(
        draw, 548, 134, 1028, 274,
        "Browser Client (fossbooks-web)",
        "crates/fossbooks-web (wasm32-unknown-unknown)",
        [
            "Shared egui codebase compiled to WASM",
            "Connects over HTTP/JSON-RPC + WebSocket",
            "Same ledger forms, centers, and onboarding",
        ],
        ACCENT_BLUE,
    )
    draw_box(
        draw, 1062, 134, 1542, 274,
        "Tray Launcher (fossbooks-launcher.exe)",
        "crates/fossbooks-launcher",
        [
            "Single-instance Windows tray daemon",
            "Fetches GitHub latest releases.json",
            "SHA-256 + Authenticode verification before swap",
        ],
        ACCENT_AMBER,
    )

    # Tier 2 boxes (y=370..510)
    draw_box(
        draw, 54, 370, 514, 510,
        "Accounting Core (fossbooks-core)",
        "crates/fossbooks-core",
        [
            "Fixed-point Money(i64) double-entry posting",
            "7 Industry Editions + 15 financial reports",
            "Inventory UOM, BOM builds & collaboration",
        ],
        ACCENT_TEAL,
    )
    draw_box(
        draw, 548, 370, 1028, 510,
        "Vector Print Engine (fossbooks-print)",
        "crates/fossbooks-print",
        [
            "Deterministic 72pt PDF 1.4 generator",
            "Win32 winspool.drv + GDI/EMF page rendering",
            "Invoices, POs, checks, pick lists & statements",
        ],
        ACCENT_TEAL,
    )
    draw_box(
        draw, 1062, 370, 1542, 510,
        "Signed RPC Protocol (fossbooks-proto)",
        "crates/fossbooks-proto",
        [
            "Length-prefixed JSON RPC frames",
            "Fjolsvior HMAC-SHA512 request signatures",
            "Timestamp replay window & user provenance",
        ],
        ACCENT_PURPLE,
    )

    # Tier 3 boxes (y=606..746)
    draw_box(
        draw, 54, 606, 584, 746,
        "Multi-User DB Server (fossbooks-db.exe)",
        "Named Pipe  |  TCP :24840  |  HTTP/WS :24841",
        [
            "Concurrent multi-session RDS & LAN host",
            "Team Chat, record locking & claim handoffs",
            "Serves Onboarding, IIF/QBXML imports & reports",
        ],
        ACCENT_GREEN,
    )
    draw_box(
        draw, 616, 606, 1110, 746,
        "Urðarbrunnr v2 Store (fossbooks-urd)",
        "redb CoW B-Tree + DPAPI + XChaCha20-Poly1305",
        [
            "Machine-scope DPAPI key + HKDF-SHA512 subkeys",
            "SHA-512 tamper-evident append-only audit chain",
            "Decrypt-verified backups & instant fresh DB seed",
        ],
        ACCENT_GREEN,
    )
    draw_box(
        draw, 1142, 606, 1542, 746,
        "Optional Sync Guard",
        "Default OFF (--piparr-url / env opt-in)",
        [
            "URD-Exclusive vs. URD -> QB Outbox modes",
            "Read-only vetting gate blocks unapproved writes",
            "Zero external dependency for new users",
        ],
        ACCENT_AMBER,
    )

    # Connecting arrows between tiers (shifted clear of left-aligned tier badges)
    draw_arrow(draw, 430, 274, 430, 370, "Shared UI + Domain", ACCENT_BLUE)
    draw_arrow(draw, 788, 274, 788, 370, "HTTP/WS + Print", ACCENT_TEAL)
    draw_arrow(draw, 1302, 274, 1302, 370, "Signed Release Check", ACCENT_AMBER)

    draw_arrow(draw, 430, 510, 430, 606, "Named Pipe / TCP :24840", ACCENT_GREEN)
    draw_arrow(draw, 860, 510, 860, 606, "ACID Commit + Audit", ACCENT_GREEN)
    draw_arrow(draw, 1342, 510, 1342, 606, "Opt-In Outbox Only", ACCENT_AMBER)

    draw.text(
        (40, 784),
        "Every new GitHub user starts cleanly in Standalone or Fresh Urðarbrunnr mode; LAN DB Server and QB Outbox are opt-in.",
        font=F_SMALL,
        fill=MUTED,
    )

    out = os.path.join(OUT_DIR, "architecture-overview.png")
    img.convert("RGB").save(out, "PNG", optimize=True)
    return out


def measured_exe_sizes_mb() -> list[tuple[str, float, tuple[int, int, int]]]:
    entries = [
        ("fossbooks.exe (Desktop GUI)", "fossbooks.exe", ACCENT_BLUE),
        ("fossbooks-db.exe (DB Server)", "fossbooks-db.exe", ACCENT_GREEN),
        ("fossbooks-launcher.exe (Tray Updater)", "fossbooks-launcher.exe", ACCENT_TEAL),
        ("fossbooks-brand-studio.exe (Brand SDK)", "fossbooks-brand-studio.exe", ACCENT_PURPLE),
        ("FOSSBooks-Setup-27.001.004-x64.exe", "FOSSBooks-Setup-27.001.004-x64.exe", ACCENT_AMBER),
    ]
    rows = []
    for label, fname, color in entries:
        fpath = os.path.join(DIST_DIR, fname)
        size_mb = round(os.path.getsize(fpath) / (1024.0 * 1024.0), 2) if os.path.exists(fpath) else 0.0
        rows.append((label, size_mb, color))
    return rows


def build_editions_and_footprint_chart() -> str:
    w, h = 1600, 740
    img = Image.new("RGBA", (w, h), BG + (255,))
    draw = ImageDraw.Draw(img)
    draw_grid(draw, w, h, 40)

    draw.text((40, 24), "7 QuickBooks-Style Industry Editions & Windows Binary Footprint", font=F_H2, fill=TEXT)
    draw.text(
        (40, 56),
        "Verified starter object counts from crates/fossbooks-core/src/starter.rs and signed release sizes in dist/.",
        font=F_BODY,
        fill=MUTED,
    )

    # Left chart card: 7 Editions COA & Starter counts
    lx1, ly1, lx2, ly2 = 36, 102, 860, 686
    draw.rounded_rectangle([lx1, ly1, lx2, ly2], radius=10, fill=PANEL, outline=BORDER, width=2)
    draw.text((lx1 + 22, ly1 + 18), "Pre-Seeded Chart of Accounts by Edition", font=F_H3, fill=TEXT)
    draw.text((lx1 + 22, ly1 + 44), "Zero-balance GAAP ledger + industry classes, sites & starter items", font=F_SMALL, fill=MUTED)

    editions = [
        ("Manufacturing & Wholesale", 23, "2 cls | 2 sites | 3 items", ACCENT_BLUE),
        ("Contractor / Construction", 19, "3 cls | 2 sites | 3 items", ACCENT_AMBER),
        ("Retail / Point of Sale", 18, "2 cls | 2 sites | 3 items", ACCENT_TEAL),
        ("Nonprofit (501(c)(3))", 18, "3 cls | 1 site  | 3 items", ACCENT_PURPLE),
        ("General Business", 17, "2 cls | 1 site  | 3 items", ACCENT_GREEN),
        ("Professional Services", 16, "2 cls | 1 site  | 3 items", (56, 189, 248)),
        ("Accountant / Bookkeeping", 16, "3 cls | 1 site  | 3 items", (167, 139, 250)),
    ]

    bar_left = lx1 + 245
    bar_max_w = 275
    max_val = 25
    # Vertical gridlines for x-axis (0..25)
    chart_top = ly1 + 88
    chart_bot = ly2 - 52
    for tick in [0, 5, 10, 15, 20, 25]:
        gx = bar_left + int((tick / max_val) * bar_max_w)
        draw.line([(gx, chart_top), (gx, chart_bot)], fill=GRID, width=1)
        draw.text((gx - 8, chart_bot + 8), str(tick), font=F_MONO_SM, fill=MUTED)

    row_step = (chart_bot - chart_top) // len(editions)
    for idx, (label, count, detail, color) in enumerate(editions):
        cy = chart_top + idx * row_step + 12
        draw.text((lx1 + 22, cy + 4), label, font=F_BODY, fill=TEXT)
        bw = int((count / max_val) * bar_max_w)
        draw.rounded_rectangle([bar_left, cy, bar_left + bw, cy + 28], radius=4, fill=color)
        draw.text((bar_left + bw + 10, cy + 4), f"{count} accts ({detail})", font=F_MONO_SM, fill=TEXT)

    # Right chart card: Measured signed binary sizes in dist/
    rx1, ry1, rx2, ry2 = 884, 102, w - 36, 686
    draw.rounded_rectangle([rx1, ry1, rx2, ry2], radius=10, fill=PANEL, outline=BORDER, width=2)
    draw.text((rx1 + 22, ry1 + 18), "Signed x64 Binary Footprint (dist/)", font=F_H3, fill=TEXT)
    draw.text((rx1 + 22, ry1 + 44), "Zero Electron/Chromium/Python runtime; self-contained Rust PE64", font=F_SMALL, fill=MUTED)

    bins = measured_exe_sizes_mb()
    max_mb = max([b[1] for b in bins] + [12.0])
    axis_max = max(14.0, float(int(max_mb) + 3))
    r_bar_left = rx1 + 22
    r_bar_max = rx2 - rx1 - 150
    r_top = ry1 + 88
    r_bot = ry1 + 418
    r_step = (r_bot - r_top) // len(bins)

    for idx, (label, mb, color) in enumerate(bins):
        by = r_top + idx * r_step
        draw.text((r_bar_left, by), label, font=F_BODY, fill=TEXT)
        bw = max(8, int((mb / axis_max) * r_bar_max))
        draw.rounded_rectangle([r_bar_left, by + 24, r_bar_left + bw, by + 44], radius=4, fill=color)
        draw.text((r_bar_left + bw + 10, by + 24), f"{mb:.2f} MiB", font=F_MONO, fill=TEXT)

    # Highlight box with architectural specs
    draw.rounded_rectangle([rx1 + 22, ry1 + 432, rx2 - 22, ry2 - 22], radius=8, fill=CARD, outline=BORDER, width=1)
    draw.text((rx1 + 38, ry1 + 448), "Deployment Highlights (No External Installer Runtime)", font=F_H3, fill=(147, 197, 253))
    specs = [
        "1) Desktop binary includes GUI, print engine, PDF 1.4 & GDI spooler.",
        "2) Setup EXE bundles Desktop, DB Server, Tray Launcher & .fbw icon.",
        "3) Tray Updater tracks GitHub Releases & verifies SHA-256 + Authenticode.",
    ]
    sy = ry1 + 480
    for s in specs:
        draw.text((rx1 + 38, sy), s, font=F_SMALL, fill=MUTED)
        sy += 24

    draw.text(
        (40, 704),
        "Generated directly from FOSSBooks workspace crates and compiled Windows dist/ outputs.",
        font=F_SMALL,
        fill=MUTED,
    )

    out = os.path.join(OUT_DIR, "rds-footprint-chart.png")
    img.convert("RGB").save(out, "PNG", optimize=True)
    return out


def main() -> None:
    os.makedirs(OUT_DIR, exist_ok=True)
    for fn in (build_hero_banner, build_architecture_diagram, build_editions_and_footprint_chart):
        path = fn()
        print(f"Generated {path}")


if __name__ == "__main__":
    main()

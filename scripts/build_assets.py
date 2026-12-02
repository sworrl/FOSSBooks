import os
from collections import deque
from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MASTERS = os.path.join(ROOT, "assets", "branding", "masters")
OUT = os.path.join(ROOT, "assets", "branding")
WEB_DIR = os.path.join(ROOT, "crates", "fossbooks-web")

ICO_SIZES = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]


def flood_bg_transparent(img: Image.Image, tolerance: int = 32) -> Image.Image:
    """Flood-fills background pixels reachable from all 4 corners to alpha=0."""
    rgba = img.convert("RGBA")
    w, h = rgba.size
    px = rgba.load()

    visited = bytearray(w * h)
    q = deque()
    corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]
    seeds = [px[x, y][:3] for x, y in corners]
    ref = (
        sum(c[0] for c in seeds) // 4,
        sum(c[1] for c in seeds) // 4,
        sum(c[2] for c in seeds) // 4,
    )

    for cx, cy in corners:
        visited[cy * w + cx] = 1
        q.append((cx, cy))

    while q:
        x, y = q.popleft()
        r, g, b, _ = px[x, y]
        dist = abs(r - ref[0]) + abs(g - ref[1]) + abs(b - ref[2])
        if dist <= tolerance * 3:
            px[x, y] = (r, g, b, 0)
            for nx, ny in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)):
                if 0 <= nx < w and 0 <= ny < h:
                    idx = ny * w + nx
                    if not visited[idx]:
                        visited[idx] = 1
                        q.append((nx, ny))
    return rgba


def trim_and_pad_square(rgba: Image.Image, pad_ratio: float = 0.04) -> Image.Image:
    bbox = rgba.getbbox()
    if not bbox:
        return rgba
    cropped = rgba.crop(bbox)
    cw, ch = cropped.size
    side = max(cw, ch)
    pad = int(side * pad_ratio)
    canvas_side = side + pad * 2
    out = Image.new("RGBA", (canvas_side, canvas_side), (0, 0, 0, 0))
    ox = (canvas_side - cw) // 2
    oy = (canvas_side - ch) // 2
    out.paste(cropped, (ox, oy), cropped)
    return out


def save_ico(img: Image.Image, path: str) -> None:
    base = img.resize((256, 256), Image.Resampling.LANCZOS)
    base.save(path, format="ICO", sizes=ICO_SIZES)


def make_setup_icon(app_img: Image.Image) -> Image.Image:
    base = app_img.resize((256, 256), Image.Resampling.LANCZOS).copy()
    draw = ImageDraw.Draw(base)
    # Crisp bright green circular install arrow badge in bottom-right corner
    cx, cy, r = 200, 200, 48
    draw.ellipse((cx - r - 4, cy - r - 4, cx + r + 4, cy + r + 4), fill=(255, 255, 255, 255))
    draw.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(78, 158, 25, 255))
    # Downward install arrow in white
    draw.rectangle((cx - 10, cy - 26, cx + 10, cy + 4), fill=(255, 255, 255, 255))
    draw.polygon([(cx - 24, cy + 2), (cx + 24, cy + 2), (cx, cy + 28)], fill=(255, 255, 255, 255))
    return base


def main() -> None:
    os.makedirs(OUT, exist_ok=True)
    os.makedirs(WEB_DIR, exist_ok=True)

    # 1. Primary app icon
    app_raw = Image.open(os.path.join(MASTERS, "fossbooks-icon-master.jpg"))
    app_clean = trim_and_pad_square(flood_bg_transparent(app_raw, tolerance=35), pad_ratio=0.03)
    save_ico(app_clean, os.path.join(OUT, "fossbooks.ico"))
    for sz in (64, 128, 256, 512):
        app_clean.resize((sz, sz), Image.Resampling.LANCZOS).save(
            os.path.join(OUT, f"fossbooks-logo-{sz}.png"), format="PNG"
        )

    # 2. Database server icon
    db_raw = Image.open(os.path.join(MASTERS, "fossbooks-db-icon-master.jpg"))
    db_clean = trim_and_pad_square(flood_bg_transparent(db_raw, tolerance=30), pad_ratio=0.03)
    save_ico(db_clean, os.path.join(OUT, "fossbooks-db.ico"))
    db_clean.resize((128, 128), Image.Resampling.LANCZOS).save(
        os.path.join(OUT, "fossbooks-db-128.png"), format="PNG"
    )

    # 3. Company file (.fbw) icon
    file_raw = Image.open(os.path.join(MASTERS, "fossbooks-file-icon-master.jpg"))
    file_clean = trim_and_pad_square(flood_bg_transparent(file_raw, tolerance=32), pad_ratio=0.04)
    save_ico(file_clean, os.path.join(OUT, "fossbooks-file.ico"))
    file_clean.resize((128, 128), Image.Resampling.LANCZOS).save(
        os.path.join(OUT, "fossbooks-file-128.png"), format="PNG"
    )

    # 4. Setup installer icon
    setup_img = make_setup_icon(app_clean)
    save_ico(setup_img, os.path.join(OUT, "fossbooks-setup.ico"))
    setup_img.resize((128, 128), Image.Resampling.LANCZOS).save(
        os.path.join(OUT, "fossbooks-setup-128.png"), format="PNG"
    )

    # 5. Installer sidebar banner (220x460 portrait)
    banner_raw = Image.open(os.path.join(MASTERS, "fossbooks-installer-banner.jpg")).convert("RGBA")
    bw, bh = banner_raw.size
    target_ratio = 220.0 / 460.0
    cur_ratio = bw / bh
    if cur_ratio > target_ratio:
        new_w = int(bh * target_ratio)
        left = (bw - new_w) // 2
        banner_crop = banner_raw.crop((left, 0, left + new_w, bh))
    else:
        new_h = int(bw / target_ratio)
        top = (bh - new_h) // 2
        banner_crop = banner_raw.crop((0, top, bw, top + new_h))
    banner_out = banner_crop.resize((220, 460), Image.Resampling.LANCZOS)
    banner_out.save(os.path.join(OUT, "installer-banner.png"), format="PNG")

    # 6. Web favicons
    app_clean.resize((32, 32), Image.Resampling.LANCZOS).save(
        os.path.join(WEB_DIR, "favicon-32.png"), format="PNG"
    )
    app_clean.resize((48, 48), Image.Resampling.LANCZOS).save(
        os.path.join(WEB_DIR, "favicon.ico"), format="ICO", sizes=[(16, 16), (32, 32), (48, 48)]
    )

    print("Generated all branding assets cleanly.")


if __name__ == "__main__":
    main()

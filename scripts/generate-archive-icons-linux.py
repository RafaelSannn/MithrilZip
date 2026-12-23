#!/usr/bin/env python3
"""Generate Linux hicolor app icons, archive format MIME icons, and shared-mime-info XML.

Mirrors scripts/New-ArchiveIcons.ps1 using assets/mithrilzip-rar.ico as the 256x256 template.
"""

from __future__ import annotations

import io
import os
import shutil
import struct
import subprocess
import sys
from pathlib import Path
from xml.sax.saxutils import escape

from PIL import Image, ImageDraw, ImageFont

# Mirrors FORMAT_SPECS in src/associations.rs and scripts/Menu-Explorer.ps1.
# Each entry: (icon_slug, badge_label, mime_types, extra_globs_and_comment)
FORMATS: list[tuple[str, str, list[str], tuple[str, list[str]] | None]] = [
    ("rar", "RAR", ["application/vnd.rar", "application/x-rar"], None),
    ("zip", "ZIP", ["application/zip"], None),
    ("7z", "7Z", ["application/x-7z-compressed"], None),
    ("tar", "TAR", ["application/x-tar"], None),
    ("gz", "GZ", ["application/gzip"], None),
    ("tgz", "TGZ", ["application/x-compressed-tar"], None),
    (
        "bz2",
        "BZ2",
        [
            "application/x-bzip2",
            "application/x-bzip",
            "application/x-bzip-compressed-tar",
            "application/x-bzip2-compressed-tar",
        ],
        None,
    ),
    ("xz", "XZ", ["application/x-xz", "application/x-xz-compressed-tar"], None),
    ("zst", "ZST", ["application/zstd", "application/x-zstd-compressed-tar"], None),
    ("zipx", "ZIPX", ["application/x-zipx"], ("Extended ZIP archive", ["*.zipx"])),
    ("cab", "CAB", ["application/vnd.ms-cab-compressed"], None),
    ("iso", "ISO", ["application/x-iso9660-image"], None),
    ("wim", "WIM", ["application/x-ms-wim"], ("Windows Imaging Format", ["*.wim"])),
    ("esd", "ESD", ["application/x-ms-esd"], ("Windows Electronic Software Download", ["*.esd"])),
    ("lzh", "LZH", ["application/x-lzh-compressed"], None),
    ("arj", "ARJ", ["application/x-arj"], None),
    ("rpm", "RPM", ["application/x-rpm"], None),
    ("deb", "DEB", ["application/vnd.debian.binary-package"], None),
    ("dmg", "DMG", ["application/x-apple-diskimage"], None),
    ("vhd", "VHD", ["application/x-vhd-disk"], ("Virtual Hard Disk image", ["*.vhd"])),
    ("vhdx", "VHDX", ["application/x-vhdx-disk"], ("Virtual Hard Disk v2 image", ["*.vhdx"])),
    ("vmdk", "VMDK", ["application/x-vmdk-disk"], ("VMware Virtual Disk image", ["*.vmdk"])),
    ("squashfs", "SQFS", ["application/vnd.squashfs"], None),
    ("split", "001", ["application/x-archive-split"], ("Split archive volume", ["*.001"])),
]

BADGE_BOX = (32, 149, 224, 222)  # (x0, y0, x1, y1) matching New-ArchiveIcons.ps1 (32, 149, 192, 73)
BADGE_BG = (14, 36, 29, 255)
BADGE_FG = (218, 250, 235, 255)


def extract_ico_256_frame(ico_path: Path) -> Image.Image:
    data = ico_path.read_bytes()
    if len(data) < 6:
        raise RuntimeError(f"Invalid ICO file: {ico_path}")
    _, kind, count = struct.unpack_from("<HHH", data, 0)
    if kind != 1 or count == 0:
        raise RuntimeError(f"Unsupported ICO header in {ico_path}")
    for i in range(count):
        offset = 6 + i * 16
        width, height, _, _, _, _, size, img_offset = struct.unpack_from("<BBBBHHII", data, offset)
        if width == 0 and height == 0:
            return Image.open(io.BytesIO(data[img_offset : img_offset + size])).convert("RGBA")
    raise RuntimeError(f"No 256x256 PNG frame found in {ico_path}")


def find_bold_font() -> str:
    candidates = [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/noto/NotoSans-Bold.ttf",
    ]
    for path in candidates:
        if os.path.isfile(path):
            return path
    if shutil.which("fc-match"):
        out = subprocess.check_output(
            ["fc-match", "-f", "%{file}\n", "DejaVu Sans:bold"], text=True
        ).strip()
        if out and os.path.isfile(out):
            return out
        out = subprocess.check_output(
            ["fc-match", "-f", "%{file}\n", "sans-serif:bold"], text=True
        ).strip()
        if out and os.path.isfile(out):
            return out
    raise RuntimeError("Could not locate a bold sans-serif TrueType font (install fonts-dejavu-core).")


def render_badge_icon(template: Image.Image, label: str, font_path: str) -> Image.Image:
    img = template.copy()
    draw = ImageDraw.Draw(img)
    draw.rectangle(BADGE_BOX, fill=BADGE_BG)
    x0, y0, x1, y1 = BADGE_BOX
    max_w = (x1 - x0) - 16
    max_h = (y1 - y0) - 10

    font_size = 56
    font = ImageFont.truetype(font_path, font_size)
    while font_size > 24:
        bbox = draw.textbbox((0, 0), label, font=font)
        if (bbox[2] - bbox[0]) <= max_w and (bbox[3] - bbox[1]) <= max_h:
            break
        font_size -= 2
        font = ImageFont.truetype(font_path, font_size)

    cx = (x0 + x1) / 2
    cy = (y0 + y1) / 2
    draw.text((cx, cy), label, font=font, fill=BADGE_FG, anchor="mm")
    return img


def render_action_icon(app_icon: Image.Image, kind: str) -> Image.Image:
    """Render a 256x256 MithrilZip cube with a crisp, high-contrast corner action badge."""
    base = app_icon.resize((256, 256), LANCZOS) if app_icon.size != (256, 256) else app_icon.copy()
    overlay = Image.new("RGBA", (256, 256), (0, 0, 0, 0))
    draw = ImageDraw.Draw(overlay)

    # Bottom-right circular badge with dark outer halo so it stays crisp down to 16x16px.
    fills = {
        "extract": (20, 154, 114, 255),
        "folder": (27, 126, 168, 255),
        "test": (31, 157, 85, 255),
        "hash": (59, 104, 168, 255),
        "compress": (14, 138, 106, 255),
    }
    fill = fills[kind]
    halo = (7, 22, 17, 245)
    fg = (244, 255, 250, 255)

    draw.ellipse((116, 116, 252, 252), fill=halo)
    draw.ellipse((126, 126, 242, 242), fill=fill)

    if kind == "extract":
        # Upward extraction arrow + base tray
        draw.polygon([(184, 142), (154, 174), (173, 174), (173, 206), (195, 206), (195, 174), (214, 174)], fill=fg)
        draw.rounded_rectangle((152, 212, 216, 226), radius=5, fill=fg)
    elif kind == "folder":
        # Clean folder silhouette
        draw.rounded_rectangle((148, 154, 184, 174), radius=6, fill=fg)
        draw.rounded_rectangle((148, 164, 220, 216), radius=8, fill=fg)
    elif kind == "test":
        # Bold checkmark
        draw.line([(152, 186), (175, 210), (218, 158)], fill=fg, width=18, joint="curve")
    elif kind == "hash":
        # Bold '#' hash symbol
        draw.rounded_rectangle((164, 148, 178, 220), radius=4, fill=fg)
        draw.rounded_rectangle((190, 148, 204, 220), radius=4, fill=fg)
        draw.rounded_rectangle((148, 166, 220, 180), radius=4, fill=fg)
        draw.rounded_rectangle((148, 190, 220, 204), radius=4, fill=fg)
    elif kind == "compress":
        # Bold '+' symbol
        draw.rounded_rectangle((174, 146, 194, 222), radius=6, fill=fg)
        draw.rounded_rectangle((146, 174, 222, 194), radius=6, fill=fg)

    return Image.alpha_composite(base, overlay)


LANCZOS = getattr(Image, "Resampling", Image).LANCZOS


def save_sized(img: Image.Image, base_dir: Path, sizes: tuple[int, ...], filename: str) -> None:
    for size in sizes:
        target_dir = base_dir / f"{size}x{size}"
        target_dir.mkdir(parents=True, exist_ok=True)
        out = img if img.size == (size, size) else img.resize((size, size), LANCZOS)
        out.save(target_dir / filename, format="PNG", optimize=True)


def write_mime_xml(out_path: Path) -> None:
    lines = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">',
    ]
    for slug, _label, mimes, extra in FORMATS:
        icon_name = f"mithrilzip-{slug}"
        for mime in mimes:
            lines.append(f'  <mime-type type="{escape(mime)}">')
            if extra is not None:
                comment, globs = extra
                lines.append(f"    <comment>{escape(comment)}</comment>")
                for glob in globs:
                    lines.append(f'    <glob pattern="{escape(glob)}"/>')
            lines.append(f'    <icon name="{escape(icon_name)}"/>')
            lines.append("  </mime-type>")
    lines.append("</mime-info>")
    out_path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    if len(sys.argv) != 3:
        print(f"Usage: {sys.argv[0]} <assets_dir> <out_dir>", file=sys.stderr)
        return 2

    assets_dir = Path(sys.argv[1])
    out_dir = Path(sys.argv[2])
    app_icon = Image.open(assets_dir / "mithrilzip.png").convert("RGBA")
    rar_template = extract_ico_256_frame(assets_dir / "mithrilzip-rar.ico")
    font_path = find_bold_font()

    save_sized(app_icon, out_dir / "apps", (48, 128, 256), "mithrilzip.png")
    action_kinds = ("extract", "folder", "test", "hash", "compress")
    for kind in action_kinds:
        action_img = render_action_icon(app_icon, kind)
        save_sized(action_img, out_dir / "apps", (48, 128, 256), f"mithrilzip-action-{kind}.png")

    mime_dir = out_dir / "mimetypes"
    for slug, label, _mimes, _extra in FORMATS:
        icon_img = rar_template if slug == "rar" else render_badge_icon(rar_template, label, font_path)
        save_sized(icon_img, mime_dir, (48, 256), f"mithrilzip-{slug}.png")

    write_mime_xml(out_dir / "mithrilzip-mime.xml")
    print(f"Generated app icons and {len(FORMATS)} archive format icons in {out_dir}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

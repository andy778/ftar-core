"""Generate the release icons from the application icon (#213).

    python3 tools/icons/make_icons.py

Reads apps/ftar-gui/assets/icon.png and writes packaging/icons/ftar.ico (Windows, 16 to 256
pixels), ftar.icns (macOS, 16 to 512) and ftar.png (Linux, 256). Needs Pillow. Sizes above the
source's are scaled up; a larger source gives sharper icons. Commit the outputs.
"""

import io
import struct
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "apps/ftar-gui/assets/icon.png"
OUT = ROOT / "packaging/icons"

ICO_SIZES = [16, 24, 32, 48, 64, 128, 256]
# icns element types holding a PNG of each size (Apple's "icp4" to "ic09").
ICNS_TYPES = [(b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128), (b"ic08", 256)]
ICNS_TYPES += [(b"ic09", 512)]


def scaled(img: Image.Image, size: int) -> Image.Image:
    return img.resize((size, size), Image.Resampling.LANCZOS)


def png(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def icns(img: Image.Image) -> bytes:
    """An icns file: the magic and total length, then (type, length, PNG) per size."""
    body = b""
    for kind, size in ICNS_TYPES:
        data = png(scaled(img, size))
        body += kind + struct.pack(">I", 8 + len(data)) + data
    return b"icns" + struct.pack(">I", 8 + len(body)) + body


def main() -> None:
    img = Image.open(SOURCE).convert("RGBA")
    OUT.mkdir(parents=True, exist_ok=True)
    big = scaled(img, 256)
    big.save(OUT / "ftar.ico", sizes=[(s, s) for s in ICO_SIZES])
    (OUT / "ftar.icns").write_bytes(icns(img))
    big.save(OUT / "ftar.png", optimize=True)
    for name in ("ftar.ico", "ftar.icns", "ftar.png"):
        print(name, (OUT / name).stat().st_size, "bytes")


if __name__ == "__main__":
    main()

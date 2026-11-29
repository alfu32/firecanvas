"""Store artwork from the application icon: python3 -I msstore_artwork.py (needs inkscape)."""
import re
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ICON = HERE.parent / "icon" / "firecanvas.svg"
OUT = HERE / "msstore" / "logos"


def render(svg: Path, png: Path, width: int, height: int) -> None:
    subprocess.run(["inkscape", str(svg), "-o", str(png), "-w", str(width), "-h", str(height)], check=True, capture_output=True)


def compose(name: str, width: int, height: int, icon: tuple[float, float, float], title: bool = False) -> None:
    """The icon at (x, y, size) over the application's dark background."""
    x, y, size = icon
    with tempfile.TemporaryDirectory() as work:
        art = Path(work) / "icon.png"
        render(ICON, art, 1024, 1024)
        grid = "".join(f'<path d="M{i} 0V{height}" />' for i in range(0, width + 1, 80))
        grid += "".join(f'<path d="M0 {j}H{width}" />' for j in range(0, height + 1, 80))
        text = ""
        if title:
            text = (
                f'<text x="{width / 2}" y="{y + size + height * 0.11}" font-family="DejaVu Sans" font-weight="bold" '
                f'font-size="{width * 0.12}" fill="#ffffff" text-anchor="middle">FireCanvas</text>'
            )
        svg = Path(work) / "art.svg"
        svg.write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}">'
            '<defs><linearGradient id="night" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2a3042"/>'
            '<stop offset="1" stop-color="#10121a"/></linearGradient></defs>'
            f'<rect width="{width}" height="{height}" fill="url(#night)"/>'
            f'<g stroke="#ffffff" stroke-opacity="0.05" stroke-width="2" fill="none">{grid}</g>'
            f'<image xlink:href="{art.as_uri()}" x="{x}" y="{y}" width="{size}" height="{size}"/>{text}</svg>'
        )
        render(svg, OUT / name, width, height)


OUT.mkdir(parents=True, exist_ok=True)
render(ICON, OUT / "app-tile-300.png", 300, 300)
compose("box-art-1080.png", 1080, 1080, (90, 90, 900))
compose("poster-720x1080.png", 720, 1080, (60, 190, 600), title=True)
# the hero art carries no title (Store rule)
compose("hero-1920x1080.png", 1920, 1080, (560, 140, 800))

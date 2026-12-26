"""Render approved sponsor logos into README and both static pages, without remote images."""
import html
import json
from pathlib import Path
import re
from urllib.parse import urlsplit

root = Path(__file__).resolve().parents[1]
entries = json.loads((root / "sponsors.json").read_text(encoding="utf-8"))
logos = []
for item in entries:
    name, file, url = item["name"], item["logo"], item["url"]
    link = urlsplit(url)
    if (item.get("approved") is not True or not name.strip()
            or link.scheme != "https" or not link.hostname or link.username
            or not re.fullmatch(r"[a-z0-9-]+\.png", file)):
        raise ValueError("Check consent, name, HTTPS homepage and local PNG")
    image = root / "site/images" / file
    if image.is_symlink() or not image.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError("Expected local PNG")
    logos.append((html.escape(name), file, html.escape(url)))

for page, heading, prefix in [
    ("README.md", "Sponsors", "site/"),
    ("site/index.html", "Entreprises partenaires", ""),
    ("site/en.html", "Company sponsors", ""),
]:
    path = root / page
    before, start, rest = path.read_text(encoding="utf-8").partition("<!-- sponsors -->")
    _, end, after = rest.partition("<!-- /sponsors -->")
    if not start or not end:
        raise ValueError(page)
    lines = [f"<h2>{heading}</h2>"] if logos else []
    for name, file, url in logos:
        lines.append(f'<a href="{url}" rel="sponsored"><img src="{prefix}images/{file}" width="144" alt="{name}"></a>')
    path.write_text("\n".join([before + start, *lines, end + after]), encoding="utf-8")

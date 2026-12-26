"""Update download links only after checking the public release against the tested EXE."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import urllib.request

root = Path(__file__).resolve().parents[1]
repo = "OmniboxCreator/iamapi-desktop"
base = f"https://github.com/{repo}/releases"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("tested_exe", type=Path, help="Local copy of the exact Windows binary tested")
args = parser.parse_args()
version = subprocess.check_output(
    [sys.executable, "scripts/version.py"], cwd=root, encoding="utf-8"
).strip()
tag = "v" + version
name = f"IamApi-{version}-windows-x64.exe"
url = f"{base}/download/{tag}/{name}"
with urllib.request.urlopen(f"https://api.github.com/repos/{repo}/releases/tags/{tag}", timeout=30) as response:
    release = json.load(response)
if release["draft"] or release["tag_name"] != tag:
    parser.error("Publish the matching release first")
assets = {asset["name"]: asset for asset in release["assets"]}
with args.tested_exe.open("rb") as file:
    local = hashlib.file_digest(file, "sha256").hexdigest()
if assets[name]["digest"] != "sha256:" + local:
    parser.error("GitHub asset differs from the tested file")
with urllib.request.urlopen(f"{base}/download/{tag}/SHA256SUMS.txt", timeout=30) as response:
    if response.read(4096).decode().split() != [local, name]:
        parser.error("Checksum file does not match the tested file")
with urllib.request.urlopen(url, timeout=120) as response:
    if hashlib.file_digest(response, "sha256").hexdigest() != local:
        parser.error("Public download differs from the tested file")

updates = {}
for path in [root / "README.md", root / "site/index.html", root / "site/en.html"]:
    text = path.read_text(encoding="utf-8")
    old = re.findall(re.escape(base) + r"/download/v(\d+\.\d+\.\d+)/IamApi-\1-windows-x64\.exe", text)
    if len(old) != (2 if path.name == "README.md" else 1) or len(set(old)) != 1:
        parser.error(f"Review download links in {path}")
    before = old[0]
    if tuple(map(int, before.split("."))) > tuple(map(int, version.split("."))):
        parser.error("Refusing to downgrade the published links")
    text = text.replace(f"{base}/download/v{before}/IamApi-{before}-windows-x64.exe", url)
    text = text.replace(f"{base}/tag/v{before}", f"{base}/tag/{tag}")
    text = text.replace(f"v{before} (.exe)", f"{tag} (.exe)").replace(f"<aside>v{before} ·", f"<aside>{tag} ·")
    updates[path] = text
for path, text in updates.items():
    if path.read_text(encoding="utf-8") != text:
        path.write_text(text, encoding="utf-8")
print("Verified", tag, local)

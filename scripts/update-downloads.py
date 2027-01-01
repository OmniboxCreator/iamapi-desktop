"""Update download links only after checking the public release against the tested EXE."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import urllib.request
from checksums import release_files
from manifests import manifests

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
names = release_files(version)
if args.tested_exe.name != name:
    parser.error(f"Expected {name} alongside the other tested files: {', '.join(names[1:])}")
with urllib.request.urlopen(f"{base}/download/{tag}/SHA256SUMS.txt", timeout=30) as response:
    raw = response.read(4096)
    if assets["SHA256SUMS.txt"]["digest"] != "sha256:" + hashlib.sha256(raw).hexdigest():
        parser.error("GitHub checksum file digest mismatch")
    lines = [line.split() for line in raw.decode().splitlines()]
    if b"\r" in raw or len(lines) != len(names) or any(len(row) != 2 for row in lines):
        parser.error("Unexpected checksum format")
    sums = {file: sha for sha, file in lines}
for file in names:
    with args.tested_exe.with_name(file).open("rb") as binary:
        local = hashlib.file_digest(binary, "sha256").hexdigest()
    if assets[file]["digest"] != "sha256:" + local or sums.get(file) != local:
        parser.error(f"GitHub asset or checksum differs from the tested {file}")
    with urllib.request.urlopen(f"{base}/download/{tag}/{file}", timeout=180) as response:
        if hashlib.file_digest(response, "sha256").hexdigest() != local:
            parser.error(f"Public download differs from the tested {file}")

updates = {root / "site/version.txt": version + "\n"}
for path, content in manifests(version, url, sums[name]).items():
    updates[root / path] = content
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
    for ext in ["deb", "tar.gz"]:
        current_linux = f"{base}/download/{tag}/IamApi-{version}-linux-x64.{ext}"
        previous = f"{base}/download/v{before}/IamApi-{before}-linux-x64.{ext}"
        if text.count(current_linux) == len(old):
            continue
        if text.count(previous) != len(old):
            parser.error(f"Review Linux {ext} links in {path}")
        text = text.replace(previous, current_linux)
    updates[path] = text
for path, text in updates.items():
    path.parent.mkdir(exist_ok=True)
    if not path.exists() or path.read_text(encoding="utf-8") != text:
        path.write_text(text, encoding="utf-8")
print("Verified", tag, *names)

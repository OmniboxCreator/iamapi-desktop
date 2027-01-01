"""Check release versions or prepare the next X.Y.Z across Cargo, npm and Tauri."""
import argparse
import sys
import re
from pathlib import Path

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--set", dest="new")
parser.add_argument("--tag")
parser.add_argument("--dry-run", action="store_true")
args = parser.parse_args()
number = r"(?:0|[1-9][0-9]*)"
semver = rf"{number}\.{number}\.{number}"
if args.new and not re.fullmatch(semver, args.new):
    parser.error("Expected X.Y.Z")

versions = set()
updates = {}
for name, pattern, count in [
    ("Cargo.toml", '^version = "', 1),
    ("app/src-tauri/Cargo.toml", '^version = "', 1),
    ("Cargo.lock", '^name = "iamapi-(?:cli|core)"\nversion = "', 2),
    ("app/src-tauri/Cargo.lock", '^name = "iamapi-(?:app|core)"\nversion = "', 2),
    ("app/package.json", '^  "version": "', 1),
    ("app/package-lock.json", '^  "version": "|^      "name": "iamapi-app",\n      "version": "', 2),
    ("app/src-tauri/tauri.conf.json", '^  "version": "', 1),
    ("Dockerfile", '^ARG VERSION="', 1),
    ("docs/guide/examples/ci/github.yml", '"OmniboxCreator/iamapi-desktop@v', 1),
    ("docs/guide/examples/ci/gitlab.yml", '^    VERSION: "', 1),
    ("docs/guide/examples/ci/Jenkinsfile", '^    VERSION = "', 1),
    ("docs/guide/examples/ci/azure-pipelines.yml", '^  VERSION: "', 1),
]:
    path = root / name
    data = path.read_text(encoding="utf-8")

    def replace(match):
        prefix, version = match.groups()
        versions.add(version)
        return prefix + (args.new or version)

    updated, found = re.subn(f'({pattern})({semver})(?=")', replace, data, flags=re.M)
    if found != count:
        parser.error(f"Unexpected version fields in {name}")
    updates[path] = updated

if len(versions) != 1:
    parser.error(f"Inconsistent versions: {sorted(versions)}")
current = versions.pop()
if args.tag and args.tag != "v" + current:
    parser.error(f"Expected tag v{current}")
if args.new:
    if tuple(map(int, args.new.split("."))) <= tuple(map(int, current.split("."))):
        parser.error("Version must increase")
    if args.dry_run:
        print(args.new)
        sys.exit(0)
    for path, data in updates.items():
        path.write_text(data, encoding="utf-8", newline="\n")
print(args.new or current)

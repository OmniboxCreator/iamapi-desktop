"""Draft the changelog and bump a public checkout without committing or pushing."""
import argparse
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]


def git(*args):
    return subprocess.check_output(["git", *args], cwd=root, encoding="utf-8").strip()


def version(*args):
    return subprocess.check_output(
        [sys.executable, "scripts/version.py", *args], cwd=root, encoding="utf-8"
    ).strip()


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("next_version")
parser.add_argument("--preview", action="store_true", help="print changes without writing files")
args = parser.parse_args()
if git("status", "--porcelain"):
    parser.error("Use a clean public checkout")
previous = "v" + version()
if git("describe", "--tags", "--match", "v[0-9]*", "--abbrev=0") != previous:
    parser.error("Fetch tags and check the current version")
tag = "v" + args.next_version
if git("tag", "--list", tag):
    parser.error("Tag already exists")
log = git("log", "--first-parent", "--format=- %s (%h)", previous + "..HEAD")
if not log:
    parser.error("No commits since the last version")
path = root / "CHANGELOG.md"
text = path.read_text(encoding="utf-8")
heading = "# Changelog\n\n"
if not text.startswith(heading):
    parser.error("Unexpected changelog heading")
section = f"## {args.next_version} · Windows & Linux preview\n\n{log}\n\n"
version("--set", args.next_version, *(["--dry-run"] if args.preview else []))
print(section)
if not args.preview:
    path.write_text(heading + section + text[len(heading):], encoding="utf-8", newline="\n")
    version("--tag", tag)
    print("Review the changelog, remove maintenance noise and document migration steps.")
    print("Update docs/guide in both languages, then docs/guide/version. scripts/docs.py fails until then.")

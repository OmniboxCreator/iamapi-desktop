"""SHA-256 of the files of a release.

Write FILE.sha256 beside each file of this release found in the folder. With --join, once the folder
holds them all, compare each one with its checksum and write SHA256SUMS.txt: LF line endings and two
spaces, as sha256sum --check expects.
"""
import argparse
import hashlib
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]


def release_files(version):
    """Every file of a release, the Windows application first."""
    return [
        f"IamApi-{version}-windows-x64.exe",
        f"IamApi-{version}-linux-x64.deb",
        f"IamApi-{version}-linux-x64.tar.gz",
        f"iamapi-cli-{version}-windows-x64.zip",
        f"iamapi-cli-{version}-linux-x64.tar.gz",
    ]


def line(path):
    with path.open("rb") as file:
        return f"{hashlib.file_digest(file, 'sha256').hexdigest()}  {path.name}\n"


def write(path, text):
    path.write_text(text, encoding="ascii", newline="\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--join", action="store_true")
    args = parser.parse_args()
    version = subprocess.check_output([sys.executable, root / "scripts/version.py"], encoding="utf-8").strip()
    files = [args.folder / name for name in release_files(version)]
    if not args.join:
        files = [path for path in files if path.is_file()]
        if not files:
            parser.error(f"No file of {version} in {args.folder}")
        for path in files:
            write(Path(f"{path}.sha256"), line(path))
        return
    sums = [Path(f"{path}.sha256") for path in files]
    missing = [path.name for path in files + sums if not path.is_file()]
    if missing:
        parser.error(f"Missing: {', '.join(missing)}")
    for path, known in zip(files, sums):
        if known.read_bytes() != line(path).encode():
            parser.error(f"{path.name} is not the file that was built")
    write(args.folder / "SHA256SUMS.txt", "".join(map(line, files)))


if __name__ == "__main__":
    main()

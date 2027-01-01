"""Build the iamapi command for this system, check that it runs on others, and pack it as iamapi-cli.

Linux builds inside an old image, which needs Docker, so that the command runs with glibc 2.28 and
later. Windows needs the same tools as the application. Both need the Rust toolchain of the project.
With --binary, an executable already built is checked and packed.
"""
import argparse
import os
import re
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

root = Path(__file__).resolve().parents[1]
GLIBC = (2, 28)
IMAGE = "quay.io/pypa/manylinux_2_28_x86_64@sha256:25f75f7332e4b98ba5076ee23a4214d7e4234a558dd926fc547dac0b6f7400be"  # 2026.12.31-1
CARGO = ["build", "--locked", "--release", "-p", "iamapi-cli"]


def build_linux():
    toolchain = subprocess.check_output(["rustc", "--print", "sysroot"], cwd=root, encoding="utf-8").strip()
    # Everything is mounted under neutral paths: none of this computer ends up in the executable.
    subprocess.run(
        ["docker", "run", "--rm", "--user", f"{os.getuid()}:{os.getgid()}", "--workdir", "/src"]
        + ["--volume", f"{root}:/src", "--volume", f"{toolchain}:/rust:ro", "--env", "RUSTC=/rust/bin/rustc"]
        + ["--env", "CARGO_HOME=/src/target/cli/cargo", "--env", "CARGO_TARGET_DIR=/src/target/cli"]
        + [IMAGE, "/rust/bin/cargo", *CARGO],
        check=True,
    )
    return root / "target/cli/release/iamapi"


def build_windows():
    flags = ["-Ctarget-feature=+crt-static", f"--remap-path-prefix={Path.home()}=/rust", f"--remap-path-prefix={root}=/src"]
    target = root / "target/cli"
    # Encoded, a path may hold spaces.
    settings = {"CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags), "CARGO_TARGET_DIR": str(target)}
    subprocess.run(["cargo", *CARGO], cwd=root, check=True, env=os.environ | settings)
    return target / "release/iamapi.exe"


def check(data):
    """Names of libraries and symbol versions are plain text in an executable: no need to parse it."""
    if data.startswith(b"\x7fELF"):
        versions = {tuple(map(int, found)) for found in re.findall(rb"GLIBC_(\d+)\.(\d+)", data)}
        if not versions or max(versions) > GLIBC:
            sys.exit(f"Needs glibc {max(versions, default='?')}, expected {GLIBC} at most")
    elif data.startswith(b"MZ"):
        found = re.search(rb"(?i)(?:vcruntime|msvcp|api-ms-win-crt)[\w.-]*", data)
        if found:
            sys.exit(f"Needs {found[0].decode()}: build it with +crt-static")
    else:
        sys.exit("Neither a Linux nor a Windows executable")
    # The account of a GitHub runner says nothing about anyone. Windows also writes it RUNNER~1.
    found = re.search(rb"(?:/home|\\Users)[/\\](?!(?i:runner))[^/\\\0]+[/\\]", data)
    if found:
        sys.exit(f"Local path in the executable: {found[0]!r}. Build outside your home folder, CARGO_HOME included")


def pack(binary, output):
    version = subprocess.check_output([sys.executable, root / "scripts/version.py"], encoding="utf-8").strip()
    data = binary.read_bytes()
    check(data)
    output.mkdir(parents=True, exist_ok=True)
    if data.startswith(b"MZ"):
        archive = output / f"iamapi-cli-{version}-windows-x64.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as made:
            made.write(binary, "iamapi-cli.exe")
            made.write(root / "LICENSE", "LICENSE")
        return archive

    def owned_by_root(entry, mode):
        entry.uid = entry.gid = 0
        entry.uname = entry.gname = "root"
        entry.mode = mode
        return entry

    archive = output / f"iamapi-cli-{version}-linux-x64.tar.gz"
    with tarfile.open(archive, "w:gz") as made:
        made.add(binary, "iamapi-cli", filter=lambda entry: owned_by_root(entry, 0o755))
        made.add(root / "LICENSE", "LICENSE", filter=lambda entry: owned_by_root(entry, 0o644))
    return archive


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, nargs="?", default=root / "release")
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    built = args.binary or (build_windows() if sys.platform == "win32" else build_linux())
    print(pack(built, args.output))

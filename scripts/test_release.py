"""What package-cli.py and checksums.py must accept and refuse, on made-up files."""
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

from checksums import release_files

root = Path(__file__).resolve().parents[1]
ELF, PE = b"\x7fELF\0GLIBC_2.2.5\0", b"MZ\0KERNEL32.dll\0"


def run(script, *args):
    done = subprocess.run([sys.executable, root / "scripts" / script, *args], capture_output=True, encoding="utf-8")
    return done.returncode == 0, done.stdout + done.stderr


class Release(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.version = run("version.py")[1].strip()

    def pack(self, data):
        (self.folder / "built").write_bytes(data)
        return run("package-cli.py", "--binary", self.folder / "built", self.folder)

    def test_an_executable_that_runs_elsewhere_is_packed(self):
        for data in (ELF + b"GLIBC_2.28\0", PE + b"\\Users/RUNNER~1/Temp\0", PE):
            self.assertTrue(self.pack(data)[0])
        with tarfile.open(self.folder / f"iamapi-cli-{self.version}-linux-x64.tar.gz") as made:
            self.assertEqual([(one.name, one.mode, one.uid) for one in made], [("iamapi-cli", 0o755, 0), ("LICENSE", 0o644, 0)])
        with zipfile.ZipFile(self.folder / f"iamapi-cli-{self.version}-windows-x64.zip") as made:
            self.assertEqual(made.namelist(), ["iamapi-cli.exe", "LICENSE"])

    def test_any_other_executable_is_refused(self):
        for data, why in [
            (ELF + b"GLIBC_2.29\0", "glibc"),
            (PE + b"VCRUNTIME140.dll\0", "VCRUNTIME140.dll"),
            (PE + b"api-ms-win-crt-heap-l1-1-0.dll\0", "api-ms-win-crt"),
            (PE + b"/home/moi/.cargo/x.c\0", "Local path"),
            (PE + b"\\Users/moi/.cargo/x.c\0", "Local path"),
            (b"#!/bin/sh\n", "Neither"),
        ]:
            done, said = self.pack(data)
            self.assertFalse(done, why)
            self.assertIn(why, said)

    def test_every_file_of_the_release_is_joined_or_none(self):
        files = [self.folder / name for name in release_files(self.version)]
        for path in files:
            path.write_text(path.name)
        self.assertTrue(run("checksums.py", self.folder)[0])
        self.assertTrue(run("checksums.py", "--join", self.folder)[0])
        sums = (self.folder / "SHA256SUMS.txt").read_bytes()
        self.assertEqual([line[64:] for line in sums.decode().split("\n")], [f"  {path.name}" for path in files] + [""])
        files[3].write_text("changed")
        self.assertIn("is not the file that was built", run("checksums.py", "--join", self.folder)[1])
        files[3].unlink()
        self.assertIn(f"Missing: {files[3].name}", run("checksums.py", "--join", self.folder)[1])


if __name__ == "__main__":
    unittest.main()

# Releasing IamApi for Windows and Linux x64

The desktop app, core and CLI share one X.Y.Z version. Increment patch for fixes, minor for features or breaking changes during 0.x, and reserve 1.0 for the first stable contract. Document breaking changes and migrations in [CHANGELOG.md](../CHANGELOG.md). GitHub marks preview builds as prereleases.

## Prepare

From a clean checkout of the public repository, run the following with Python 3.11+ and the intended next version.

```sh
git fetch origin --tags
python3 scripts/prepare-release.py 0.3.1 --preview
python3 scripts/prepare-release.py 0.3.1
python3 scripts/version.py --tag v0.3.1
git diff
```

The first command after fetching previews the public commit list. The next one updates the manifests, locks and changelog locally. Replace technical commit subjects with user-facing notes, review the roadmap and commit all version changes. Push main. Use **Desktop release** on main for a dry run, or test both local release builds. After verification, create an annotated tag on that commit.

```sh
git tag -a v0.3.1 -m "IamApi 0.3.1"
git push origin v0.3.1
```

The tag triggers the same checks and a separate job that creates a draft with a Windows EXE, Ubuntu DEB, Linux tar.gz and a combined SHA256SUMS.txt. Only the draft job can write releases. A manual run on a branch produces a workflow artifact only. Never move a published tag or replace a published binary. Ship a new patch instead.

## Local Windows build

Use Windows x64, MSVC Build Tools with Desktop development with C++, Windows SDK, WebView2, Rust 1.99.0 MSVC, Node 24 and Python 3.11+. Start with a clean tagged checkout. Leave IAMAPI_DEMO, IAMAPI_MESURE and IAMAPI_ESSAI unset. In PowerShell, stop if any command fails.

```powershell
$version = python scripts/version.py
cd app
npm ci
npm run check
npm test
npm run build
cd src-tauri
cargo build --locked --release --features tauri/custom-protocol
$file = "IamApi-$version-windows-x64.exe"
Copy-Item target/release/iamapi.exe $file
$hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $file" | Set-Content SHA256SUMS.txt -Encoding ascii
```

## Optional Authenticode signing

The hosted build is unsigned. On a trusted Windows signing workstation, run the following in a Windows SDK developer shell with an installed code signing certificate. Provide its thumbprint and your provider’s RFC 3161 endpoint through the two environment variables. Keep the key outside the repository. The script verifies the signer, timestamp and trust chain. A failure must stop the signing process.

```powershell
.\scripts\sign-windows.ps1 -File $file -Thumbprint $env:SIGNING_THUMBPRINT -TimestampUrl $env:TIMESTAMP_URL
```

Recompute the Windows digest after signing, update the combined checksums and replace only draft assets. Test the final signed file and update signing statements on both pages, README, install guide and release notes.

## Local Linux build

Use Ubuntu 24.04 x64 with the dependencies in the Linux job of .github/workflows/windows.yml. Build the production frontend first. From the repository root run

```sh
export RUSTFLAGS="--remap-path-prefix=$HOME=/rust --remap-path-prefix=$PWD=/src"
export CFLAGS="-ffile-prefix-map=$HOME=/rust -ffile-prefix-map=$PWD=/src"
(cd app/src-tauri && cargo build --locked --release --features tauri/custom-protocol)
bash scripts/package-linux.sh
```

Place the tested EXE beside both Linux packages and run `sha256sum IamApi-* > SHA256SUMS.txt` in that clean output directory. Review the three lines before uploading them. The digest file uses LF line endings and two spaces before each filename.

## Verify and publish

1. Download the draft assets. Compare the SHA-256 with the build output and GitHub asset digest. Sign before computing checksums when a trusted certificate is available.
2. Launch on Windows with WebView2 in a fresh directory containing an empty `iamapi-data` subdirectory. Verify the app version, a request to a controlled test endpoint and clean shutdown. Avoid personal collections.
3. Install or extract the DEB and tar.gz on Ubuntu 24.04. Compare the extracted binaries and test startup, a loopback request and shutdown using isolated local data.
4. Review release notes in English and French. State prerequisites, signing status, limitations and any migration steps. Publish the draft as a prerelease for previews.
5. Update versioned download and release links in README and both HTML pages. Deploy the site tree to gh-pages. Verify the anonymous download against the checksum.

## Refresh public links

After publication, run this from a clean public checkout on main with all three tested packages in the same directory outside the repo. Use the actual path and version. The script checks the GitHub asset digest, checksum file and anonymous download against that local file before editing the three pages, version.txt and both Windows package definitions.

```sh
python3 scripts/update-downloads.py ../IamApi-0.3.1-windows-x64.exe
git diff -- README.md site bucket winget
```

Review the links and commit the page changes. Deploy only the site subtree. The atomic push fails if either branch has diverged.

```sh
git fetch origin main gh-pages
page=$(git commit-tree HEAD:site -p origin/gh-pages -m "Update Windows downloads")
git push --atomic origin main "$page:refs/heads/gh-pages"
```

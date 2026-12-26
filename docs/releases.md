# Releasing IamApi for Windows x64

The desktop app, core and CLI share one X.Y.Z version. Increment patch for fixes, minor for features or breaking changes during 0.x, and reserve 1.0 for the first stable contract. Document breaking changes and migrations in [CHANGELOG.md](../CHANGELOG.md). GitHub marks preview builds as prereleases.

## Prepare

From a clean checkout of the public repository, run the following with Python 3.11+ and the intended next version.

```sh
git fetch origin --tags
python3 scripts/prepare-release.py 0.1.1 --preview
python3 scripts/prepare-release.py 0.1.1
python3 scripts/version.py --tag v0.1.1
git diff
```

The first command after fetching previews the public commit list. The next one updates the manifests, locks and changelog locally. Replace technical commit subjects with user-facing notes, review the roadmap and commit all version changes. Push main. Run **Windows release** manually on main to test the build without making a release. Once it passes, create an annotated tag on that commit.

```sh
git tag -a v0.1.1 -m "IamApi 0.1.1"
git push origin v0.1.1
```

The tag triggers the same checks and a separate job that creates a draft with an EXE and SHA256SUMS.txt. Only the draft job can write releases. A manual run on a branch produces a workflow artifact only. Never move a published tag or replace a published binary. Ship a new patch instead.

## Local build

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

## Verify and publish

1. Download the draft assets. Compare the SHA-256 with the build output and GitHub asset digest. If signing is enabled in the future, sign before computing the checksum.
2. Launch on Windows with WebView2 in a fresh directory containing an empty `iamapi-data` subdirectory. Verify the app version, a request to a controlled test endpoint and clean shutdown. Avoid personal collections.
3. Review release notes in English and French. State prerequisites, signing status, limitations and any migration steps. Publish the draft as a prerelease for previews.
4. Update versioned download and release links in README and both HTML pages. Deploy the site tree to gh-pages. Verify the anonymous download against the checksum.

## Refresh public links

After publication, run this from a clean public checkout on main with the tested EXE stored outside the repo. Use the actual path and version. The script checks the GitHub asset digest, checksum file and anonymous download against that local file before editing the three pages.

```sh
python3 scripts/update-downloads.py ../IamApi-0.1.1-windows-x64.exe
git diff -- README.md site
```

Review the links and commit the page changes. Deploy only the site subtree. The atomic push fails if either branch has diverged.

```sh
git fetch origin main gh-pages
page=$(git commit-tree HEAD:site -p origin/gh-pages -m "Update Windows downloads")
git push --atomic origin main "$page:refs/heads/gh-pages"
```

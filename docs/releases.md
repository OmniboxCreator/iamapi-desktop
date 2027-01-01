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

The first command after fetching previews the public commit list. The next one updates the manifests, locks and changelog locally. Replace technical commit subjects with user-facing notes, review the roadmap and commit all version changes. [Update the documentation](#update-the-documentation). Push main. Use **Desktop release** on main for a dry run, or test both local release builds. After verification, create an annotated tag on that commit.

```sh
git tag -a v0.3.1 -m "IamApi 0.3.1"
git push origin v0.3.1
```

The tag triggers the same checks, the documentation ones included, and a separate job that creates a draft with a Windows EXE, Ubuntu DEB, Linux tar.gz, the two archives of the command (`iamapi-cli`, Windows zip and Linux tar.gz) and a combined SHA256SUMS.txt. Only the draft job can write releases. A manual run on a branch stops before it: the same files are in the `release` workflow artifact. Never move a published tag or replace a published binary. Ship a new patch instead.

## Update the documentation

The user documentation is in `docs/guide`, in English and in French, for the latest published version only. `scripts/docs.py` compares it with the code and stops the release if a name is missing or gone, if a page exists in one language only, or if the documentation still describes the previous version. The release also runs the examples against a local server. No check reads the sentences: a missing paragraph, or a label quoted for the wrong screen, is only found by reading both languages.

1. Read the changelog of the version next to the pages it touches. Update both languages, and the examples in `docs/guide/examples`. Those in `ci` name the version to download.
2. Take new screenshots if a screen shown in `docs/guide/public/images` changed.
3. Write the new number in `docs/guide/version`. Do it last and by hand: it says that the pages were reviewed for this version.
4. Run the checks with Node 24.

```sh
python3 scripts/docs.py
cargo test --locked -p iamapi-cli --test run docs::
(cd docs/guide && npm ci && npm run build)
python3 scripts/docs.py --pages
```

The last command reads the website and the built documentation as they will be online. It fails if a page is missing from the sitemap, has no title, description or other language, or has a dead link. A new page of `site` goes in `site/sitemap-site.xml` by hand. The documentation writes its own list.

`npm run dev` in `docs/guide` shows the pages while you write. They are not committed once built.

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
cd ../..
$file = "IamApi-$version-windows-x64.exe"
Copy-Item app/src-tauri/target/release/iamapi.exe $file
```

The command comes from the same checkout. The script builds it with the C runtime inside, checks that it asks for no other one, and writes `release/iamapi-cli-X.Y.Z-windows-x64.zip`. C sources leave their path in the executable: keep the checkout and `CARGO_HOME` outside your home folder, or the script refuses it.

```powershell
python scripts/package-cli.py
```

## Optional Authenticode signing

The hosted build is unsigned. On a trusted Windows signing workstation, run the following in a Windows SDK developer shell with an installed code signing certificate. Provide its thumbprint and your provider’s RFC 3161 endpoint through the two environment variables. Keep the key outside the repository. The script verifies the signer, timestamp and trust chain. A failure must stop the signing process.

```powershell
.\scripts\sign-windows.ps1 -File $file -Thumbprint $env:SIGNING_THUMBPRINT -TimestampUrl $env:TIMESTAMP_URL
```

Recompute the Windows digest after signing, update the combined checksums with LF line endings and replace only draft assets. Test the final signed file and update signing statements on both pages, README, install guide and release notes.

## Local Linux build

Use Ubuntu 24.04 x64 with the dependencies in the Linux job of .github/workflows/windows.yml. Build the production frontend first. From the repository root run

```sh
export RUSTFLAGS="--remap-path-prefix=$HOME=/rust --remap-path-prefix=$PWD=/src"
export CFLAGS="-ffile-prefix-map=$HOME=/rust -ffile-prefix-map=$PWD=/src"
(cd app/src-tauri && cargo build --locked --release --features tauri/custom-protocol)
bash scripts/package-linux.sh
```

The command is built in an image with glibc 2.28, so that it also runs on older systems. It needs Docker and the Rust toolchain of the project. The script refuses an executable that asks for a later glibc.

```sh
python3 scripts/package-cli.py
```

Place the tested EXE and the Windows zip in `release`, beside the three Linux files, then write the digests and join them.

```sh
python3 scripts/checksums.py release
python3 scripts/checksums.py --join release
```

Review the five lines of `release/SHA256SUMS.txt` before uploading them. The second command stops if a file is missing. The digest file uses LF line endings and two spaces before each filename.

To try the archive of the command as users get it, with the action and the image, serve it locally.

```sh
scripts/try-cli.sh serve
export BASE_URL=http://127.0.0.1:8765/good
PATH="$(scripts/install-cli.sh | tail -1):$PATH" scripts/try-cli.sh play
scripts/try-cli.sh refuse
scripts/try-cli.sh image
```

`serve` first prints the number of the process of the server, to stop it at the end.

## Verify and publish

1. Download the draft assets. Compare the SHA-256 with the build output and GitHub asset digest. Sign before computing checksums when a trusted certificate is available.
2. Launch on Windows with WebView2 in a fresh directory containing an empty `iamapi-data` subdirectory. Verify the app version, a request to a controlled test endpoint and clean shutdown. Avoid personal collections.
3. Install or extract the DEB and tar.gz on Ubuntu 24.04. Compare the extracted binaries and test startup, a loopback request and shutdown using isolated local data.
4. Extract both archives of the command, on Windows and on a Linux older than the build machine. Run `iamapi-cli --help`, a request and a folder with `--reporter-junit`, over HTTPS without `--insecure`.
5. Review release notes in English and French. State prerequisites, signing status, limitations and any migration steps. Publish the draft as a prerelease for previews.
6. Update versioned download and release links in README and both HTML pages. Deploy the website and the documentation to gh-pages. Verify the anonymous download against the checksum.

## Refresh public links

After publication, run this from a clean public checkout on main with all five tested files in the same directory outside the repo. Use the actual path and version. The script checks the GitHub asset digest, checksum file and anonymous download against that local file before editing the three pages, version.txt and both Windows package definitions.

```sh
python3 scripts/update-downloads.py ../IamApi-0.3.1-windows-x64.exe
git diff -- README.md site bucket winget
```

Review the links and commit the page changes.

## Deploy the pages

GitHub Pages serves the `gh-pages` branch: the content of `site`, and the documentation under `docs`. Never push `site` alone there, it would remove the documentation.

```sh
scripts/deploy-pages.sh --docs
```

This builds the documentation, prepares the commit and lists what changes. Nothing is published yet. Review it, then run the command it prints, or add `--push`. The atomic push updates main and gh-pages together, and fails if either branch has diverged.

Use `--docs` right after a release only: the script refuses while `docs/guide/version` and `site/version.txt` differ. Between two releases, run the script without it to publish a change of the website: the documentation already online stays as it is, so it never announces a feature that is not in the download yet.

Then open the website, one page of the documentation in each language, and its search.

#!/usr/bin/env bash
# Install the iamapi-cli command of a release: download its archive, check its SHA-256 and add it to the PATH of the next
# steps. This is what action.yml runs. Anywhere else, under Linux or Git Bash, it prints the folder of the command.
#   VERSION   X.Y.Z. By default, the version of these sources
#   BASE_URL  address that holds v<version>/<file>, for a mirror
set -euo pipefail
refuse() { echo "::error::$1"; exit 1; }

version=${VERSION:-$(sed -n 's/^version = "\([0-9.]*\)".*/\1/p' "$(dirname "$0")/../Cargo.toml")}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || refuse "Expected a version such as 0.5.0, got: $version"
system=$(uname -sm)
case $system in
  'Linux x86_64') file=iamapi-cli-$version-linux-x64.tar.gz extract=(tar -xzf) ;;
  # Git Bash has no unzip. The tar of Windows reads zip files.
  MINGW*' x86_64' | MSYS*' x86_64') file=iamapi-cli-$version-windows-x64.zip extract=("$SYSTEMROOT/System32/tar.exe" -xf) ;;
  *) refuse "iamapi-cli exists for Linux x64 and Windows x64 only. This is $system" ;;
esac

folder=${RUNNER_TEMP:-$(mktemp -d)}/iamapi-cli-$version
mkdir -p "$folder"
cd "$folder"
from=${BASE_URL:-https://github.com/OmniboxCreator/iamapi-desktop/releases/download}/v$version
curl --fail --fail-early --silent --show-error --location --retry 3 --remote-name-all "$from/$file" "$from/SHA256SUMS.txt" ||
  refuse "Cannot download $file and SHA256SUMS.txt from $from"
grep " $file\$" SHA256SUMS.txt | sha256sum --check || refuse "$file does not match SHA256SUMS.txt"
"${extract[@]}" "$file"
./iamapi-cli --help > /dev/null || refuse "iamapi-cli does not start here. On Linux, it needs glibc 2.28 or later"
echo "$folder" >> "${GITHUB_PATH:-/dev/stdout}"

#!/usr/bin/env bash
# From the repository root, after a native release build on Ubuntu 24.04 x64.
set -euo pipefail
version=$(python3 scripts/version.py)
binary=${1:-app/src-tauri/target/release/iamapi}
output=${2:-release}
test "$(dpkg --print-architecture)" = amd64
test -x "$binary"
file "$binary" | grep -q 'ELF 64-bit.*x86-64'
if grep -aEq 'iamapi-fake-core|/home/[^/]+/\.cargo' "$binary"; then
  echo 'Unexpected demo or local paths in executable' >&2
  exit 1
fi
mkdir -p "$output"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
pkg="$work/iamapi"
install -Dm755 "$binary" "$pkg/usr/bin/iamapi"
install -Dm644 app/src-tauri/icons/128x128.png "$pkg/usr/share/icons/hicolor/128x128/apps/iamapi.png"
install -Dm644 LICENSE "$pkg/usr/share/doc/iamapi/copyright"
mkdir -p "$pkg/usr/share/applications" "$pkg/DEBIAN" "$work/debian"
cat > "$pkg/usr/share/applications/iamapi.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=IamApi
Comment=Explore HTTP APIs and YAML collections
Comment[fr]=Explorer des API HTTP et des collections YAML
Exec=iamapi
Icon=iamapi
Categories=Development;Network;
Terminal=false
DESKTOP
# Ask dpkg for the ABI requirements of this exact binary.
touch "$work/debian/control"
depends=$(cd "$work" && dpkg-shlibdeps -O -eiamapi/usr/bin/iamapi)
[[ "$depends" = shlibs:Depends=*webkit* ]]
cat > "$pkg/DEBIAN/control" <<CONTROL
Package: iamapi
Version: $version
Architecture: amd64
Section: devel
Priority: optional
Maintainer: OmniboxCreator <OmniboxCreator@users.noreply.github.com>
Homepage: https://github.com/OmniboxCreator/iamapi-desktop
Depends: ${depends#shlibs:Depends=}
Recommends: gnome-keyring
Description: Desktop HTTP client with local YAML collections
 Inspect HTTP responses, import Postman files and manage credentials locally.
CONTROL
base="$output/IamApi-$version-linux-x64"
dpkg-deb --root-owner-group -Zxz -z6 --build "$pkg" "$base.deb"
cp LICENSE "$work/LICENSE"
tar -czf "$base.tar.gz" --owner=0 --group=0 -C "$pkg/usr/bin" iamapi -C "$work" LICENSE
dpkg-deb -f "$base.deb" Depends

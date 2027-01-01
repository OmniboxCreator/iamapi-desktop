#!/usr/bin/env bash
# Try the archive of the command as users get it, from a local server laid out like the releases on GitHub. Needs release/,
# made by package-cli.py then checksums.py. Works under Linux and Git Bash.
#   scripts/try-cli.sh serve   start the server: BASE_URL is http://127.0.0.1:8765/good, or /wrong for a false checksum
#   scripts/try-cli.sh play    play the iamapi-cli of the PATH: its help, then the examples and the series of cli/tests
#   scripts/try-cli.sh refuse  what install-cli.sh must not install: a false checksum, no such version, another system
#   scripts/try-cli.sh image   build the Dockerfile from this server, play a collection, then see the false checksum refused
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# On Windows, python3 may only be a shortcut to the Store.
python=python3; python3 --version > /dev/null 2>&1 || python=python
version=$($python scripts/version.py | tr -d '\r')
served=$PWD/target/served
address=http://127.0.0.1:8765

serve() {
  rm -rf "$served"
  mkdir -p "$served/good/v$version" "$served/wrong"
  cp release/iamapi-cli-"$version"-* "$served/good/v$version/"
  cat release/iamapi-cli-"$version"-*.sha256 > "$served/good/v$version/SHA256SUMS.txt"
  cp -r "$served/good/v$version" "$served/wrong/"
  sed -i 's/^......../00000000/' "$served/wrong/v$version/SHA256SUMS.txt"
  $python -m http.server 8765 --bind 127.0.0.1 --directory "$served" > "$served.log" 2>&1 &
  echo "Server $!"
  curl --fail --silent --show-error --retry 10 --retry-connrefused "$address/good/v$version/SHA256SUMS.txt"
}

play() {
  iamapi-cli --help | grep 'iamapi-cli run'
  local program
  program=$(command -v iamapi-cli)
  if command -v cygpath > /dev/null; then
    program=$(cygpath --windows "$program")
    program=${program%.exe}.exe # some versions of cygpath add it
  fi
  IAMAPI_BIN=$program cargo test --locked -p iamapi-cli --test run -- series:: docs::
}

refused() { # <message> <variable>=<value>…
  local log
  if log=$(env RUNNER_TEMP="$served/refused" GITHUB_PATH=/dev/null "${@:2}" scripts/install-cli.sh 2>&1); then
    echo "Installed with ${*:2}" >&2
    exit 1
  fi
  grep --only-matching "$1" <<< "$log"
}

refuse() {
  local other=$served/other
  mkdir -p "$other"
  printf '#!/bin/sh\necho Darwin arm64\n' > "$other/uname"
  chmod +x "$other/uname"
  refused 'does not match SHA256SUMS.txt' BASE_URL="$address/wrong"
  refused 'Cannot download .*' BASE_URL="$address/good" VERSION=0.0.1
  refused 'Expected a version .*' VERSION=latest
  refused 'This is Darwin arm64' PATH="$other:$PATH"
}

image() {
  local work=$served/work
  mkdir -p "$work"
  docker build --build-arg "VERSION=$version" --build-arg "BASE_URL=$address/good" --tag iamapi-cli:try - < Dockerfile
  [[ $(docker run --rm --entrypoint id iamapi-cli:try -u) != 0 ]]
  echo 'info: { name: Try }' > "$work/opencollection.yml"
  printf 'info: { name: Sums, type: http }\nhttp: { method: GET, url: "%s" }\n' "$address/good/v$version/SHA256SUMS.txt" > "$work/sums.yml"
  docker run --rm --network host --user "$(id -u):$(id -g)" --volume "$work:/work" iamapi-cli:try run . --fail --reporter-junit report.xml
  grep 'tests="1" failures="0" errors="0"' "$work/report.xml"
  if docker build --build-arg "VERSION=$version" --build-arg "BASE_URL=$address/wrong" - < Dockerfile > "$work/log" 2>&1; then
    echo 'The false checksum was accepted' >&2
    exit 1
  fi
  grep 'checksum did NOT match' "$work/log"
}

case ${1:-} in
  serve | play | refuse | image) "$1" ;;
  *) sed -n '2,7s/^# //p' "$0" >&2; exit 2 ;;
esac

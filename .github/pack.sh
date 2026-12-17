#!/usr/bin/env bash
#   .github/pack.sh <version> <target> <cargo profile>
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <version> <target> <cargo profile>" >&2
  exit 2
fi
version="$1"
target="$2"
profile="$3"

name="steamship-${version}-${target/-unknown-/-}"
binary="steamship"
if [[ "${target}" == *windows* ]]; then
  binary="steamship.exe"
fi
built="target/${target}/${profile}/${binary}"
if grep -q -a -e STEAMSHIP_FAKE_STEAMCMD -e steamship-stand-in-ready "${built}"; then
  echo "${built} was built with the fake-steamcmd feature, which never ships." >&2
  exit 1
fi
mkdir -p "dist/${name}"
cp "${built}" README.md LICENSE-APACHE LICENSE-MIT "dist/${name}/"
# steamcmd runs on Microsoft's console host, whose typed input Windows' own one can leave unread.
if [[ "${target}" == *windows* ]]; then
  case "${target}" in
    x86_64*) architecture=x64 ;;
    aarch64*) architecture=arm64 ;;
    *)
      echo "${target} has no Microsoft console build." >&2
      exit 1
      ;;
  esac
  bash .github/conpty.sh "${architecture}" "dist/${name}"
  cp .github/LICENSE-CONPTY "dist/${name}/"
fi
cargo run --locked --quiet -p steamship-docs-site -- package "dist/${name}"

cd dist
if [[ "${target}" == *windows* ]]; then
  archive="${name}.zip"
  7z a -tzip -bso0 "${archive}" "${name}"
else
  archive="${name}.tar.gz"
  tar -czf "${archive}" "${name}"
fi
rm -rf "${name}"
if command -v sha256sum > /dev/null; then
  sha256sum "${archive}" > "${archive}.sha256"
else
  shasum -a 256 "${archive}" > "${archive}.sha256"
fi
echo "${archive}"

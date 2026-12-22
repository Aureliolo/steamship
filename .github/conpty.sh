#!/usr/bin/env bash
#   bash .github/conpty.sh <x64|arm64> <folder>
set -euo pipefail

# renovate: datasource=nuget depName=Microsoft.Windows.Console.ConPTY
version=1.25.261218001
sha256=86e2d70f26646b6d717471d31d3c66651de9c2d96fd3e893a798e1682c9054ed

if [[ $# -ne 2 || ! "$1" =~ ^(x64|arm64)$ ]]; then
  echo "usage: bash $0 <x64|arm64> <folder to write into>" >&2
  exit 2
fi
arch="$1"
out="$2"

work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

curl -fsS --proto '=https' --tlsv1.2 --retry 6 --retry-all-errors -o "${work}/conpty.nupkg" \
  "https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/${version}/microsoft.windows.console.conpty.${version}.nupkg"
if ! echo "${sha256}  ${work}/conpty.nupkg" | sha256sum --check --strict >&2; then
  echo ".github/conpty.sh: nuget.org's package ${version} is not the one sha256= names. On a Renovate branch, pins.yml runs again on a push that sets sha256= to 64 zeros." >&2
  exit 1
fi

# Windows' own tar reads a zip, and unzip is missing from some of GitHub's Windows images.
mkdir -p "${work}/package"
"${SYSTEMROOT:?}/System32/tar.exe" -xf "${work}/conpty.nupkg" -C "${work}/package"
mkdir -p "${out}"
cp "${work}/package/runtimes/win-${arch}/native/conpty.dll" "${out}/conpty.dll"
cp "${work}/package/build/native/runtimes/${arch}/OpenConsole.exe" "${out}/OpenConsole.exe"

#!/usr/bin/env bash
#   .github/mcpb.sh <version> <folder of release archives> <output folder> <publish|off: crates.io> <publish|off: npm>
set -euo pipefail

if [[ $# -ne 5 ]]; then
  echo "usage: $0 <version> <folder of release archives> <output folder> <publish|off: crates.io> <publish|off: npm>" >&2
  exit 2
fi
version="$1"
archives="$(cd "$2" && pwd)"
mkdir -p "$3"
out="$(cd "$3" && pwd)"
crates="$4"
npm="$5"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
stage="${work}/bundle"
mkdir -p "${stage}/server/win32" "${stage}/server/darwin" "${stage}/server/linux"

linux="steamship-${version}-x86_64-linux-musl"
windows="steamship-${version}-x86_64-pc-windows-msvc"
intel="steamship-${version}-x86_64-apple-darwin"
arm="steamship-${version}-aarch64-apple-darwin"
for archive in "${linux}.tar.gz" "${windows}.zip" "${intel}.tar.gz" "${arm}.tar.gz"; do
  (cd "${archives}" && shasum -a 256 --check "${archive}.sha256" >&2)
  case "${archive}" in
    *.zip) unzip -q "${archives}/${archive}" -d "${work}" ;;
    *) tar -xzf "${archives}/${archive}" -C "${work}" ;;
  esac
done

for file in steamship.exe conpty.dll OpenConsole.exe LICENSE-CONPTY; do
  cp "${work}/${windows}/${file}" "${stage}/server/win32/"
done
cp "${work}/${linux}/steamship" "${stage}/server/linux/"
cp "${work}/${linux}/LICENSE-APACHE" "${work}/${linux}/LICENSE-MIT" "${stage}/"
# A bundle's manifest picks a program by system alone, never by processor.
lipo -create -output "${stage}/server/darwin/steamship" \
  "${work}/${intel}/steamship" "${work}/${arm}/steamship"
jq --arg version "${version}" '.version = $version' "${here}/mcpb/manifest.json" > "${stage}/manifest.json"

bundle="steamship-${version}.mcpb"
rm -f "${out}/${bundle}"
# mcpb's unpacker writes a folder's own entry as a file and then fails.
(cd "${stage}" && zip -qrXD "${out}/${bundle}" .)
digest="$(shasum -a 256 "${out}/${bundle}")"

jq --arg version "${version}" --arg digest "${digest%% *}" --arg bundle "${bundle}" --arg crates "${crates}" \
  --arg npm "${npm}" --slurpfile package "${here}/npm/package.json" '
  .version = $version
  | .repository.url as $repository
  | (.packages[] | select(.registryType == "cargo")) as $cargo
  | if $npm == "publish" then
      .packages += [$cargo + {registryType: "npm", identifier: $package[0].name, version: $version, runtimeHint: "npx"}]
    else . end
  | .packages |= map(
      if .registryType == "mcpb" then
        .identifier = "\($repository)/releases/download/v\($version)/\($bundle)" | .fileSha256 = $digest
      elif .registryType == "npm" then .
      elif $crates == "publish" then .version = $version
      else empty end)
' "${here}/mcpb/server.json" > "${out}/server.json"

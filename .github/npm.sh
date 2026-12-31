#!/usr/bin/env bash
#   .github/npm.sh <version> <folder of release archives> <output folder>
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <version> <folder of release archives> <output folder>" >&2
  exit 2
fi
version="$1"
archives="$(cd "$2" && pwd)"
mkdir -p "$3"
out="$(cd "$3" && pwd)"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [[ ! "${version}" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "${version} is not a version of three numbers." >&2
  exit 2
fi

work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
main="${work}/steamship"
mkdir -p "${main}/bin"

pack() {
  (cd "$1" && npm pack --silent --pack-destination "${out}" > /dev/null)
}

optional='{}'
for platform in \
  "linux-x64 x86_64-linux-musl" \
  "win32-x64 x86_64-pc-windows-msvc" \
  "win32-arm64 aarch64-pc-windows-msvc" \
  "darwin-arm64 aarch64-apple-darwin" \
  "darwin-x64 x86_64-apple-darwin"; do
  read -r system target <<< "${platform}"
  name="steamship-${version}-${target}"
  archive="${name}.tar.gz"
  program=steamship
  files=(LICENSE-APACHE LICENSE-MIT)
  if [[ "${system}" == win32-* ]]; then
    archive="${name}.zip"
    program=steamship.exe
    files+=(LICENSE-CONPTY)
  fi
  (cd "${archives}" && sha256sum --check --strict "${archive}.sha256" >&2)
  case "${archive}" in
    *.zip) unzip -q "${archives}/${archive}" -d "${work}" ;;
    *) tar -xzf "${archives}/${archive}" -C "${work}" ;;
  esac

  package="${work}/${system}"
  mkdir -p "${package}/bin"
  cp "${work}/${name}/${program}" "${package}/bin/"
  chmod 755 "${package}/bin/${program}"
  if [[ "${system}" == win32-* ]]; then
    cp "${work}/${name}/conpty.dll" "${work}/${name}/OpenConsole.exe" "${package}/bin/"
  fi
  for file in "${files[@]}"; do
    cp "${work}/${name}/${file}" "${package}/"
  done
  printf '# @aureliolo/steamship-%s\n\nThe %s program of [@aureliolo/steamship](https://www.npmjs.com/package/@aureliolo/steamship). Install that package.\n' \
    "${system}" "${system}" > "${package}/README.md"
  jq --arg system "${system}" --arg version "${version}" '
    ($system | split("-")) as [$os, $cpu]
    | {
        name: "\(.name)-\($system)",
        version: $version,
        description: "The \($system) program of \(.name).",
        homepage, bugs, repository, license,
        os: [$os],
        cpu: [$cpu],
        publishConfig
      }' "${here}/npm/package.json" > "${package}/package.json"
  pack "${package}"
  optional="$(jq --arg system "${system}" --arg version "${version}" \
    '.["@aureliolo/steamship-\($system)"] = $version' <<< "${optional}")"
  if [[ "${system}" == linux-x64 ]]; then
    cp "${package}/LICENSE-APACHE" "${package}/LICENSE-MIT" "${main}/"
  fi
done

cp "${here}/npm/steamship.js" "${main}/bin/"
chmod 755 "${main}/bin/steamship.js"
cp "${here}/npm/README.md" "${main}/"
jq --arg version "${version}" --argjson optional "${optional}" --slurpfile server "${here}/mcpb/server.json" '
  .version = $version | .mcpName = $server[0].name | .optionalDependencies = $optional
' "${here}/npm/package.json" > "${main}/package.json"
pack "${main}"

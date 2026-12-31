#!/usr/bin/env bash
#   .github/npm-publish.sh <version> <folder of packages>
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <version> <folder of packages>" >&2
  exit 2
fi
version="$1"
folder="$(cd "$2" && pwd)"

names=(
  steamship-linux-x64 steamship-win32-x64 steamship-win32-arm64 steamship-darwin-arm64
  steamship-darwin-x64 steamship
)
for name in "${names[@]}"; do
  if [[ ! -f "${folder}/aureliolo-${name}-${version}.tgz" ]]; then
    echo "${folder} holds no aureliolo-${name}-${version}.tgz." >&2
    exit 1
  fi
done

for name in "${names[@]}"; do
  url="https://registry.npmjs.org/@aureliolo%2f${name}/${version}"
  status="$(curl -sS --proto '=https' --tlsv1.2 --retry 5 --retry-all-errors --connect-timeout 10 \
    --max-time 30 -o /dev/null -w '%{http_code}' "${url}")"
  case "${status}" in
    200) echo "npm already has @aureliolo/${name} ${version}." ;;
    404) npm publish "${folder}/aureliolo-${name}-${version}.tgz" --access public --provenance ;;
    *)
      echo "npm answered ${status} for ${url}." >&2
      exit 1
      ;;
  esac
done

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

publish() {
  local name="$1" url status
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
}

wait_until_served() {
  local deadline=$((SECONDS + 1800)) name url status
  local urls=() missing=()
  for name in "$@"; do
    urls+=(
      "https://registry.npmjs.org/@aureliolo%2f${name}/${version}"
      "https://registry.npmjs.org/@aureliolo/${name}/-/${name}-${version}.tgz"
    )
  done
  while true; do
    missing=()
    for url in "${urls[@]}"; do
      status="$(curl -sS --proto '=https' --tlsv1.2 --connect-timeout 10 --max-time 30 \
        -o /dev/null -w '%{http_code}' "${url}")" || status=none
      [[ "${status}" == 200 ]] || missing+=("${url}")
    done
    if ((${#missing[@]} == 0)); then
      return
    fi
    if ((SECONDS >= deadline)); then
      echo "::error::npm still does not serve these after 30 minutes:" >&2
      printf '%s\n' "${missing[@]}" >&2
      echo "Re-running this job is safe: a version npm has is never replaced." >&2
      exit 1
    fi
    urls=("${missing[@]}")
    sleep 15
  done
}

systems=("${names[@]:0:5}")
for name in "${systems[@]}"; do
  publish "${name}"
done
wait_until_served "${systems[@]}"
publish steamship
wait_until_served steamship

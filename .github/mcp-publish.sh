#!/usr/bin/env bash
#   .github/mcp-publish.sh <server.json> <mcp-publisher>
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <server.json> <mcp-publisher>" >&2
  exit 2
fi
server="$1"
publisher="$2"
url="$(jq -r '"https://registry.modelcontextprotocol.io/v0.1/servers/\(.name | @uri)/versions/\(.version | @uri)"' "${server}")"
url="${url%$'\r'}"
entry="$(mktemp)"
trap 'rm -f "${entry}"' EXIT

listed() {
  local status
  status="$(curl -sS --proto '=https' --tlsv1.2 --connect-timeout 10 --max-time 30 \
    -o "${entry}" -w '%{http_code}' "${url}")" || return 2
  if [[ "${status}" == 404 ]]; then
    return 1
  fi
  if [[ "${status}" != 200 ]]; then
    echo "The registry answered ${status} for ${url}." >&2
    return 2
  fi
  if ! jq -e --slurpfile ours "${server}" '.server == $ours[0]' "${entry}" > /dev/null; then
    echo "::error::The registry lists this version with other content than the release's server.json: ${url}. A published version cannot be changed." >&2
    exit 1
  fi
}

published=false
for attempt in 1 2 3 4 5 6 7 8 9 10; do
  state=0
  # shellcheck disable=SC2310 # listed reports by its status, and exits by itself where it must.
  listed || state=$?
  if ((state == 0)); then
    echo "The registry lists ${url}."
    exit 0
  fi
  # The login's token lasts minutes, so each attempt logs in again.
  if ((state == 1)) && [[ "${published}" == false ]]; then
    if "${publisher}" validate "${server}" \
      && "${publisher}" login github-oidc \
      && "${publisher}" publish "${server}"; then
      published=true
    fi
  fi
  echo "Attempt ${attempt}: the registry does not list this version yet." >&2
  sleep 30
done
echo "::error::The registry does not list the release after ten attempts. Re-run this job." >&2
exit 1

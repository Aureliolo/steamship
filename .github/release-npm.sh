#!/usr/bin/env bash
#   GH_TOKEN=<token> .github/release-npm.sh <tag> <output folder>
set -euo pipefail

: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY names the repository}"
if [[ $# -ne 2 ]]; then
  echo "usage: $0 <tag> <output folder>" >&2
  exit 2
fi
tag="$1"
out="$2"
version="${tag#v}"

bundle="steamship-${version}.intoto.jsonl"
bash .github/release-download.sh "${tag}" release '*.tar.gz' '*.zip' '*.sha256' "${bundle}"
for subject in release/*.tar.gz release/*.zip; do
  gh attestation verify "${subject}" --bundle "release/${bundle}" \
    --repo "${GITHUB_REPOSITORY}" \
    --signer-workflow "${GITHUB_REPOSITORY}/.github/workflows/release-build.yml" \
    --source-ref "refs/tags/${tag}" --deny-self-hosted-runners
done
bash .github/npm.sh "${version}" release "${out}"

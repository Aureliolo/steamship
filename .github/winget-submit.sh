#!/usr/bin/env bash
# Opens the pull request that submits a release's winget manifests to microsoft/winget-pkgs.
#
#   GH_TOKEN=<classic token, public_repo> winget-submit.sh <Publisher.Name> <version> <manifest folder>
#
# wingetcreate is not used: its newest release cannot read manifest schema 1.28.0. The token's own
# fork of winget-pkgs carries the branch. A re-run finds what an earlier run made and never opens a
# second pull request. Text read from GitHub is checked against a pattern before it is used and is
# never printed, since the repositories it comes from are not ours.
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <Publisher.Name> <version> <manifest folder>" >&2
  exit 2
fi
package="$1"
version="$2"
folder="$3"

upstream=microsoft/winget-pkgs

fail() {
  echo "::error::$*" >&2
  exit 1
}

[[ "${package}" =~ ^[A-Za-z0-9-]+\.[A-Za-z0-9-]+$ ]] || fail "${package} is not a package identifier."
publisher="${package%%.*}"
initial="$(tr '[:upper:]' '[:lower:]' <<< "${publisher:0:1}")"
package_path="manifests/${initial}/${publisher}/${package#*.}"
package_pattern="${package//./\\.}"
[[ "${version}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "${version} is not a release version."

# Sets found to 1 when the API path exists and to 0 on a 404. Any other failure ends the run,
# since a rate limit read as "absent" would open a duplicate pull request.
found=0
probe() {
  local path="$1" what="$2" answer
  if answer="$(gh api "${path}" 2>&1)"; then
    found=1
  elif [[ "${answer}" == *"HTTP 404"* ]]; then
    found=0
  else
    fail "GitHub did not answer whether ${what} exists."
  fi
}

shopt -s nullglob
files=("${folder}"/*.yaml)
shopt -u nullglob
if ((${#files[@]} != 3)); then
  fail "${folder} holds ${#files[@]} manifest files, not 3."
fi
for file in "${files[@]}"; do
  [[ "$(basename "${file}")" =~ ^${package_pattern}(\.installer|\.locale\.[A-Za-z-]+)?\.yaml$ ]] \
    || fail "${file} is not a manifest of ${package}."
done
grep -qxF "PackageVersion: ${version}" "${folder}/${package}.yaml" \
  || fail "${folder}/${package}.yaml is not for version ${version}."

login="$(gh api user --jq .login)"
[[ "${login}" =~ ^[A-Za-z0-9-]+$ ]] || fail "The token's account has a name this script does not accept."
fork="${login}/winget-pkgs"
parent="$(gh api "repos/${fork}" --jq 'select(.fork) | .parent.full_name' 2> /dev/null || true)"
if [[ "${parent}" != "${upstream}" ]]; then
  fail "The token's account has no fork of ${upstream}. Fork it to that account."
fi

probe "repos/${upstream}/contents/${package_path}/${version}" "${package} ${version} upstream"
if [[ "${found}" == 1 ]]; then
  echo "${upstream} already holds ${package} ${version}: nothing to submit."
  exit 0
fi

branch="${package}-${version}"
open="$(gh api --method GET "repos/${upstream}/pulls" -f state=open -f "head=${login}:${branch}" --jq length)"
searched="$(gh api --method GET search/issues -f "q=repo:${upstream} is:pr is:open author:${login} in:title ${package}")"
named="$(jq --arg package "${package}" --arg version "${version}" \
  'def literal: gsub("\\."; "\\.");
  [.items[] | select(.title | test("^(New package|New version): " + ($package | literal) + " version " + ($version | literal) + "(?![0-9.])"))] | length' \
  <<< "${searched}")"
if [[ "${open}" != 0 || "${named}" != 0 ]]; then
  echo "A pull request for ${package} ${version} is already open on ${upstream}: nothing to submit."
  exit 0
fi

# winget-pkgs titles a package's first pull request differently from its later ones.
probe "repos/${upstream}/contents/${package_path}" "the package ${package} upstream"
if [[ "${found}" == 1 ]]; then
  title="New version: ${package} version ${version}"
else
  title="New package: ${package} version ${version}"
fi

base="$(gh api "repos/${upstream}" --jq .default_branch)"
[[ "${base}" =~ ^[A-Za-z0-9._-]+$ ]] || fail "${upstream}'s default branch has a name this script does not accept."
# The commit builds on the fork's own newest commit. One on upstream's would bring the fork the
# workflow files upstream changed since, and GitHub refuses that branch to a token without the
# workflow scope. The pull request still shows only the manifests.
head="$(gh api "repos/${fork}/commits/HEAD" --jq .sha)"
[[ "${head}" =~ ^[0-9a-f]{40}$ ]] || fail "${fork}'s newest commit has an id this script does not accept."

# A branch an earlier failed run left is moved back, so the pull request carries one commit.
probe "repos/${fork}/git/ref/heads/${branch}" "the branch ${branch}"
if [[ "${found}" == 1 ]]; then
  gh api --method PATCH "repos/${fork}/git/refs/heads/${branch}" -f "sha=${head}" -F force=true > /dev/null
else
  gh api "repos/${fork}/git/refs" -f "ref=refs/heads/${branch}" -f "sha=${head}" > /dev/null
fi

request="$(mktemp)"
trap 'rm -f "${request}"' EXIT
additions='[]'
for file in "${files[@]}"; do
  additions="$(jq -c --arg path "${package_path}/${version}/$(basename "${file}")" \
    --rawfile content "${file}" \
    '. + [{path: $path, contents: ($content | @base64)}]' <<< "${additions}")"
done
jq -n --arg repository "${fork}" --arg branch "${branch}" --arg head "${head}" --arg headline "${title}" \
  --argjson additions "${additions}" \
  '{
    query: "mutation ($input: CreateCommitOnBranchInput!) { createCommitOnBranch(input: $input) { commit { oid } } }",
    variables: {input: {
      branch: {repositoryNameWithOwner: $repository, branchName: $branch},
      expectedHeadOid: $head,
      message: {headline: $headline},
      fileChanges: {additions: $additions}
    }}
  }' > "${request}"
# GitHub signs a commit made this way, and none made through its REST git endpoints.
commit="$(gh api graphql --input "${request}" --jq .data.createCommitOnBranch.commit.oid 2> /dev/null)" \
  || fail "GitHub did not make the commit on ${fork}."
[[ "${commit}" =~ ^[0-9a-f]{40}$ ]] || fail "GitHub made a commit with an id this script does not accept."
verified="$(gh api "repos/${fork}/commits/${commit}" --jq .commit.verification.verified)"
[[ "${verified}" == true ]] || fail "GitHub does not report the commit on ${fork} as verified."

# The boxes ticked are the two that hold: the caller has run winget validate on these files, and
# the pull request holds one manifest. The rest stay the author's to tick.
template="$(gh api -H 'Accept: application/vnd.github.raw+json' "repos/${upstream}/contents/.github/PULL_REQUEST_TEMPLATE.md")"
body="$(sed -E \
  -e 's/^- \[ \] (This PR only modifies one \(1\) manifest)/- [x] \1/' \
  -e 's/^- \[ \] (Validated manifest locally with `winget validate)/- [x] \1/' <<< "${template}")"
ticked="$(grep -c '^- \[x\] ' <<< "${body}" || true)"
if [[ "${ticked}" != 2 ]]; then
  echo "::warning::The pull request template changed, so not both boxes were ticked."
fi

number="$(gh api "repos/${upstream}/pulls" -f "title=${title}" -f "head=${login}:${branch}" -f "base=${base}" \
  -f "body=${body}" --jq .number)"
[[ "${number}" =~ ^[0-9]+$ ]] || fail "GitHub opened a pull request with a number this script does not accept."
echo "Opened pull request #${number} on ${upstream} for ${package} ${version}."

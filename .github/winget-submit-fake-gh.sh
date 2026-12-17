#!/usr/bin/env bash
#   FAKE_LOG        file that every call is appended to
#   FAKE_WRITES     file that every call that would change GitHub is appended to
#   FAKE_TEMPLATE   file served as winget-pkgs' pull request template
#   FAKE_FORK       1 when the token's account has a fork of winget-pkgs
#   FAKE_UPSTREAM   1 when winget-pkgs already holds the version
#   FAKE_OPEN       none, branch (a pull request on the version's branch) or search (one the
#                   search finds under another branch name)
#   FAKE_DECOY      1 to add an open pull request for a longer version, 1.2.30
#   FAKE_BRANCH     1 when the fork already has the version's branch
#   FAKE_VERSION    the version being submitted
set -euo pipefail

FAKE_LOG="${FAKE_LOG:?}" FAKE_WRITES="${FAKE_WRITES:?}" FAKE_TEMPLATE="${FAKE_TEMPLATE:?}"
FAKE_FORK="${FAKE_FORK:?}" FAKE_UPSTREAM="${FAKE_UPSTREAM:?}" FAKE_OPEN="${FAKE_OPEN:?}"
FAKE_DECOY="${FAKE_DECOY:?}" FAKE_BRANCH="${FAKE_BRANCH:?}" FAKE_VERSION="${FAKE_VERSION:?}"

printf -v head_id '%040d' 1
printf -v base_tree_id '%040d' 2
printf -v tree_id '%040d' 3
printf -v commit_id '%040d' 4

call="$*"
echo "gh ${call}" >> "${FAKE_LOG}"

not_found() {
  echo "gh: Not Found (HTTP 404)" >&2
  exit 1
}

write() {
  echo "gh ${call}" >> "${FAKE_WRITES}"
  while (($# > 0)); do
    if [[ "$1" == --input ]]; then
      jq -c '{base_tree, paths: [.tree[].path]}' "$2" >> "${FAKE_WRITES}"
    fi
    shift
  done
}

case "${call}" in
  "api user --jq .login") echo releaser ;;
  "api repos/releaser/winget-pkgs --jq "*)
    if [[ "${FAKE_FORK}" == 1 ]]; then echo microsoft/winget-pkgs; else not_found; fi
    ;;
  "api repos/microsoft/winget-pkgs/contents/manifests/a/Aureliolo/steamship/${FAKE_VERSION}")
    if [[ "${FAKE_UPSTREAM}" == 1 ]]; then echo '[]'; else not_found; fi
    ;;
  "api --method GET repos/microsoft/winget-pkgs/pulls "*)
    if [[ "${FAKE_OPEN}" == branch ]]; then echo 1; else echo 0; fi
    ;;
  "api --method GET search/issues "*)
    items=()
    if [[ "${FAKE_DECOY}" == 1 ]]; then
      items+=('{"title": "New version: Aureliolo.steamship version 1.2.30"}')
    fi
    if [[ "${FAKE_OPEN}" == search ]]; then
      items+=("{\"title\": \"Update: Aureliolo.steamship version ${FAKE_VERSION}\"}")
    fi
    joined="$(IFS=,; echo "${items[*]:-}")"
    echo "{\"items\": [${joined}]}"
    ;;
  "api repos/microsoft/winget-pkgs --jq .default_branch") echo master ;;
  "api repos/releaser/winget-pkgs/commits/HEAD --jq "*) echo "${head_id} ${base_tree_id}" ;;
  "api repos/releaser/winget-pkgs/git/trees "*)
    write "$@"
    echo "${tree_id}"
    ;;
  "api repos/releaser/winget-pkgs/git/commits "*)
    write "$@"
    echo "${commit_id}"
    ;;
  "api repos/releaser/winget-pkgs/git/ref/heads/Aureliolo.steamship-${FAKE_VERSION}")
    if [[ "${FAKE_BRANCH}" == 1 ]]; then echo '{}'; else not_found; fi
    ;;
  "api --method PATCH repos/releaser/winget-pkgs/git/refs/heads/"*) write "$@" ;;
  "api repos/releaser/winget-pkgs/git/refs "*) write "$@" ;;
  "api -H Accept: application/vnd.github.raw+json repos/microsoft/winget-pkgs/contents/.github/PULL_REQUEST_TEMPLATE.md")
    cat "${FAKE_TEMPLATE}"
    ;;
  "api repos/microsoft/winget-pkgs/pulls "*)
    write "$@"
    echo 42
    ;;
  *)
    echo "The fake gh has no answer for: gh ${call}" >&2
    exit 99
    ;;
esac

#!/usr/bin/env bash
#   .github/mcpb-test.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pack="${MCPB_SH:-${here}/mcpb.sh}"
publish="${MCP_PUBLISH_SH:-${here}/mcp-publish.sh}"
release="${RELEASE_YML:-${here}/workflows/release.yml}"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
failures=0

fail() {
  echo "FAIL: $*" >&2
  failures=$((failures + 1))
}

mkdir -p "${work}/bin" "${work}/archives"
# shellcheck disable=SC2016 # The fakes' own variables, expanded when they run.
{
  printf '#!/usr/bin/env bash\nshift 2\nout="$1"\nshift\ncat "$@" > "${out}"\n' > "${work}/bin/lipo"
  printf '#!/usr/bin/env bash\n:\n' > "${work}/bin/sleep"
  cat > "${work}/bin/curl" << 'FAKE'
#!/usr/bin/env bash
while [[ $# -gt 0 ]]; do
  if [[ "$1" == -o ]]; then out="$2"; fi
  shift
done
read -r status < "${FAKE_ANSWERS}"
if [[ "$(wc -l < "${FAKE_ANSWERS}")" -gt 1 ]]; then sed -i 1d "${FAKE_ANSWERS}"; fi
case "${status}" in
  listed) jq -n --slurpfile server "${FAKE_SERVER}" '{server: $server[0]}' > "${out}"; printf 200 ;;
  other) jq -n --slurpfile server "${FAKE_SERVER}" '{server: ($server[0] | .title = "x")}' > "${out}"; printf 200 ;;
  *) : > "${out}"; printf '%s' "${status}" ;;
esac
FAKE
  cat > "${work}/bin/publisher" << 'FAKE'
#!/usr/bin/env bash
echo "$1" >> "${FAKE_CALLS}"
if [[ "$1" == "${FAKE_FAILS:-}" && "$(grep -c "^$1\$" "${FAKE_CALLS}")" -le "${FAKE_TIMES:-99}" ]]; then exit 1; fi
FAKE
}
chmod +x "${work}/bin/"*
export PATH="${work}/bin:${PATH}"

version=9.8.7
for target in x86_64-linux-musl x86_64-pc-windows-msvc x86_64-apple-darwin aarch64-apple-darwin; do
  name="steamship-${version}-${target}"
  folder="${work}/build/${name}"
  mkdir -p "${folder}"
  files=(steamship LICENSE-APACHE LICENSE-MIT)
  if [[ "${target}" == *windows* ]]; then
    files=(steamship.exe conpty.dll OpenConsole.exe LICENSE-CONPTY)
  fi
  for file in "${files[@]}"; do
    echo "${target} ${file}" > "${folder}/${file}"
  done
  if [[ "${target}" == *windows* ]]; then
    archive="${name}.zip"
    (cd "${work}/build" && zip -qrX "${work}/archives/${archive}" "${name}")
  else
    archive="${name}.tar.gz"
    tar -czf "${work}/archives/${archive}" -C "${work}/build" "${name}"
  fi
  (cd "${work}/archives" && shasum -a 256 "${archive}" > "${archive}.sha256")
done

a_bundle_holds_the_release_programs_and_its_server_json_names_it() {
  bash "${pack}" "${version}" "${work}/archives" "${work}/out" publish publish > /dev/null 2>&1 || {
    fail "packing failed"
    return
  }
  unzip -q "${work}/out/steamship-${version}.mcpb" -d "${work}/unpacked"
  local names
  names="$(unzip -Z1 "${work}/out/steamship-${version}.mcpb")"
  # mcpb's unpacker writes a folder's own entry as a file and then fails.
  if grep -q '/$' <<< "${names}"; then
    fail "the bundle has entries for folders"
  fi
  local file
  for file in steamship.exe conpty.dll OpenConsole.exe LICENSE-CONPTY; do
    cmp -s "${work}/unpacked/server/win32/${file}" "${work}/build/steamship-${version}-x86_64-pc-windows-msvc/${file}" \
      || fail "server/win32/${file} is not the release's"
  done
  cmp -s "${work}/unpacked/server/linux/steamship" "${work}/build/steamship-${version}-x86_64-linux-musl/steamship" \
    || fail "the Linux program is not the release's"
  local digest
  digest="$(shasum -a 256 "${work}/out/steamship-${version}.mcpb")"
  jq -e --arg digest "${digest%% *}" --arg version "${version}" '
    .version == $version and (.packages | length) == 3 and .packages[0].fileSha256 == $digest
    and .packages[0].identifier == "https://github.com/Aureliolo/steamship/releases/download/v\($version)/steamship-\($version).mcpb"
    and .packages[1].version == $version
    and (.packages[2] | .registryType == "npm" and .identifier == "@aureliolo/steamship" and .version == $version
      and .runtimeHint == "npx" and .packageArguments[0].value == "mcp")' "${work}/out/server.json" > /dev/null \
    || fail "server.json does not name the bundle, the crate and the npm package"
}

a_release_without_either_registry_lists_the_bundle_alone() {
  bash "${pack}" "${version}" "${work}/archives" "${work}/no-crates" "" "" > /dev/null 2>&1
  jq -e '[.packages[].registryType] == ["mcpb"]' "${work}/no-crates/server.json" > /dev/null \
    || fail "server.json names a package that is not published"
}

a_release_on_npm_alone_lists_no_crate() {
  bash "${pack}" "${version}" "${work}/archives" "${work}/npm-alone" "" publish > /dev/null 2>&1
  jq -e '[.packages[].registryType] == ["mcpb", "npm"]' "${work}/npm-alone/server.json" > /dev/null \
    || fail "server.json does not list npm without the crate"
}

an_archive_that_differs_from_its_checksum_is_not_packed() {
  cp -R "${work}/archives" "${work}/tampered"
  local archive="steamship-${version}-x86_64-linux-musl.tar.gz"
  echo "0000000000000000000000000000000000000000000000000000000000000000  ${archive}" \
    > "${work}/tampered/${archive}.sha256"
  if bash "${pack}" "${version}" "${work}/tampered" "${work}/refused" publish publish > /dev/null 2>&1; then
    fail "a tampered archive was packed"
  fi
}

# run_publish <expected exit> <expected publisher calls> <registry answers>...
run_publish() {
  local want="$1" calls="$2" status=0
  shift 2
  printf '%s\n' "$@" > "${work}/answers"
  : > "${work}/calls"
  FAKE_ANSWERS="${work}/answers" FAKE_CALLS="${work}/calls" FAKE_SERVER="${work}/out/server.json" \
    bash "${publish}" "${work}/out/server.json" "${work}/bin/publisher" > /dev/null 2>&1 || status=$?
  local made
  made="$(tr '\n' ' ' < "${work}/calls")"
  [[ "${status}" == "${want}" ]] || fail "${FUNCNAME[1]}: exit ${status}, not ${want}"
  [[ "${made% }" == "${calls}" ]] || fail "${FUNCNAME[1]}: called '${made% }', not '${calls}'"
}

a_new_version_is_published_and_read_back() {
  run_publish 0 "validate login publish" 404 listed
}

a_version_already_listed_and_equal_is_left_alone() {
  run_publish 0 "" listed
}

a_version_listed_with_other_content_fails_without_publishing() {
  run_publish 1 "" other listed
}

a_registry_that_does_not_answer_is_not_published_to() {
  run_publish 0 "" 503 listed
}

a_refused_entry_is_never_sent() {
  FAKE_FAILS=validate run_publish 1 "validate validate validate validate validate validate validate validate validate validate" 404
}

a_failed_publish_is_tried_again_with_a_new_login() {
  FAKE_FAILS=publish FAKE_TIMES=1 run_publish 0 "validate login publish validate login publish" 404 404 listed
}

a_publish_the_registry_never_lists_fails() {
  run_publish 1 "validate login publish" 404
}

the_registry_job_waits_for_npm_while_it_publishes() {
  local job
  job="$(sed -n '/^  registry:/,/^    steps:/p' "${release}")"
  local line
  for line in "(vars.NPM_REGISTRY != 'publish' || needs.npm.result == 'success')" 'needs: [publish, crates, npm]'; do
    grep -qF -- "${line}" <<< "${job}" || fail "the registry job does not ask ${line}"
  done
}

the_registry_job_runs_after_a_skipped_crate_and_not_after_a_failed_one() {
  local job
  job="$(sed -n '/^  registry:/,/^    steps:/p' "${release}")"
  local line
  for line in '!cancelled()' "vars.MCP_REGISTRY == 'publish'" "needs.publish.result == 'success'" \
    "(needs.crates.result == 'success' || needs.crates.result == 'skipped')"; do
    grep -qF -- "${line}" <<< "${job}" || fail "the registry job does not ask ${line}"
  done
}

a_bundle_holds_the_release_programs_and_its_server_json_names_it
a_release_without_either_registry_lists_the_bundle_alone
a_release_on_npm_alone_lists_no_crate
an_archive_that_differs_from_its_checksum_is_not_packed
a_new_version_is_published_and_read_back
a_version_already_listed_and_equal_is_left_alone
a_version_listed_with_other_content_fails_without_publishing
a_registry_that_does_not_answer_is_not_published_to
a_refused_entry_is_never_sent
a_failed_publish_is_tried_again_with_a_new_login
a_publish_the_registry_never_lists_fails
the_registry_job_runs_after_a_skipped_crate_and_not_after_a_failed_one
the_registry_job_waits_for_npm_while_it_publishes

if ((failures > 0)); then
  echo "${failures} failed." >&2
  exit 1
fi
echo "All passed."

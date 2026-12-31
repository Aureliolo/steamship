#!/usr/bin/env bash
#   .github/npm-test.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pack="${NPM_SH:-${here}/npm.sh}"
publish="${NPM_PUBLISH_SH:-${here}/npm-publish.sh}"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
failures=0

fail() {
  echo "FAIL: $*" >&2
  failures=$((failures + 1))
}

version=9.8.7
system="$(node -p 'process.platform + "-" + process.arch')"
node="$(node -p 'process.execPath')"
if command -v cygpath > /dev/null; then
  node="$(cygpath -u "${node}")"
fi

# Node stands in for the host's steamship, so what reaches it can be read back.
mkdir -p "${work}/archives"
for target in x86_64-linux-musl x86_64-pc-windows-msvc aarch64-pc-windows-msvc x86_64-apple-darwin \
  aarch64-apple-darwin; do
  case "${target}" in
    x86_64-linux-musl) of=linux-x64 ;;
    x86_64-pc-windows-msvc) of=win32-x64 ;;
    aarch64-pc-windows-msvc) of=win32-arm64 ;;
    x86_64-apple-darwin) of=darwin-x64 ;;
    *) of=darwin-arm64 ;;
  esac
  name="steamship-${version}-${target}"
  folder="${work}/build/${name}"
  mkdir -p "${folder}"
  program=steamship
  files=(LICENSE-APACHE LICENSE-MIT)
  if [[ "${target}" == *windows* ]]; then
    program=steamship.exe
    files+=(conpty.dll OpenConsole.exe LICENSE-CONPTY)
  fi
  for file in "${program}" "${files[@]}"; do
    echo "${target} ${file}" > "${folder}/${file}"
  done
  if [[ "${of}" == "${system}" ]]; then
    cp "${node}" "${folder}/${program}"
  fi
  if [[ "${target}" == *windows* ]]; then
    archive="${name}.zip"
    if command -v zip > /dev/null; then
      (cd "${work}/build" && zip -qrX "${work}/archives/${archive}" "${name}")
    else
      (cd "${work}/build" && "${SYSTEMROOT:?}/System32/tar.exe" -a -cf "../archives/${archive}" "${name}")
    fi
  else
    archive="${name}.tar.gz"
    tar -czf "${work}/archives/${archive}" -C "${work}/build" "${name}"
  fi
  (cd "${work}/archives" && sha256sum "${archive}" > "${archive}.sha256")
done
if ! command -v unzip > /dev/null; then
  mkdir -p "${work}/shim"
  # shellcheck disable=SC2016 # The shim's own variables, expanded when it runs.
  printf '#!/usr/bin/env bash\nexec "${SYSTEMROOT:?}/System32/tar.exe" -xf "$2" -C "$4"\n' > "${work}/shim/unzip"
  chmod +x "${work}/shim/unzip"
  export PATH="${work}/shim:${PATH}"
fi

native="${work}"
if command -v cygpath > /dev/null; then
  native="$(cygpath -m "${work}")"
fi

a_package_per_system_holds_the_release_files() {
  bash "${pack}" "${version}" "${work}/archives" "${work}/out" > /dev/null 2>&1 || {
    fail "packing failed"
    return
  }
  local pair of target file unpacked
  for pair in linux-x64:x86_64-linux-musl win32-x64:x86_64-pc-windows-msvc \
    win32-arm64:aarch64-pc-windows-msvc darwin-arm64:aarch64-apple-darwin darwin-x64:x86_64-apple-darwin; do
    of="${pair%:*}"
    target="${pair#*:}"
    unpacked="${work}/unpacked/${of}"
    mkdir -p "${unpacked}"
    tar -xzf "${work}/out/aureliolo-steamship-${of}-${version}.tgz" -C "${unpacked}"
    local wanted=(bin/steamship LICENSE-APACHE LICENSE-MIT)
    if [[ "${of}" == win32-* ]]; then
      wanted=(bin/steamship.exe bin/conpty.dll bin/OpenConsole.exe LICENSE-CONPTY LICENSE-APACHE LICENSE-MIT)
    fi
    for file in "${wanted[@]}"; do
      cmp -s "${unpacked}/package/${file}" "${work}/build/steamship-${version}-${target}/${file##*/}" \
        || fail "${of}: ${file} is not the release's"
    done
    jq -e --arg os "${of%-*}" --arg cpu "${of#*-}" --arg version "${version}" \
      '.os == [$os] and .cpu == [$cpu] and .version == $version and (has("scripts") | not)' \
      "${unpacked}/package/package.json" > /dev/null || fail "${of}: package.json does not name its system"
  done
  mkdir -p "${work}/unpacked/main"
  tar -xzf "${work}/out/aureliolo-steamship-${version}.tgz" -C "${work}/unpacked/main"
  jq -e --arg version "${version}" --slurpfile server "${here}/mcpb/server.json" '
    .version == $version and .mcpName == $server[0].name and (has("scripts") | not)
    and (.optionalDependencies | length == 5 and all(. == $version))' \
    "${work}/unpacked/main/package/package.json" > /dev/null || fail "the main package does not pin the others"
}

an_archive_that_differs_from_its_checksum_is_not_packed() {
  cp -R "${work}/archives" "${work}/tampered"
  local archive="steamship-${version}-x86_64-apple-darwin.tar.gz"
  echo "0000000000000000000000000000000000000000000000000000000000000000  ${archive}" \
    > "${work}/tampered/${archive}.sha256"
  if bash "${pack}" "${version}" "${work}/tampered" "${work}/refused" > /dev/null 2>&1; then
    fail "a tampered archive was packed"
  fi
}

# install <folder> <package file>...
install() {
  local prefix="$1"
  shift
  local files=() file
  for file in "$@"; do
    files+=("${native}/out/${file}")
  done
  (cd "${work}" && npm install --global --prefix "${prefix}" --cache "${work}/cache" --offline \
    --no-audit --no-fund "${files[@]}" > /dev/null 2>&1) || fail "npm could not install $*"
  launcher="${prefix}/bin/steamship"
  if [[ "${system}" == win32-* ]]; then
    launcher="${prefix}/steamship"
  fi
}

the_launcher_passes_arguments_streams_and_the_exit_code_through() {
  install "${work}/both" "aureliolo-steamship-${version}.tgz" "aureliolo-steamship-${system}-${version}.tgz"
  printf 'a\0b\r\n\377{"last": "no newline"}' > "${work}/sent"
  local status=0
  "${launcher}" -e '
    process.stdout.write(process.argv.slice(1).join("|") + "\n");
    process.stderr.write("to stderr");
    process.stdin.pipe(process.stdout);
    process.exitCode = 7;
  ' -- "two words" 'a "quote"' --flag < "${work}/sent" > "${work}/got" 2> "${work}/errors" || status=$?
  [[ "${status}" == 7 ]] || fail "the exit code became ${status}"
  { printf 'two words|a "quote"|--flag\n'; cat "${work}/sent"; } > "${work}/wanted"
  cmp -s "${work}/got" "${work}/wanted" || fail "arguments or stdin did not reach the program byte for byte"
  [[ "$(< "${work}/errors")" == "to stderr" ]] || fail "stderr was changed"
}

a_system_without_a_package_is_named() {
  echo "Object.defineProperty(process, 'arch', { value: 'mips' });" > "${work}/mips.js"
  local status=0
  NODE_OPTIONS="--require ${native}/mips.js" "${launcher}" --version > /dev/null \
    2> "${work}/errors" || status=$?
  [[ "${status}" == 1 ]] || fail "an unsupported system exited ${status}"
  grep -qF "no program for ${system%-*} mips." "${work}/errors" || fail "the unsupported system is not named"
  grep -qF "cargo install --locked steamship" "${work}/errors" || fail "nothing says what to do"
}

a_missing_system_package_is_named() {
  install "${work}/alone" "aureliolo-steamship-${version}.tgz"
  local status=0
  "${launcher}" --version > /dev/null 2> "${work}/errors" || status=$?
  [[ "${status}" == 1 ]] || fail "a missing package exited ${status}"
  grep -qF "@aureliolo/steamship-${system}, which holds the program for ${system%-*} ${system#*-}" \
    "${work}/errors" || fail "the missing package is not named"
  grep -qF -- "--omit=optional" "${work}/errors" || fail "nothing says what to do"
}

# signalled <signal> <node options>: the program records what it is sent, one signal a line.
signalled() {
  : > "${work}/seen"
  rm -f "${work}/ready"
  SEEN="${work}/seen" READY="${work}/ready" NODE_OPTIONS="$2" "${launcher}" -e '
    const fs = require("node:fs");
    for (const signal of ["SIGINT", "SIGHUP", "SIGTERM"]) {
      process.on(signal, () => {
        fs.appendFileSync(process.env.SEEN, signal + "\n");
        process.exit(3);
      });
    }
    fs.writeFileSync(process.env.READY, "");
    setTimeout(() => process.exit(4), 2000);
  ' < /dev/null > /dev/null 2>&1 &
  local started=$!
  for _ in {1..100}; do
    [[ ! -f "${work}/ready" ]] || break
    sleep 0.1
  done
  kill -s "$1" "${started}"
  ended=0
  wait "${started}" || ended=$?
}

a_signal_sent_to_the_launcher_reaches_the_program() {
  install "${work}/signals" "aureliolo-steamship-${version}.tgz" "aureliolo-steamship-${system}-${version}.tgz"
  local signal
  for signal in INT HUP TERM; do
    signalled "${signal}" ""
    [[ "$(< "${work}/seen")" == "SIG${signal}" && "${ended}" == 3 ]] \
      || fail "SIG${signal}: the program saw '$(< "${work}/seen")' and the launcher exited ${ended}"
  done
}

at_a_terminal_only_sigterm_is_passed_on() {
  echo "require('node:tty').isatty = () => true;" > "${work}/terminal.js"
  signalled INT "--require ${work}/terminal.js"
  [[ ! -s "${work}/seen" && "${ended}" == 4 ]] || fail "SIGINT reached the program a second time"
  signalled TERM "--require ${work}/terminal.js"
  [[ "$(< "${work}/seen")" == SIGTERM ]] || fail "SIGTERM did not reach the program"
}

a_program_ended_by_a_signal_ends_the_launcher_the_same_way() {
  local status=0
  "${launcher}" -e 'process.kill(process.pid, "SIGTERM")' > /dev/null 2>&1 || status=$?
  [[ "${status}" == 143 ]] || fail "a program ended by SIGTERM left exit ${status}"
}

mkdir -p "${work}/bin"
# shellcheck disable=SC2016 # The fakes' own variables, expanded when they run.
{
  cat > "${work}/bin/curl" << 'FAKE'
#!/usr/bin/env bash
url="${!#}"
if [[ "${url}" == *.tgz ]]; then
  name="${url##*/}"
  name="${name%-*}"
else
  name="${url%/*}"
  name="${name##*%2f}"
fi
status="${FAKE_STATUS:-404}"
if grep -qx "${name}" "${FAKE_LISTED}"; then
  status=200
elif [[ -n "${FAKE_NEVER:-}" && "${url}" == *"${FAKE_NEVER}" ]]; then
  status=404
elif published="$(grep -m 1 -- "/aureliolo-${name}-[0-9]" "${FAKE_CALLS}")"; then
  if (($(wc -l < "${FAKE_SLEEPS}") - ${published##* } >= ${FAKE_LAG:-0})); then status=200; fi
fi
printf '%s' "${status}"
FAKE
  cat > "${work}/bin/npm" << 'FAKE'
#!/usr/bin/env bash
echo "$* $(($(wc -l < "${FAKE_SLEEPS}")))" >> "${FAKE_CALLS}"
FAKE
  cat > "${work}/clock.sh" << 'FAKE'
sleep() {
  SECONDS=$((SECONDS + $1))
  echo "$1" >> "${FAKE_SLEEPS}"
}
FAKE
}
chmod +x "${work}/bin/"*

# run_publish <expected exit> <expected packages> <listed packages>...
run_publish() {
  local want="$1" packages="$2" status=0
  shift 2
  printf '%s\n' "$@" > "${work}/listed"
  : > "${work}/calls"
  : > "${work}/sleeps"
  PATH="${work}/bin:${PATH}" FAKE_LISTED="${work}/listed" FAKE_CALLS="${work}/calls" \
    FAKE_SLEEPS="${work}/sleeps" BASH_ENV="${work}/clock.sh" \
    bash "${publish}" "${version}" "${work}/out" > /dev/null 2> "${work}/errors" || status=$?
  local made
  made="$(sed -E "s/^publish .*aureliolo-(.*)-${version}.tgz --access public --provenance [0-9]+$/\1/" "${work}/calls" | tr '\n' ' ')"
  [[ "${status}" == "${want}" ]] || fail "${FUNCNAME[1]}: exit ${status}, not ${want}"
  [[ "${made% }" == "${packages}" ]] || fail "${FUNCNAME[1]}: published '${made% }', not '${packages}'"
}

all="steamship-linux-x64 steamship-win32-x64 steamship-win32-arm64 steamship-darwin-arm64 steamship-darwin-x64 steamship"

a_new_version_is_published_with_the_main_package_last() {
  run_publish 0 "${all}" none
}

a_version_already_published_passes() {
  # shellcheck disable=SC2086 # One argument a package.
  run_publish 0 "" ${all}
}

a_run_again_publishes_what_is_missing() {
  run_publish 0 "steamship-darwin-x64 steamship" steamship-linux-x64 steamship-win32-x64 \
    steamship-win32-arm64 steamship-darwin-arm64
}

the_main_package_waits_until_npm_serves_the_others() {
  FAKE_LAG=3 run_publish 0 "${all}" none
  grep -q -- "/aureliolo-steamship-${version}.tgz .* 3$" "${work}/calls" \
    || fail "the main package was published before npm served the others"
  local polls
  polls="$(($(wc -l < "${work}/sleeps")))"
  ((polls == 6)) || fail "the script ended before npm served the main package"
}

a_package_npm_never_serves_is_named_and_the_main_one_held_back() {
  local missing="steamship-win32-x64/-/steamship-win32-x64-${version}.tgz"
  FAKE_NEVER="${missing}" run_publish 1 "${all% steamship}" none
  grep -qF "${missing}" "${work}/errors" || fail "the missing file is not named"
  grep -qF "Re-running this job is safe" "${work}/errors" || fail "nothing says what to do"
  local polls
  polls="$(($(wc -l < "${work}/sleeps")))"
  ((polls > 30 && polls <= 120)) || fail "the wait ended after ${polls} polls"
}

a_main_package_npm_never_serves_fails_the_publishing() {
  FAKE_NEVER="%2fsteamship/${version}" run_publish 1 "${all}" none
  grep -qF "%2fsteamship/${version}" "${work}/errors" || fail "the main package is not named"
}

a_registry_that_does_not_answer_is_not_published_to() {
  FAKE_STATUS=503 run_publish 1 "" none
}

a_missing_package_stops_the_publishing_before_it_starts() {
  mv "${work}/out/aureliolo-steamship-${version}.tgz" "${work}/held.tgz"
  run_publish 1 "" none
  mv "${work}/held.tgz" "${work}/out/aureliolo-steamship-${version}.tgz"
}

a_package_per_system_holds_the_release_files
an_archive_that_differs_from_its_checksum_is_not_packed
the_launcher_passes_arguments_streams_and_the_exit_code_through
a_system_without_a_package_is_named
a_missing_system_package_is_named
if [[ "${system}" != win32-* ]]; then
  a_signal_sent_to_the_launcher_reaches_the_program
  at_a_terminal_only_sigterm_is_passed_on
  a_program_ended_by_a_signal_ends_the_launcher_the_same_way
fi
a_new_version_is_published_with_the_main_package_last
a_version_already_published_passes
a_run_again_publishes_what_is_missing
the_main_package_waits_until_npm_serves_the_others
a_package_npm_never_serves_is_named_and_the_main_one_held_back
a_main_package_npm_never_serves_fails_the_publishing
a_registry_that_does_not_answer_is_not_published_to
a_missing_package_stops_the_publishing_before_it_starts

if ((failures > 0)); then
  echo "${failures} failed." >&2
  exit 1
fi
echo "All passed."

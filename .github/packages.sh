#!/usr/bin/env bash
#   .github/packages.sh <version> <folder with the .sha256 files> <folder to write into> [<release's JSON>]
# The JSON is what `gh release view --json body,publishedAt` prints. It gives the winget manifests
# their release date and notes.
set -euo pipefail

if [[ $# -lt 3 || $# -gt 4 ]]; then
  echo "usage: $0 <version> <folder with the .sha256 files> <folder to write into> [<release's JSON>]" >&2
  exit 2
fi
version="$1"
sums="$2"
out="$3"
release="${4:-}"

if [[ ! "${version}" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "${version} is not a version of three numbers." >&2
  exit 2
fi

repository="https://github.com/Aureliolo/steamship"
download="${repository}/releases/download/v${version}"

archive_of() {
  local found=("${sums}/steamship-${version}-"*"$1.sha256")
  if [[ ${#found[@]} -ne 1 || ! -f "${found[0]}" ]]; then
    echo "${sums} holds no single checksum for an archive ending in $1." >&2
    exit 1
  fi
  basename "${found[0]}" .sha256
}

hash_of() {
  local file="${sums}/$1.sha256"
  local hash name
  read -r hash name < "${file}"
  if [[ ! "${hash}" =~ ^[0-9a-f]{64}$ || "${name#\*}" != "$1" ]]; then
    echo "${file} does not hold the SHA-256 of $1." >&2
    exit 1
  fi
  printf '%s' "${hash}"
}

macos_arm_archive="$(archive_of aarch64-apple-darwin.tar.gz)"
macos_intel_archive="$(archive_of x86_64-apple-darwin.tar.gz)"
linux_archive="$(archive_of linux-musl.tar.gz)"
windows_archive="$(archive_of x86_64-pc-windows-msvc.zip)"
windows_arm_archive="$(archive_of aarch64-pc-windows-msvc.zip)"
macos_arm="$(hash_of "${macos_arm_archive}")"
macos_intel="$(hash_of "${macos_intel_archive}")"
linux="$(hash_of "${linux_archive}")"
windows="$(hash_of "${windows_archive}")"
windows_arm="$(hash_of "${windows_arm_archive}")"

release_date=""
release_notes=""
if [[ -n "${release}" ]]; then
  released="$(jq --binary -r '.publishedAt // "" | split("T")[0] // ""' "${release}")"
  if [[ ! "${released}" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]; then
    echo "${release} does not say when ${version} was published." >&2
    exit 1
  fi
  # winget refuses release notes of more than 10,000 characters.
  changes="$(jq --binary -r '
    (.body | gsub("\r"; "") | split("\n## Changes\n")[1] // "" | split("\n## ")[0] // "" | split("\n")
      | map(select(startswith("- ")) | gsub("[\\p{Cc}\\p{Zl}\\p{Zp}]"; " ") | "  " + .)) as $lines
    | reduce $lines[] as $line ({kept: [], size: 0};
        .size += ($line | length) + 1 | if .size <= 9900 then .kept += [$line] else . end)
    | .kept + (if .size > 9900 then ["  - The rest is on the release page."] else [] end)
    | .[]' "${release}")"
  if [[ -z "${changes}" ]]; then
    echo "${release} lists no changes under a Changes heading." >&2
    exit 1
  fi
  release_date=$'\n'"ReleaseDate: ${released}"
  release_notes=$'\n'"ReleaseNotes: |-"$'\n'"${changes}"
fi

mkdir -p "${out}/Formula" "${out}/bucket" "${out}/winget"

cat > "${out}/Formula/steamship.rb" << FORMULA
# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with steamcmd, from a terminal, CI or AI app (MCP)"
  homepage "${repository}"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "${download}/${macos_arm_archive}"
      sha256 "${macos_arm}"
    end
    on_intel do
      url "${download}/${macos_intel_archive}"
      sha256 "${macos_intel}"
    end
  end

  on_linux do
    on_intel do
      url "${download}/${linux_archive}"
      sha256 "${linux}"
    end
  end

  def install
    bin.install "steamship"
    man1.install Dir["man/*.1"]
    bash_completion.install "completions/steamship.bash" => "steamship"
    zsh_completion.install "completions/_steamship"
    fish_completion.install "completions/steamship.fish"
  end

  test do
    assert_equal "steamship #{version}", shell_output("#{bin}/steamship --version").strip
  end
end
FORMULA

jq -n \
  --arg version "${version}" \
  --arg homepage "${repository}" \
  --arg download "${download}" \
  --arg next_download "${repository}/releases/download/v\$version" \
  --arg x64 "${windows_archive%.zip}" \
  --arg x64_hash "${windows}" \
  --arg arm64 "${windows_arm_archive%.zip}" \
  --arg arm64_hash "${windows_arm}" \
  '
  def later: split($version) | join("$version");
  def now(folder; hash): {url: "\($download)/\(folder).zip", hash: hash, extract_dir: folder};
  def next(folder): {
    url: "\($next_download)/\(folder | later).zip",
    hash: {url: "$url.sha256"},
    extract_dir: (folder | later)
  };
  {
    version: $version,
    description: "Uploads your game'"'"'s builds to Steam with Valve'"'"'s steamcmd, from your terminal, CI or an AI app (MCP).",
    homepage: $homepage,
    license: "MIT|Apache-2.0",
    architecture: {"64bit": now($x64; $x64_hash), arm64: now($arm64; $arm64_hash)},
    bin: "steamship.exe",
    checkver: "github",
    autoupdate: {architecture: {"64bit": next($x64), arm64: next($arm64)}}
  }' > "${out}/bucket/steamship.json"

# Written whole rather than raised with `wingetcreate update`, which carries only the installers
# the last version had and cannot add one for a new architecture.
winget_installer() {
  local architecture="$1" archive="$2" hash="$3"
  cat << INSTALLER
- Architecture: ${architecture}
  InstallerUrl: ${download}/${archive}
  InstallerSha256: ${hash^^}
  NestedInstallerFiles:
  - RelativeFilePath: ${archive%.zip}\\steamship.exe
    PortableCommandAlias: steamship
INSTALLER
}

# winget-pkgs refuses a submission whose manifest version it has deprecated, so this stays at the
# newest folder in microsoft/winget-cli's schemas/JSON/manifests.
manifest_version=1.28.0
schema="https://aka.ms/winget-manifest"
x64_installer="$(winget_installer x64 "${windows_archive}" "${windows}")"
arm64_installer="$(winget_installer arm64 "${windows_arm_archive}" "${windows_arm}")"

cat > "${out}/winget/Aureliolo.steamship.yaml" << VERSION
# yaml-language-server: \$schema=${schema}.version.${manifest_version}.schema.json

PackageIdentifier: Aureliolo.steamship
PackageVersion: ${version}
DefaultLocale: en-GB
ManifestType: version
ManifestVersion: ${manifest_version}
VERSION

cat > "${out}/winget/Aureliolo.steamship.installer.yaml" << INSTALLER
# yaml-language-server: \$schema=${schema}.installer.${manifest_version}.schema.json

PackageIdentifier: Aureliolo.steamship
PackageVersion: ${version}
InstallerType: zip
NestedInstallerType: portable${release_date}
Installers:
${x64_installer}
${arm64_installer}
ManifestType: installer
ManifestVersion: ${manifest_version}
INSTALLER

cat > "${out}/winget/Aureliolo.steamship.locale.en-GB.yaml" << LOCALE
# yaml-language-server: \$schema=${schema}.defaultLocale.${manifest_version}.schema.json

PackageIdentifier: Aureliolo.steamship
PackageVersion: ${version}
PackageLocale: en-GB
Publisher: Aurelio Amoroso
PublisherUrl: https://github.com/Aureliolo
PublisherSupportUrl: ${repository}/issues
PackageName: steamship
PackageUrl: ${repository}
License: MIT OR Apache-2.0
LicenseUrl: ${repository}#licence
ShortDescription: Uploads your game's builds to Steam with Valve's steamcmd, from your terminal, CI or an AI app (MCP). Scripts and files are checked before anything is sent.
Description: steamship checks your app_build and depot_build scripts and the files they name before anything is sent to Steam. It then runs Valve's own steamcmd, pinned and verified, and reports the BuildID or the reason the upload failed. Run it yourself, from CI, or let an AI app run it through its MCP server, steamship mcp. It never saves your Steam password.
Moniker: steamship
Tags:
- gamedev
- mcp
- steam
- steamcmd
- steamworks
- upload${release_notes}
ReleaseNotesUrl: ${repository}/releases/tag/v${version}
ManifestType: defaultLocale
ManifestVersion: ${manifest_version}
LOCALE

#!/usr/bin/env bash
#   .github/linux-packages.sh <version> <Linux archive> <folder to write into>
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <version> <Linux archive> <folder to write into>" >&2
  exit 2
fi
version="$1"
archive="$2"
out="$3"

if [[ ! "${version}" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "${version} is not a version of three numbers." >&2
  exit 2
fi

here="$(realpath "$(dirname "$0")")"
mkdir -p "${out}"
out="$(realpath "${out}")"
repository="https://github.com/Aureliolo/steamship"
maintainer="Aurelio Amoroso <19254254+Aureliolo@users.noreply.github.com>"
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(date +%s)}"

stage="$(mktemp -d)"
trap 'rm -rf "${stage}"' EXIT
tar -xzf "${archive}" -C "${stage}"
folder="${stage}/$(basename "${archive}" .tar.gz)"
if [[ ! -x "${folder}/steamship" ]]; then
  echo "${archive} holds no steamship program in $(basename "${folder}")." >&2
  exit 1
fi

gzip -9n "${folder}"/man/*.1

# Lintian refuses a changelog line over 80 characters, so the version is said once, in the link.
changed="$(date -u -d "@${SOURCE_DATE_EPOCH}" +%Y-%m-%dT%H:%M:%SZ)"
cat > "${folder}/changelog.yml" << CHANGELOG
- semver: ${version}-1
  date: ${changed}
  packager: ${maintainer}
  deb:
    urgency: medium
    distributions:
      - unstable
  changes:
    - note: "Notes: ${repository}/releases/tag/v${version}"
CHANGELOG

# Apache-2.0 is among the licences every Debian system carries. MIT is not, so its text is given.
holder="$(grep -m1 '^Copyright (c) ' "${folder}/LICENSE-MIT")"
mit="$(sed -e 's/^$/./' -e 's/^/ /' "${folder}/LICENSE-MIT")"
cat > "${folder}/copyright" << COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: steamship
Upstream-Contact: ${repository}/issues
Source: ${repository}

Files: *
Copyright: ${holder#Copyright (c) }
License: MIT or Apache-2.0

License: MIT
${mit}

License: Apache-2.0
 On Debian systems, the full text of the Apache License, Version 2.0, is in
 /usr/share/common-licenses/Apache-2.0.
COPYRIGHT

cp "${here}/lintian-overrides" "${folder}/lintian-overrides"

config="${folder}/nfpm.yaml"
cp "${here}/nfpm.yaml" "${config}"
for page in "${folder}"/man/*.1.gz; do
  page="$(basename "${page}")"
  printf '%s\n' \
    "  - src: man/${page}" \
    "    dst: /usr/share/man/man1/${page}" \
    "    packager: rpm" \
    "    type: doc" \
    "    file_info:" \
    "      mode: 0644" >> "${config}"
done

for packager in deb rpm; do
  (cd "${folder}" && VERSION="${version}" \
    nfpm package --config "${config}" --packager "${packager}" --target "${out}/")
done

for package in "${out}/steamship_${version}-1_amd64.deb" "${out}/steamship-${version}-1.x86_64.rpm"; do
  if [[ ! -f "${package}" ]]; then
    echo "nFPM wrote no $(basename "${package}")." >&2
    exit 1
  fi
  (cd "${out}" && sha256sum "$(basename "${package}")" > "$(basename "${package}").sha256")
done
